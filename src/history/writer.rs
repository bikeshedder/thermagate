//! The writer thread: owns the write connection, feeds the buffer and
//! flushes it.

use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, RwLock,
        mpsc::{Receiver, RecvTimeoutError},
    },
    time::{Duration, Instant},
};

use jiff::{Timestamp, civil::Date, tz::TimeZone};
use tracing::{debug, info, warn};

use super::{
    Event, HistoryError, Kind, PLAUSIBLE_TIME, Source,
    buffer::Buffer,
    db::Db,
    derived::{self, Derived},
    kind,
    months::{self, Months},
    raw, unix_now,
};
use crate::{
    can::{device::Device, param::CanParam},
    catalog::{
        Catalog,
        param::{Param, ParamType},
    },
    config::HistoryConfig,
    meter, sensor,
};

/// How long a write's or a bus `SET`'s source waits for the change
const ATTRIBUTION_TIMEOUT: Duration = Duration::from_secs(10);

/// Pending rows beyond this are dropped when the database keeps failing
const MAX_PENDING: usize = 200_000;

pub(super) struct Writer {
    db: Db,
    buffer: Arc<RwLock<Buffer>>,
    catalog: Arc<Catalog>,
    rx: Receiver<Event>,
    /// The params configured to be recorded
    recorded: HashSet<(Device, u16)>,
    months: Months,
    /// (device, param) → series ID
    series: HashMap<(String, String), i64>,
    /// The last known value of each setting
    settings: HashMap<(String, u16), u16>,
    attributions: HashMap<(Device, u16), (Source, Instant)>,
    flush_interval: Duration,
    retention_1m: i64,
    retention_5m: i64,
    tz: TimeZone,
    /// The local day the retention last ran
    retention_day: Option<Date>,
    /// Per meter counter series
    meters: HashMap<i64, MeterCounter>,
}

/// A meter's counter: written at most once a minute
#[derive(Default)]
struct MeterCounter {
    /// When it was written last
    written: Option<i64>,
    /// The newest value not written yet
    latest: Option<(i64, i64)>,
    /// The newest value
    last: Option<i64>,
}

/// How often a meter's counter is written at most, in seconds
const METER_COUNTER_INTERVAL: i64 = 60;

impl Writer {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        db: Db,
        buffer: Arc<RwLock<Buffer>>,
        catalog: Arc<Catalog>,
        rx: Receiver<Event>,
        recorded: HashSet<(Device, u16)>,
        config: &HistoryConfig,
        tz: TimeZone,
    ) -> Result<Self, HistoryError> {
        // a run that ended without a shutdown: its states end with its last flush
        if let Some(last_flush) = db.last_flush()? {
            db.close_states(last_flush)?;
        }
        {
            let mut buffer = buffer.write().expect("history buffer");
            buffer.set_last_states(db.last_states()?);
            buffer.set_last_counters(db.last_counters()?);
        }
        let settings = db.settings()?;
        Ok(Self {
            db,
            buffer,
            catalog,
            rx,
            recorded,
            months: Months::default(),
            series: HashMap::new(),
            settings,
            attributions: HashMap::new(),
            flush_interval: config.flush_interval,
            retention_1m: i64::from(config.retention_1m) * 86400,
            retention_5m: i64::from(config.retention_5m) * 86400,
            tz,
            retention_day: None,
            meters: HashMap::new(),
        })
    }

    pub(super) fn run(mut self) {
        info!("Recording history");
        let mut next_flush = Instant::now() + self.flush_interval;
        loop {
            // wake at the next minute, so the buckets that ended get closed
            let to_minute = Duration::from_secs((60 - unix_now().rem_euclid(60)) as u64);
            let timeout = next_flush
                .saturating_duration_since(Instant::now())
                .min(to_minute);
            match self.rx.recv_timeout(timeout) {
                Ok(Event::Sample {
                    device,
                    param,
                    data,
                    t,
                }) => self.sample(device, param, data, t),
                Ok(Event::Derived { def, t, value }) => self.derived(def, t, value),
                Ok(Event::Meter {
                    id,
                    t,
                    watts,
                    watt_hours,
                }) => self.meter(&id, t, watts, watt_hours),
                Ok(Event::Sensor { id, t, value }) => self.sensor(&id, t, value),
                Ok(Event::Attribute {
                    device,
                    param,
                    source,
                }) => {
                    self.attributions
                        .retain(|_, (_, at)| at.elapsed() <= ATTRIBUTION_TIMEOUT);
                    self.attributions
                        .insert((device, param), (source, Instant::now()));
                }
                Ok(Event::Shutdown(done)) => {
                    self.shutdown();
                    let _ = done.send(());
                    return;
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    self.shutdown();
                    return;
                }
            }
            let now = unix_now();
            if now >= PLAUSIBLE_TIME {
                self.buffer
                    .write()
                    .expect("history buffer")
                    .close_until(now);
            }
            if Instant::now() >= next_flush {
                self.flush(now);
                next_flush = Instant::now() + self.flush_interval;
            }
        }
    }

    fn shutdown(&mut self) {
        let now = unix_now();
        {
            let mut buffer = self.buffer.write().expect("history buffer");
            for (series, counter) in &mut self.meters {
                if let Some((t, raw)) = counter.latest.take() {
                    buffer.counter(*series, t, raw);
                }
            }
        }
        self.buffer.write().expect("history buffer").close_all();
        self.flush(now);
        if let Err(e) = self.db.close_states(now) {
            warn!("Can't close the history's states: {e}");
        }
        info!("History written");
    }

    fn flush(&mut self, now: i64) {
        let mut buffer = self.buffer.write().expect("history buffer");
        let len = buffer.pending.len();
        if len > 0 {
            match self.db.flush(&buffer.pending, now) {
                Ok(()) => {
                    debug!("History: wrote {len} rows");
                    buffer.pending = Default::default();
                }
                Err(e) => {
                    warn!("Can't write the history: {e}");
                    if len > MAX_PENDING {
                        warn!("Dropping {len} rows of history");
                        buffer.pending = Default::default();
                    }
                }
            }
        }
        drop(buffer);
        if now >= PLAUSIBLE_TIME {
            self.retention(now);
        }
    }

    /// Once a (local) day: the old fine buckets go
    fn retention(&mut self, now: i64) {
        let Ok(today) =
            Timestamp::from_second(now).map(|t| t.to_zoned_datetime(self.tz.clone()).date())
        else {
            return;
        };
        if self.retention_day == Some(today) {
            return;
        }
        match self
            .db
            .retention(now - self.retention_1m, now - self.retention_5m)
        {
            Ok(deleted) => {
                debug!("History: deleted {deleted} old rows");
                self.retention_day = Some(today);
            }
            Err(e) => warn!("Can't delete old history: {e}"),
        }
    }

    fn series_id(&mut self, device: &str, param: &str) -> Option<i64> {
        let key = (device.to_owned(), param.to_owned());
        if let Some(id) = self.series.get(&key) {
            return Some(*id);
        }
        match self.db.series_id(device, param) {
            Ok(id) => {
                self.series.insert(key, id);
                Some(id)
            }
            Err(e) => {
                warn!("Can't add {device}/{param} to the history: {e}");
                None
            }
        }
    }

    fn sample(&mut self, device: Device, id: u16, data: [u8; 2], t: i64) {
        if t < PLAUSIBLE_TIME {
            return;
        }
        let catalog = self.catalog.clone();
        let Some(param) = catalog.param_by_id(id) else {
            return;
        };
        let Some(kind) = kind(param) else {
            if device == months::DEVICE {
                self.month_word(param, data, t);
            }
            return;
        };
        if kind == Kind::Setting {
            self.setting(device, param, data, t);
            return;
        }
        let Some(raw) = param.decode(data).as_ref().and_then(raw) else {
            return;
        };
        if !self.recorded.contains(&(device, id)) {
            return;
        }
        let Some(series) = self.series_id(&device.key(), &param.name) else {
            return;
        };
        let mut buffer = self.buffer.write().expect("history buffer");
        match kind {
            Kind::State => {
                buffer.state(series, t, Some(raw));
            }
            Kind::Counter => {
                buffer.counter(series, t, raw);
            }
            Kind::Measurement => buffer.sample(series, t, raw),
            Kind::Setting => unreachable!(),
        }
    }

    fn derived(&mut self, def: &'static Derived, t: i64, value: f64) {
        if t < PLAUSIBLE_TIME {
            return;
        }
        if let Some(series) = self.series_id(derived::DEVICE, def.name) {
            self.buffer.write().expect("history buffer").sample(
                series,
                t,
                derived::raw(def, value),
            );
        }
    }

    fn sensor(&mut self, id: &str, t: i64, value: f64) {
        if t < PLAUSIBLE_TIME {
            return;
        }
        if let Some(series) = self.series_id(sensor::DEVICE, id) {
            let raw = (value * 10f64.powi(sensor::SCALE as i32)).round() as i64;
            self.buffer
                .write()
                .expect("history buffer")
                .sample(series, t, raw);
        }
    }

    fn meter(&mut self, id: &str, t: i64, watts: Option<f64>, watt_hours: Option<f64>) {
        if t < PLAUSIBLE_TIME {
            return;
        }
        let device = meter::series_device(id);
        if let Some(watts) = watts
            && let Some(series) = self.series_id(&device, "power")
        {
            self.buffer
                .write()
                .expect("history buffer")
                .sample(series, t, watts.round() as i64);
        }
        let Some(raw) = watt_hours.map(|wh| wh.round() as i64) else {
            return;
        };
        let Some(series) = self.series_id(&device, "energy") else {
            return;
        };
        let counter = self.meters.entry(series).or_default();
        if let Some(last) = counter.last
            && raw < last
        {
            warn!("Meter {id}: the counter went back from {last} to {raw} Wh (reset or replaced?)");
        }
        counter.last = Some(raw);
        if counter
            .written
            .is_some_and(|written| t - written < METER_COUNTER_INTERVAL)
        {
            counter.latest = Some((t, raw));
            return;
        }
        counter.written = Some(t);
        counter.latest = None;
        self.buffer
            .write()
            .expect("history buffer")
            .counter(series, t, raw);
    }

    fn month_word(&mut self, param: &Param, data: [u8; 2], t: i64) {
        let Some((family, month, kwh)) = self.months.word(&param.name, data, t) else {
            return;
        };
        let Ok(today) =
            Timestamp::from_second(t).map(|t| t.to_zoned_datetime(self.tz.clone()).date())
        else {
            return;
        };
        let year = months::year_of(month, today.year(), today.month() as u8);
        self.buffer.write().expect("history buffer").month(
            &family,
            format!("{year:04}-{month:02}"),
            kwh,
        );
    }

    fn setting(&mut self, device: Device, param: &Param, data: [u8; 2], t: i64) {
        // a missing value; "no time range" is a value, though
        if param.decode(data).is_none() && !matches!(param.r#type, ParamType::TimeRange(_)) {
            return;
        }
        let new = u16::from_be_bytes(data);
        let key = (device.key(), param.id);
        let old = self.settings.get(&key).copied();
        if old == Some(new) {
            return;
        }
        let Some(old) = old else {
            // the first value seen: no change, it waits for the flush
            self.buffer
                .write()
                .expect("history buffer")
                .pending
                .settings
                .push((t, key.0.clone(), param.id, new));
            self.settings.insert(key, new);
            return;
        };
        let source = match self.attributions.remove(&(device, param.id)) {
            Some((source, at)) if at.elapsed() <= ATTRIBUTION_TIMEOUT => source,
            _ => Source::Detected,
        };
        info!("{device}/{} changed ({source:?})", param.name);
        match self.db.setting(t, &key.0, param.id, old, new, source) {
            Ok(()) => {
                self.settings.insert(key, new);
            }
            Err(e) => warn!("Can't log the change of {device}/{}: {e}", param.name),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;
    use crate::config::Config;

    const T: i64 = PLAUSIBLE_TIME + 86400;

    fn writer(recorded: &[(Device, &str)]) -> Writer {
        let catalog = Arc::new(Catalog::load().unwrap());
        let config = Config::from_toml("").unwrap();
        let recorded = recorded
            .iter()
            .map(|(d, name)| (*d, catalog.param_by_name(name).unwrap().id))
            .collect();
        let (_, rx) = mpsc::sync_channel(1);
        Writer::new(
            Db::open_in_memory().unwrap(),
            Arc::default(),
            catalog,
            rx,
            recorded,
            &config.history,
            TimeZone::UTC,
        )
        .unwrap()
    }

    fn log(w: &Writer) -> Vec<(i64, Option<i64>, i64, i64)> {
        let mut stmt =
            w.db.conn()
                .prepare("SELECT t, old_raw, new_raw, source FROM settings_log ORDER BY t")
                .unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    #[test]
    fn settings_attribution() {
        let mut w = writer(&[]);
        let id = w.catalog.param_by_name("max_feed_temp").unwrap().id;
        let set = |w: &mut Writer, raw: u16, t| w.sample(Device::HC1, id, raw.to_be_bytes(), t);
        // the first value is the baseline, not a change
        set(&mut w, 400, T);
        set(&mut w, 400, T + 1);
        assert!(log(&w).is_empty());
        // nothing written for it yet
        assert!(w.db.settings().unwrap().is_empty());

        w.attributions
            .insert((Device::HC1, id), (Source::Web, Instant::now()));
        set(&mut w, 410, T + 2);
        // used once
        set(&mut w, 420, T + 3);
        w.attributions
            .insert((Device::HC1, id), (Source::Bus, Instant::now()));
        set(&mut w, 430, T + 4);
        // too old to count
        let old = Instant::now().checked_sub(Duration::from_secs(11)).unwrap();
        w.attributions
            .insert((Device::HC1, id), (Source::HomeAssistant, old));
        set(&mut w, 440, T + 5);
        assert_eq!(
            log(&w),
            [
                (T + 2, Some(400), 410, Source::Web as i64),
                (T + 3, Some(410), 420, Source::Detected as i64),
                (T + 4, Some(420), 430, Source::Bus as i64),
                (T + 5, Some(430), 440, Source::Detected as i64),
            ]
        );
        // a missing value is no change
        set(&mut w, 0x8000, T + 6);
        assert_eq!(log(&w).len(), 4);
    }

    #[test]
    fn meter_counter_once_a_minute() {
        let mut w = writer(&[]);
        w.meter("outdoor", T, Some(812.4), Some(1000.0));
        w.meter("outdoor", T + 30, Some(800.0), Some(1005.0));
        w.meter("outdoor", T + 61, None, Some(1010.0));
        w.meter("outdoor", T + 70, None, Some(1012.0));
        let counters = |w: &Writer| -> Vec<(i64, i64)> {
            w.buffer
                .read()
                .unwrap()
                .pending
                .counters
                .iter()
                .map(|(t, _, raw)| (*t, *raw))
                .collect()
        };
        assert_eq!(counters(&w), [(T, 1000), (T + 61, 1010)]);
        w.shutdown();
        let written: Vec<(i64, i64)> =
            w.db.conn()
                .prepare("SELECT t, raw FROM counters ORDER BY t")
                .unwrap()
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap();
        // the newest value at the shutdown
        assert_eq!(written, [(T, 1000), (T + 61, 1010), (T + 70, 1012)]);
        let power: i64 =
            w.db.conn()
                .query_row("SELECT max FROM samples_1h", [], |r| r.get(0))
                .unwrap();
        assert_eq!(power, 812);
    }

    #[test]
    fn records_configured_params_only() {
        let mut w = writer(&[
            (Device::HG1, "outside_temp"),
            (Device::Outdoor, "status_compressor"),
        ]);
        let id = |name| w.catalog.param_by_name(name).unwrap().id;
        let (outside, return_temp, compressor) = (
            id("outside_temp"),
            id("return_flow_temp"),
            id("status_compressor"),
        );
        w.sample(Device::HG1, outside, [0, 85], T);
        w.sample(Device::HG1, return_temp, [1, 0], T);
        w.sample(Device::Outdoor, compressor, [0, 1], T);
        // before NTP set the clock
        w.sample(Device::HG1, outside, [0, 85], PLAUSIBLE_TIME - 1);
        w.flush(T + 3600);
        let count = |w: &Writer, table: &str| -> i64 {
            w.db.conn()
                .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
                .unwrap()
        };
        assert_eq!(count(&w, "series"), 2);
        assert_eq!(count(&w, "states"), 1);
        // the buckets are still open
        assert_eq!(count(&w, "samples_1m"), 0);
        w.buffer.write().unwrap().close_until(T + 3600);
        w.flush(T + 3600);
        assert_eq!(count(&w, "samples_1m"), 1);
        assert_eq!(count(&w, "samples_1h"), 1);
    }
}
