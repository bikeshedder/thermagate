use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashMap, HashSet, hash_map::Entry},
    sync::Arc,
    time::Duration,
};

use internment::Intern;
use serde::Serialize;
use tokio::{
    sync::{Mutex, broadcast, mpsc},
    time::{Instant, sleep_until},
};
use tracing::{debug, info, warn};

use crate::{
    bus_scan::BusScanner,
    can::{
        device::Device,
        driver::{CanDriver, GetError, ReceivedMessage},
        message::MessageType,
    },
    catalog::{Catalog, param::Param as CatalogParam},
    commands::migrate_hass,
    config::Config,
    model::value::Value,
    mqtt::Publisher,
    web::{ParamInfo, ParamUpdate, run_server},
};

#[derive(Debug, Clone, Serialize)]
pub enum Param {
    Loading,
    /// Asked for, but the device didn't answer
    NoAnswer,
    Value(Option<Value>),
}

/// How long a request seen on the bus may wait for its response
const ANSWER_TIMEOUT: Duration = Duration::from_secs(1);

type Values = HashMap<String, HashMap<Intern<String>, Param>>;

/// A param of a device, to read once
type Read = (Device, u16);

#[derive(Default)]
struct Reads {
    /// When each param's value came last
    last: HashMap<Read, Instant>,
    /// Reads asked for and not done yet
    pending: HashSet<Read>,
}

#[derive(Clone)]
pub struct Params {
    pub values: Arc<Mutex<Values>>,
    pub tx: broadcast::Sender<Arc<ParamUpdate>>,
    reads: Arc<Mutex<Reads>>,
    reads_tx: mpsc::UnboundedSender<Read>,
    /// Values younger than this aren't read again on demand
    max_age: Duration,
}

impl Params {
    /// Reads params on demand (a page of the web UI): those whose value is
    /// older than `max_age` and not being read already. Params without a
    /// value show as loading meanwhile.
    pub async fn read<'a>(&self, requested: impl IntoIterator<Item = (Device, &'a CatalogParam)>) {
        let now = Instant::now();
        let mut reading = Vec::new();
        {
            let mut reads = self.reads.lock().await;
            for (device, param) in requested {
                let read = (device, param.id);
                let fresh = reads
                    .last
                    .get(&read)
                    .is_some_and(|at| now.duration_since(*at) < self.max_age);
                if !param.read || fresh || !reads.pending.insert(read) {
                    continue;
                }
                if self.reads_tx.send(read).is_err() {
                    reads.pending.remove(&read);
                    continue;
                }
                reading.push((device, param));
            }
        }
        let mut updates = Vec::new();
        {
            let mut values = self.values.lock().await;
            for (device, param) in reading {
                match values.entry(device.key()).or_default().entry(param.name) {
                    Entry::Vacant(e) => {
                        e.insert(Param::Loading);
                    }
                    Entry::Occupied(mut e) if matches!(e.get(), Param::NoAnswer) => {
                        e.insert(Param::Loading);
                    }
                    Entry::Occupied(_) => continue,
                }
                updates.push(ParamUpdate {
                    device: device.into(),
                    param: param.into(),
                    value: Param::Loading,
                });
            }
        }
        for update in updates {
            let _ = self.tx.send(Arc::new(update));
        }
    }

    /// A param still waiting for its value gets no answer.
    async fn no_answer(&self, device: Device, param: ParamInfo) {
        {
            let mut values = self.values.lock().await;
            let Some(value) = values
                .get_mut(&device.key())
                .and_then(|values| values.get_mut(&param.name))
            else {
                return;
            };
            if !matches!(value, Param::Loading) {
                return;
            }
            *value = Param::NoAnswer;
        }
        let _ = self.tx.send(Arc::new(ParamUpdate {
            device: device.into(),
            param,
            value: Param::NoAnswer,
        }));
    }
}

pub async fn cmd(config: Config, catalog: Catalog) -> Result<(), Box<dyn std::error::Error>> {
    if config.home_assistant.enabled {
        check_no_legacy_entities(&config).await?;
    }
    let catalog = Arc::new(catalog);
    let can = Arc::new(CanDriver::new(&config.can.interface));
    let (params_tx, _) = broadcast::channel(100); // FIXME size?
    let (reads_tx, reads_rx) = mpsc::unbounded_channel();
    let params: Params = Params {
        values: Arc::new(Mutex::new(HashMap::new())),
        tx: params_tx,
        reads: Arc::default(),
        reads_tx,
        max_age: config.query.max_age,
    };
    info!(
        "Publishing {} params to the MQTT broker at {}:{}",
        config.params.iter().filter(|param| param.publish).count(),
        config.mqtt.host,
        config.mqtt.port
    );
    let publisher = Arc::new(Publisher::start(&config, can.watch_state()).await?);
    let devices = device_params(&config, &catalog);
    let (queries_tx, queries_rx) = mpsc::unbounded_channel();
    tokio::spawn(recv_params(
        params.clone(),
        can.rx(),
        publisher.clone(),
        catalog.clone(),
    ));
    tokio::spawn(read_params(
        params.clone(),
        reads_rx,
        config.query.timeout,
        catalog.clone(),
        can.clone(),
    ));
    tokio::spawn(query_params(
        params.clone(),
        queries_rx,
        config.query.timeout,
        catalog.clone(),
        can.clone(),
    ));
    let scanner = Arc::new(BusScanner::new(
        devices,
        can.clone(),
        catalog.clone(),
        publisher,
        params.clone(),
        queries_tx,
    ));
    tokio::spawn(scanner.clone().start());
    run_server(&config.http, catalog.clone(), params, can, scanner).await;
    Ok(())
}

/// The configured params of a device.
pub struct DeviceParams {
    pub device: Device,
    /// The IDs of all its configured params.
    pub params: Vec<u16>,
    /// The IDs of its published params.
    pub published: Vec<u16>,
    pub queries: Vec<Query>,
}

/// The configured params by device, in the order of the config.
fn device_params(config: &Config, catalog: &Catalog) -> Vec<DeviceParams> {
    let mut devices: Vec<DeviceParams> = Vec::new();
    for param in &config.params {
        let id = catalog
            .param_by_name(&param.param)
            .expect("params are checked against the catalog")
            .id;
        let index = match devices.iter().position(|d| d.device == param.device) {
            Some(index) => index,
            None => {
                devices.push(DeviceParams {
                    device: param.device,
                    params: Vec::new(),
                    published: Vec::new(),
                    queries: Vec::new(),
                });
                devices.len() - 1
            }
        };
        let device = &mut devices[index];
        device.params.push(id);
        if param.publish {
            device.published.push(id);
        }
        if let Some(interval) = param.query_interval(&config.query) {
            device.queries.push(Query {
                device: param.device,
                param: id,
                interval,
            });
        }
    }
    devices
}

/// Fails if Home Assistant still has the entities of thermagate 0.2:
/// announcing the new ones would give them other entity IDs (`…_2`).
async fn check_no_legacy_entities(config: &Config) -> Result<(), Box<dyn std::error::Error>> {
    info!("Checking for Home Assistant entities of thermagate 0.2");
    let client = loop {
        match migrate_hass::connect(&config.mqtt, "check").await {
            Ok(client) => break client,
            Err(e) => warn!("{e}, retrying"),
        }
    };
    let entities = migrate_hass::find_legacy_entities(
        &client,
        &config.home_assistant.discovery_prefix,
        &migrate_hass::legacy_node_id(config),
    )
    .await;
    client.disconnect().await;
    let count = entities?.len();
    if count > 0 {
        return Err(format!(
            "Found {count} Home Assistant entities of thermagate 0.2. Stop here and run \
             `thermagate migrate-hass` first, so the new entities keep their entity IDs and history."
        )
        .into());
    }
    Ok(())
}

/// A param to query regularly.
pub struct Query {
    pub device: Device,
    pub param: u16,
    pub interval: Duration,
}

/// Queries every param at its interval, starting when it arrives. Requests
/// are sent one at a time; a slow bus delays the next ones instead of
/// sending them in bursts.
async fn query_params(
    params: Params,
    mut new: mpsc::UnboundedReceiver<Query>,
    timeout: Duration,
    catalog: Arc<Catalog>,
    can: Arc<CanDriver>,
) {
    let mut queries = Vec::new();
    let mut due: BinaryHeap<Reverse<(Instant, usize)>> = BinaryHeap::new();
    let mut open = true;
    loop {
        let next = due.peek().map(|Reverse((at, _))| *at);
        tokio::select! {
            query = new.recv(), if open => match query {
                Some(query) => {
                    queries.push(query);
                    due.push(Reverse((Instant::now(), queries.len() - 1)));
                }
                None => open = false,
            },
            () = sleep_until(next.unwrap_or_else(Instant::now)), if next.is_some() => {
                let Some(Reverse((at, index))) = due.pop() else {
                    continue;
                };
                let query: &Query = &queries[index];
                let param: &CatalogParam = catalog
                    .param_by_id(query.param)
                    .expect("queries come from the catalog");
                debug!("Requesting {}/{}", query.device.name(), param.name);
                match can.get(query.device, param, timeout).await {
                    Err(GetError::Shutdown) => return,
                    Err(GetError::QueueFull) => {
                        warn!("Send queue is full")
                    }
                    Err(GetError::Timeout) => {
                        warn!("Timeout while getting parameter {}.{param}", query.device);
                        params.no_answer(query.device, param.into()).await;
                    }
                    Ok(_) => {}
                }
                let next = at.max(Instant::now()) + query.interval;
                due.push(Reverse((next, index)));
            }
            else => return,
        }
    }
}

/// Reads the params asked for on demand, one after the other.
async fn read_params(
    params: Params,
    mut reads: mpsc::UnboundedReceiver<Read>,
    timeout: Duration,
    catalog: Arc<Catalog>,
    can: Arc<CanDriver>,
) {
    while let Some((device, id)) = reads.recv().await {
        let param: &CatalogParam = catalog
            .param_by_id(id)
            .expect("reads come from the catalog");
        debug!("Reading {}/{}", device.name(), param.name);
        let result = can.get(device, param, timeout).await;
        params.reads.lock().await.pending.remove(&(device, id));
        match result {
            Err(GetError::Shutdown) => return,
            Err(GetError::QueueFull) => warn!("Send queue is full"),
            Err(GetError::Timeout) => {
                debug!("Timeout while reading parameter {device}.{param}");
                params.no_answer(device, param.into()).await;
            }
            Ok(_) => {}
        }
    }
}

async fn recv_params(
    params: Params,
    mut rx: broadcast::Receiver<ReceivedMessage>,
    publisher: Arc<Publisher>,
    catalog: Arc<Catalog>,
) {
    while let Ok(message) = rx.recv().await {
        let Some((param, value)) = message.decode_param(&catalog) else {
            continue;
        };
        if message.sender.is_other() {
            continue;
        }
        match message.r#type {
            MessageType::Request => {
                let waiting = match params
                    .values
                    .lock()
                    .await
                    .entry(message.receiver.key())
                    .or_default()
                    .entry(param.name)
                {
                    Entry::Vacant(e) => {
                        e.insert(Param::Loading);
                        true
                    }
                    Entry::Occupied(e) => matches!(e.get(), Param::Loading),
                };
                if waiting {
                    let params = params.clone();
                    let device = message.receiver;
                    let param = param.into();
                    tokio::spawn(async move {
                        tokio::time::sleep(ANSWER_TIMEOUT).await;
                        params.no_answer(device, param).await;
                    });
                }
            }
            MessageType::Response => {
                params
                    .values
                    .lock()
                    .await
                    .entry(message.sender.key())
                    .or_default()
                    .insert(param.name, Param::Value(value.clone()));
                params
                    .reads
                    .lock()
                    .await
                    .last
                    .insert((message.sender, param.id), Instant::now());
                publisher.publish(message.sender, param, value.as_ref());
                let _ = params.tx.send(Arc::new(ParamUpdate {
                    device: message.sender.into(),
                    param: param.into(),
                    value: Param::Value(value.clone()),
                }));
            }
            // Ignore other message types
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(max_age: Duration) -> (Params, mpsc::UnboundedReceiver<Read>) {
        let (tx, _) = broadcast::channel(10);
        let (reads_tx, reads_rx) = mpsc::unbounded_channel();
        let params = Params {
            values: Arc::default(),
            tx,
            reads: Arc::default(),
            reads_tx,
            max_age,
        };
        (params, reads_rx)
    }

    #[tokio::test]
    async fn read_on_demand() {
        let catalog = Catalog::load().unwrap();
        let param = catalog.param_by_name("outside_temp").unwrap();
        let (params, mut reads) = params(Duration::from_secs(60));
        let mut updates = params.tx.subscribe();

        params.read([(Device::HG1, param)]).await;
        assert_eq!(reads.try_recv().unwrap(), (Device::HG1, param.id));
        assert!(matches!(updates.try_recv().unwrap().value, Param::Loading));

        // already being read
        params.read([(Device::HG1, param)]).await;
        assert!(reads.try_recv().is_err());

        // read recently
        {
            let mut r = params.reads.lock().await;
            r.pending.clear();
            r.last.insert((Device::HG1, param.id), Instant::now());
        }
        params.read([(Device::HG1, param)]).await;
        assert!(reads.try_recv().is_err());

        // too old
        let (params, mut reads) = self::params(Duration::ZERO);
        params
            .reads
            .lock()
            .await
            .last
            .insert((Device::HG1, param.id), Instant::now());
        params.read([(Device::HG1, param)]).await;
        assert!(reads.try_recv().is_ok());
    }

    #[tokio::test]
    async fn no_answer_only_while_loading() {
        let catalog = Catalog::load().unwrap();
        let param = catalog.param_by_name("outside_temp").unwrap();
        let (params, _reads) = params(Duration::from_secs(60));
        params.read([(Device::HG1, param)]).await;
        params.no_answer(Device::HG1, param.into()).await;
        let state = |params: &Params| {
            let params = params.clone();
            async move { params.values.lock().await["hg1"][&param.name].clone() }
        };
        assert!(matches!(state(&params).await, Param::NoAnswer));
        params
            .values
            .lock()
            .await
            .get_mut("hg1")
            .unwrap()
            .insert(param.name, Param::Value(None));
        params.no_answer(Device::HG1, param.into()).await;
        assert!(matches!(state(&params).await, Param::Value(None)));
    }
}
