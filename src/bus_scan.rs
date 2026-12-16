//! Finds the devices on the bus like the RoCon's bus scan does: it requests
//! the module ID (`0x02f3`) from every address of the heat generators
//! ("Kesselmodul", HG1–8), mixer modules ("Mischermodul", HCM1–15) and
//! operating modules ("Bedienmodul", HC1–15). Every address that answers
//! has a device.
//!
//! The gateway scans once at startup, again until HG1 answers, and then
//! whenever asked to. Found devices are kept, like the heat pump keeps
//! them: a device that doesn't answer a later scan keeps its entities.

use std::{
    collections::BTreeMap,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde::Serialize;
use thiserror::Error;
use tokio::{
    sync::{Mutex, mpsc, watch},
    time::sleep,
};
use tracing::{info, warn};

use crate::{
    can::{
        device::Device,
        driver::{BusState, CanDriver, GetError},
    },
    catalog::{Catalog, param::Param as CatalogParam},
    commands::gateway::{DeviceParams, Param, Params, Query},
    model::value::Value,
    mqtt::Publisher,
    web,
};

/// How long to wait for an answer, like the RoCon does.
const TIMEOUT: Duration = Duration::from_millis(300);

/// How often to scan again at startup until HG1 answers.
const RETRY_INTERVAL: Duration = Duration::from_secs(30);

/// The module ID, which the RoCon requests in its bus scan.
const MODULE_ID: u16 = 0x02f3;

/// The software version.
const VERSION: u16 = 0x0199;

/// The addresses the RoCon scans, in its order.
fn scanned_addresses() -> impl Iterator<Item = Device> {
    (0x180..=0x187)
        .chain(0x600..=0x60e)
        .chain(0x300..=0x30e)
        .map(Device::from)
}

/// The result of the scans.
#[derive(Debug, Clone, Default, Serialize)]
pub struct ScanState {
    /// Whether a scan is running.
    pub scanning: bool,
    /// When the last scan finished, in milliseconds since the Unix epoch.
    pub finished_at: Option<u64>,
    /// The found and the configured devices, by address.
    pub devices: Vec<ScannedDevice>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ScannedDevice {
    pub device: web::Device,
    pub status: DeviceStatus,
    /// The answer to the module ID request.
    pub module_id: Option<u16>,
    pub sw_version: Option<String>,
    /// The number of configured params.
    pub params: usize,
    /// Whether its params are queried and published.
    pub active: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceStatus {
    /// Answered the last scan.
    Found,
    /// Answered an earlier scan, but not the last one.
    Lost,
    /// Configured, but never answered.
    Missing,
    /// Configured, but not part of the scan (e.g. the outdoor unit), so
    /// always used.
    NotScanned,
}

#[derive(Debug, Error)]
pub enum ScanError {
    #[error("The CAN bus is not connected")]
    NotConnected,
    #[error("The CAN driver was shut down")]
    Shutdown,
}

/// Scans the bus and activates the configured params of the found devices.
pub struct BusScanner {
    can: Arc<CanDriver>,
    catalog: Arc<Catalog>,
    publisher: Arc<Publisher>,
    params: Params,
    queries: mpsc::UnboundedSender<Query>,
    /// Held during a scan, so scans don't overlap.
    inner: Mutex<Inner>,
    state: watch::Sender<ScanState>,
}

struct Inner {
    /// The configured params of the devices that weren't found yet.
    pending: BTreeMap<u16, DeviceParams>,
    devices: BTreeMap<u16, ScannedDevice>,
}

impl BusScanner {
    pub fn new(
        devices: Vec<DeviceParams>,
        can: Arc<CanDriver>,
        catalog: Arc<Catalog>,
        publisher: Arc<Publisher>,
        params: Params,
        queries: mpsc::UnboundedSender<Query>,
    ) -> Self {
        let mut inner = Inner {
            pending: BTreeMap::new(),
            devices: BTreeMap::new(),
        };
        for device in devices {
            let id = device.device.id();
            inner.devices.insert(
                id,
                ScannedDevice {
                    device: device.device.into(),
                    status: if device.device.is_scanned() {
                        DeviceStatus::Missing
                    } else {
                        DeviceStatus::NotScanned
                    },
                    module_id: None,
                    sw_version: None,
                    params: device.params.len(),
                    active: false,
                },
            );
            inner.pending.insert(id, device);
        }
        let state = ScanState {
            devices: inner.devices.values().cloned().collect(),
            ..ScanState::default()
        };
        Self {
            can,
            catalog,
            publisher,
            params,
            queries,
            inner: Mutex::new(inner),
            state: watch::channel(state).0,
        }
    }

    /// Activates the configured devices that aren't scanned, then scans
    /// the bus until HG1, the heat pump itself, answers: if it doesn't, the
    /// heat pump isn't ready yet.
    pub async fn start(self: Arc<Self>) {
        {
            let mut inner = self.inner.lock().await;
            let not_scanned: Vec<_> = inner
                .pending
                .keys()
                .copied()
                .filter(|id| !Device::from(*id).is_scanned())
                .collect();
            for id in not_scanned {
                self.activate(&mut inner, id, None).await;
            }
            self.publish_state(&inner, false, false);
        }
        loop {
            self.can.wait_for_state(BusState::Connected).await;
            match self.scan().await {
                Ok(state)
                    if state.devices.iter().any(|d| {
                        d.device.id == Device::HG1.id() && d.status == DeviceStatus::Found
                    }) =>
                {
                    return;
                }
                Ok(_) => warn!(
                    "HG1 doesn't answer the bus scan, so the heat pump isn't ready yet. Scanning again in {} s.",
                    RETRY_INTERVAL.as_secs()
                ),
                Err(ScanError::Shutdown) => return,
                Err(ScanError::NotConnected) => continue,
            }
            sleep(RETRY_INTERVAL).await;
        }
    }

    /// The result of the scans so far.
    pub fn state(&self) -> ScanState {
        self.state.borrow().clone()
    }

    /// Notifies about every change of the state.
    pub fn subscribe(&self) -> watch::Receiver<ScanState> {
        self.state.subscribe()
    }

    /// Scans the bus and activates the configured params of the devices
    /// found for the first time.
    pub async fn scan(&self) -> Result<ScanState, ScanError> {
        let mut inner = self.inner.lock().await;
        if *self.can.watch_state().borrow() != BusState::Connected {
            return Err(ScanError::NotConnected);
        }
        self.publish_state(&inner, true, false);
        info!("Scanning the bus");
        let result = self.scan_bus(&mut inner).await;
        self.publish_state(&inner, false, result.is_ok());
        result?;
        Ok(self.state())
    }

    async fn scan_bus(&self, inner: &mut Inner) -> Result<(), ScanError> {
        let configured = inner
            .pending
            .keys()
            .map(|id| Device::from(*id))
            .filter(|device| device.is_scanned());
        let mut addresses: Vec<Device> = scanned_addresses().collect();
        for device in configured.collect::<Vec<_>>() {
            if !addresses.contains(&device) {
                addresses.push(device);
            }
        }
        let module_id = self.param(MODULE_ID);
        let mut answered = Vec::new();
        for device in addresses {
            if let Some(value) = self.get(device, module_id).await? {
                answered.push((device, value));
            }
        }
        for (device, value) in &answered {
            let id = device.id();
            let module_id = match value {
                Some(Value::U16(v)) => Some(*v),
                _ => None,
            };
            let known = inner
                .devices
                .get(&id)
                .is_some_and(|d| d.status == DeviceStatus::Found || d.status == DeviceStatus::Lost);
            let sw_version = match inner.devices.get(&id).and_then(|d| d.sw_version.clone()) {
                Some(sw_version) => Some(sw_version),
                None => self
                    .get(*device, self.param(VERSION))
                    .await?
                    .flatten()
                    .map(|v| v.to_string()),
            };
            let entry = inner.devices.entry(id).or_insert_with(|| ScannedDevice {
                device: (*device).into(),
                status: DeviceStatus::Found,
                module_id: None,
                sw_version: None,
                params: 0,
                active: false,
            });
            entry.status = DeviceStatus::Found;
            entry.module_id = module_id;
            entry.sw_version = sw_version.clone();
            if !known {
                info!(
                    "Found {device} (module ID {}, software {})",
                    module_id.map_or("unknown".to_string(), |v| format!("{v:#06x}")),
                    sw_version.as_deref().unwrap_or("unknown"),
                );
            }
            if inner.pending.contains_key(&id) {
                self.activate(inner, id, sw_version).await;
            } else if !known && !inner.devices[&id].active {
                info!("{device} has no configured params");
            }
        }
        let answered: Vec<u16> = answered.iter().map(|(device, _)| device.id()).collect();
        for (id, device) in inner.devices.iter_mut() {
            if answered.contains(id) {
                continue;
            }
            let name = Device::from(*id);
            match device.status {
                DeviceStatus::Found => {
                    device.status = DeviceStatus::Lost;
                    warn!("{name} doesn't answer the bus scan anymore: keeping it");
                }
                DeviceStatus::Lost => {
                    warn!("{name} still doesn't answer the bus scan: keeping it");
                }
                DeviceStatus::Missing => warn!(
                    "{name} doesn't answer the bus scan: not querying or publishing its params"
                ),
                DeviceStatus::NotScanned => {}
            }
        }
        Ok(())
    }

    /// Requests `param` from `device`: `None` if it doesn't answer.
    async fn get(
        &self,
        device: Device,
        param: &CatalogParam,
    ) -> Result<Option<Option<Value>>, ScanError> {
        for _ in 0..3 {
            match self.can.get(device, param, TIMEOUT).await {
                Ok(value) => return Ok(Some(value)),
                Err(GetError::Timeout) => return Ok(None),
                Err(GetError::Shutdown) => return Err(ScanError::Shutdown),
                Err(GetError::QueueFull) => sleep(Duration::from_millis(50)).await,
            }
        }
        Ok(None)
    }

    fn param(&self, id: u16) -> &CatalogParam {
        self.catalog
            .param_by_id(id)
            .expect("the catalog has the params of the bus scan")
    }

    /// Queries and publishes the configured params of the device `id`.
    async fn activate(&self, inner: &mut Inner, id: u16, sw_version: Option<String>) {
        let Some(device) = inner.pending.remove(&id) else {
            return;
        };
        let published: Vec<_> = device
            .published
            .iter()
            .filter_map(|id| self.catalog.param_by_id(*id))
            .collect();
        if let Err(e) = self
            .publisher
            .add_device(device.device, sw_version, &published)
            .await
        {
            warn!("Can't publish the params of {}: {e}", device.device);
        }
        {
            let mut values = self.params.values.lock().await;
            let values = values.entry(device.device.key()).or_default();
            for param in device
                .params
                .iter()
                .filter_map(|id| self.catalog.param_by_id(*id))
            {
                values.entry(param.name).or_insert(Param::Loading);
            }
        }
        for query in device.queries {
            let _ = self.queries.send(query);
        }
        if let Some(scanned) = inner.devices.get_mut(&id) {
            scanned.active = true;
        }
    }

    fn publish_state(&self, inner: &Inner, scanning: bool, finished: bool) {
        self.state.send_modify(|state| {
            state.scanning = scanning;
            if finished {
                state.finished_at = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .ok()
                    .map(|d| d.as_millis() as u64);
            }
            state.devices = inner.devices.values().cloned().collect();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_the_addresses_of_the_rocon() {
        let addresses: Vec<_> = scanned_addresses().collect();
        assert_eq!(addresses.len(), 8 + 15 + 15);
        assert_eq!(addresses[0], Device::HG1);
        assert_eq!(addresses[7], Device::HG8);
        assert_eq!(addresses[8], Device::HCM1);
        assert_eq!(addresses[22], Device::HCM15);
        assert_eq!(addresses[23], Device::HC1);
        assert_eq!(addresses[37], Device::HC15);
    }

    #[test]
    fn the_catalog_has_the_params_of_the_scan() {
        let catalog = Catalog::load().unwrap();
        assert_eq!(
            catalog.param_by_id(MODULE_ID).unwrap().name.as_str(),
            "module_id"
        );
        assert_eq!(
            catalog.param_by_id(VERSION).unwrap().name.as_str(),
            "version_major"
        );
    }
}
