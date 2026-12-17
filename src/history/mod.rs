//! The built-in history: a log of settings changes and statistics of the
//! measurements, states and counters, in SQLite.
//!
//! Written with the SD card of a Raspberry Pi in mind: samples are aggregated
//! in RAM and written in one transaction per flush interval, into tables
//! clustered by time. See `sql/001_init.sql`.

use std::{
    sync::{
        Arc, RwLock,
        atomic::{AtomicI64, Ordering},
        mpsc::{self, SyncSender, TrySendError},
    },
    time::{SystemTime, UNIX_EPOCH},
};

use serde::Serialize;
use tracing::warn;

use crate::{
    can::device::Device,
    catalog::{
        Catalog,
        param::{Param, ParamType},
    },
    config::Config,
    model::{unit::Unit, value::Value},
    selection,
};

pub mod buffer;
pub mod db;
pub mod derived;
pub mod months;
pub mod query;
pub mod stats;
mod writer;

pub use query::History;

/// Nothing is recorded before this time (2026-01-01): without an RTC the
/// clock starts in the past until NTP sets it.
pub const PLAUSIBLE_TIME: i64 = 1_767_225_600;

/// How many events may wait for the writer thread
const QUEUE_SIZE: usize = 4096;

#[derive(Debug, thiserror::Error)]
pub enum HistoryError {
    #[error("database: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("database pool: {0}")]
    Pool(String),
    #[error("time zone: {0}")]
    TimeZone(#[from] jiff::Error),
    #[error("can't start the history writer: {0}")]
    Thread(#[from] std::io::Error),
}

/// How the history keeps a param
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Writable: each change is logged
    Setting,
    /// On/off or an enum: its transitions
    State,
    /// A counter (kWh, h): its value whenever it changes
    Counter,
    /// A number: min, max and average per minute, 5 minutes and hour
    Measurement,
}

/// The controllers' clock: writable, but it changes by itself
pub const CLOCK: &[&str] = &[
    "date_day",
    "date_month",
    "date_year",
    "time_hour",
    "time_minute",
];

/// How the history keeps `param`, if at all
pub fn kind(param: &Param) -> Option<Kind> {
    if CLOCK.contains(&param.name.as_str()) {
        return None;
    }
    if param.write {
        return Some(Kind::Setting);
    }
    let counting = matches!(param.unit(), Some(Unit::KiloWattHours | Unit::Hours));
    match &param.r#type {
        ParamType::Bool(_) | ParamType::Enum8(_) | ParamType::Enum16(_) => Some(Kind::State),
        ParamType::U16(_) if counting => Some(Kind::Counter),
        // the words of the monthly statistics: see `months`
        _ if counting => None,
        ParamType::Dec(_) | ParamType::I8(_) | ParamType::I16(_) | ParamType::U16(_) => {
            Some(Kind::Measurement)
        }
        ParamType::Time(_) | ParamType::TimeRange(_) => None,
    }
}

/// The integer a value is stored as: the bus's integer (scaled by the
/// param's scale), an enum's value, 0 or 1.
pub fn raw(value: &Value) -> Option<i64> {
    match value {
        Value::Bool(v) => Some(i64::from(*v)),
        Value::I8(v) => Some(i64::from(*v)),
        Value::I16(v) => Some(i64::from(*v)),
        Value::U16(v) => Some(i64::from(*v)),
        Value::Dec(v) => i64::try_from(v.mantissa()).ok(),
        Value::Enum8(v, _) => Some(i64::from(*v)),
        Value::Enum16(v, _) => Some(i64::from(*v)),
        Value::Time(_) | Value::TimeRange(_) => None,
    }
}

/// The value of a stored integer (see `raw`)
pub fn value_of(param: &Param, raw: i64) -> Option<Value> {
    use crate::can::param::CanParam;
    let data = match &param.r#type {
        ParamType::I8(_) | ParamType::Enum8(_) => [raw as u8, 0],
        _ => (raw as u16).to_be_bytes(),
    };
    param.decode(data)
}

/// The number of decimals of a param's stored integers
pub fn scale(param: &Param) -> u32 {
    match &param.r#type {
        ParamType::Dec(p) => p.scale,
        _ => 0,
    }
}

/// Who changed a setting
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Source {
    /// The web UI
    Web = 1,
    /// Home Assistant (MQTT)
    HomeAssistant = 2,
    /// Another device on the bus, e.g. the RoCon's control panel
    Bus = 3,
    /// Found changed, nobody known: e.g. while thermagate wasn't running
    Detected = 4,
}

impl Source {
    pub fn from_i64(value: i64) -> Option<Self> {
        match value {
            1 => Some(Self::Web),
            2 => Some(Self::HomeAssistant),
            3 => Some(Self::Bus),
            4 => Some(Self::Detected),
            _ => None,
        }
    }
}

/// The current time in unix seconds
pub fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

enum Event {
    /// A value worked out from several params
    Derived {
        def: &'static derived::Derived,
        t: i64,
        value: f64,
    },
    /// A value a device answered with
    Sample {
        device: Device,
        param: u16,
        data: [u8; 2],
        t: i64,
    },
    /// A meter's power (W) and counter (Wh)
    Meter {
        id: String,
        t: i64,
        watts: Option<f64>,
        watt_hours: Option<f64>,
    },
    /// An external sensor's value
    Sensor { id: String, t: i64, value: f64 },
    /// The next change of a setting comes from `source`
    Attribute {
        device: Device,
        param: u16,
        source: Source,
    },
    /// Write everything and stop
    Shutdown(mpsc::Sender<()>),
}

/// Hands values to the history. Cheap to clone; never blocks.
#[derive(Clone, Default)]
pub struct Recorder {
    tx: Option<SyncSender<Event>>,
    last_warning: Arc<AtomicI64>,
}

impl Recorder {
    /// A recorder that keeps nothing
    pub fn disabled() -> Self {
        Self::default()
    }

    /// A device answered `data` for `param`
    pub fn record(&self, device: Device, param: u16, data: [u8; 2]) {
        self.send(Event::Sample {
            device,
            param,
            data,
            t: unix_now(),
        });
    }

    /// A derived value (see `derived::Pairer`) came out as `value` at `t`
    pub fn derived(&self, def: &'static derived::Derived, t: i64, value: f64) {
        self.send(Event::Derived { def, t, value });
    }

    /// The meter `id` read `watts` and `watt_hours`
    pub fn meter(&self, id: &str, watts: Option<f64>, watt_hours: Option<f64>) {
        self.send(Event::Meter {
            id: id.to_owned(),
            t: unix_now(),
            watts,
            watt_hours,
        });
    }

    /// The external sensor `id` read `value`
    pub fn sensor(&self, id: &str, value: f64) {
        self.send(Event::Sensor {
            id: id.to_owned(),
            t: unix_now(),
            value,
        });
    }

    /// The next change of `param` of `device` comes from `source`
    pub fn attribute(&self, device: Device, param: u16, source: Source) {
        self.send(Event::Attribute {
            device,
            param,
            source,
        });
    }

    fn send(&self, event: Event) {
        let Some(tx) = &self.tx else {
            return;
        };
        if let Err(TrySendError::Full(_)) = tx.try_send(event) {
            // once a minute is enough
            let now = unix_now();
            let last = self.last_warning.load(Ordering::Relaxed);
            if now - last >= 60
                && self
                    .last_warning
                    .compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed)
                    .is_ok()
            {
                warn!("The history can't keep up: values are dropped");
            }
        }
    }

    /// Writes what is still in RAM and stops the writer.
    pub async fn shutdown(&self) {
        let Some(tx) = self.tx.clone() else {
            return;
        };
        let _ = tokio::task::spawn_blocking(move || {
            let (done_tx, done_rx) = mpsc::channel();
            if tx.send(Event::Shutdown(done_tx)).is_ok() {
                let _ = done_rx.recv();
            }
        })
        .await;
    }
}

/// Opens the database, starts the writer thread and returns the recorder and
/// the query handle.
pub fn start(config: &Config, catalog: Arc<Catalog>) -> Result<(Recorder, History), HistoryError> {
    let history = &config.history;
    let tz = history.time_zone()?;
    let recorded = selection::all(&catalog)
        .filter(|(_, _, tier)| tier.recorded())
        .map(|(device, param, _)| (device, param.id))
        .collect();
    let db = db::Db::open(&history.path)?;
    let buffer = Arc::new(RwLock::new(buffer::Buffer::default()));
    let (tx, rx) = mpsc::sync_channel(QUEUE_SIZE);
    let writer = writer::Writer::new(
        db,
        buffer.clone(),
        catalog.clone(),
        rx,
        recorded,
        history,
        tz.clone(),
    )?;
    std::thread::Builder::new()
        .name("history".into())
        .spawn(move || writer.run())?;
    let retention = [
        i64::from(history.retention_1m) * 86400,
        i64::from(history.retention_5m) * 86400,
    ];
    let history = History::new(
        &history.path,
        buffer,
        catalog,
        tz,
        retention,
        config.meter.clone(),
    )?;
    Ok((
        Recorder {
            tx: Some(tx),
            last_warning: Arc::default(),
        },
        history,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds() {
        let catalog = Catalog::load().unwrap();
        let kind = |name: &str| kind(catalog.param_by_name(name).unwrap());
        assert_eq!(kind("max_feed_temp"), Some(Kind::Setting));
        assert_eq!(kind("holiday_begin_day"), Some(Kind::Setting));
        assert_eq!(kind("time_minute"), None);
        assert_eq!(kind("mode"), Some(Kind::State));
        assert_eq!(kind("status_compressor"), Some(Kind::State));
        assert_eq!(kind("energy_electrical"), Some(Kind::Counter));
        assert_eq!(kind("runtime_compressor"), Some(Kind::Counter));
        assert_eq!(kind("energy_electrical_01_low"), None);
        assert_eq!(kind("outside_temp"), Some(Kind::Measurement));
        assert_eq!(kind("volume_flow"), Some(Kind::Measurement));
    }

    #[test]
    fn raw_round_trip() {
        use crate::can::param::CanParam;
        let catalog = Catalog::load().unwrap();
        for (name, data) in [
            ("outside_temp", [0xff, 0x9c]), // -10.0
            ("mode", [0x00, 0x03]),
            ("status_compressor", [0x00, 0x01]),
            ("operating_mode", [0x0b, 0x00]),
            ("energy_electrical", [0xc0, 0x00]),
        ] {
            let param = catalog.param_by_name(name).unwrap();
            let value = param.decode(data).unwrap();
            let raw = raw(&value).unwrap();
            assert_eq!(value_of(param, raw), Some(value), "{name}");
        }
    }
}
