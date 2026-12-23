//! External electricity meters, read from MQTT: what another program
//! publishes for a meter on the heat pump's supply (`[[meter]]` in the
//! config). Each meter measures one or more parts of the heat pump; the
//! meters add up.
//!
//! A meter gives its power, its energy counter or both. With only the
//! counter, the power comes from its steps; with only the power, the energy
//! is integrated from it.

use std::{collections::HashSet, fmt, sync::Arc, time::Duration};

use heinzel_sdk::mqtt::Client;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use tokio::{sync::Mutex, time::Instant};
use tracing::{info, warn};

use crate::mqtt_input::{self, Received};

/// No message for this long: the meter's values are unknown
pub const STALE: f64 = 120.0;

/// Power from the energy counter needs steps at least this far apart
const MIN_POWER_SPAN: f64 = 30.0;

/// A part of the heat pump a meter can measure
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    OutdoorUnit,
    IndoorUnit,
    BackupHeater,
}

impl Part {
    pub const ALL: [Part; 3] = [Part::OutdoorUnit, Part::IndoorUnit, Part::BackupHeater];
}

impl fmt::Display for Part {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Part::OutdoorUnit => "outdoor_unit",
            Part::IndoorUnit => "indoor_unit",
            Part::BackupHeater => "backup_heater",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub enum PowerUnit {
    W,
    #[serde(rename = "kW")]
    KW,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub enum EnergyUnit {
    Wh,
    #[serde(rename = "kWh")]
    KWh,
}

/// Where a meter's value comes from
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source<U> {
    pub topic: String,
    pub unit: U,
    /// The value inside a JSON payload (RFC 6901 pointer, `/ENERGY/Power`);
    /// without it the payload is a plain number
    pub json: Option<String>,
}

/// A meter: `[[meter]]` in the config
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MeterConfig {
    /// Names its history series (`meter_<id>`) and live values: keep it
    pub id: String,
    pub measures: Vec<Part>,
    pub power: Option<Source<PowerUnit>>,
    pub energy: Option<Source<EnergyUnit>>,
}

#[derive(Debug, Error, PartialEq)]
pub enum MeterConfigError {
    #[error("meter id `{0}`: only a–z, 0–9 and _")]
    InvalidId(String),
    #[error("meter `{0}` is configured twice")]
    DuplicateId(String),
    #[error("meter `{0}` measures nothing: set `measures`")]
    NoParts(String),
    #[error("`{1}` is measured by more than one meter (`{0}`)")]
    DuplicatePart(String, Part),
    #[error("meter `{0}` needs `power`, `energy` or both")]
    NoSource(String),
    #[error("meter `{0}`: topic `{1}` must name one topic, without + or #")]
    InvalidTopic(String, String),
    #[error("meter `{0}`: `json = \"{1}\"` must start with /")]
    InvalidPointer(String, String),
}

/// Checks the meters: ids, parts, sources
pub fn check(meters: &[MeterConfig]) -> Result<(), MeterConfigError> {
    let mut ids = HashSet::new();
    let mut parts = HashSet::new();
    for meter in meters {
        let id = &meter.id;
        if id.is_empty()
            || !id
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        {
            return Err(MeterConfigError::InvalidId(id.clone()));
        }
        if !ids.insert(id) {
            return Err(MeterConfigError::DuplicateId(id.clone()));
        }
        if meter.measures.is_empty() {
            return Err(MeterConfigError::NoParts(id.clone()));
        }
        for part in &meter.measures {
            if !parts.insert(*part) {
                return Err(MeterConfigError::DuplicatePart(id.clone(), *part));
            }
        }
        if meter.power.is_none() && meter.energy.is_none() {
            return Err(MeterConfigError::NoSource(id.clone()));
        }
        let sources = [
            meter.power.as_ref().map(|s| (&s.topic, &s.json)),
            meter.energy.as_ref().map(|s| (&s.topic, &s.json)),
        ];
        for (topic, json) in sources.into_iter().flatten() {
            if !mqtt_input::valid_topic(topic) {
                return Err(MeterConfigError::InvalidTopic(id.clone(), topic.clone()));
            }
            if let Some(pointer) = json
                && !mqtt_input::valid_pointer(pointer)
            {
                return Err(MeterConfigError::InvalidPointer(
                    id.clone(),
                    pointer.clone(),
                ));
            }
        }
    }
    Ok(())
}

impl PowerUnit {
    fn watts(self, value: f64) -> f64 {
        match self {
            PowerUnit::W => value,
            PowerUnit::KW => value * 1000.0,
        }
    }
}

impl EnergyUnit {
    fn watt_hours(self, value: f64) -> f64 {
        match self {
            EnergyUnit::Wh => value,
            EnergyUnit::KWh => value * 1000.0,
        }
    }
}

/// What a meter read, at `t` seconds (any monotonic clock)
#[derive(Debug, Default, Clone)]
pub struct Reading {
    has_power: bool,
    has_energy: bool,
    /// W, and when
    power: Option<(f64, f64)>,
    /// Wh, and when
    energy: Option<(f64, f64)>,
    /// The latest message, any kind
    seen: Option<f64>,
    /// Only energy: the counter step power is measured from – never a
    /// retained value, whose time isn't when it was measured
    anchor: Option<(f64, f64)>,
    /// Only power: the last sample integrated from
    integrated_from: Option<(f64, f64)>,
}

impl Reading {
    /// A meter with power, energy or both; `energy` is where an integrated
    /// counter starts (Wh)
    pub fn new(has_power: bool, has_energy: bool, energy: Option<f64>) -> Self {
        Self {
            has_power,
            has_energy,
            energy: (!has_energy)
                .then_some(energy.unwrap_or(0.0))
                .map(|e| (e, f64::NEG_INFINITY)),
            ..Self::default()
        }
    }

    /// A power value came, `retained` if the broker kept it from before
    pub fn power(&mut self, watts: f64, t: f64, retained: bool) {
        self.seen = Some(t);
        self.power = Some((watts, t));
        if self.has_energy {
            return;
        }
        // the counter from the power: the area under it since the last
        // sample – not across a gap or from a retained one
        if let (Some((last, from)), Some((energy, _))) = (self.integrated_from, self.energy)
            && !retained
            && t > from
            && t - from <= STALE
        {
            self.energy = Some((energy + (last + watts) / 2.0 * (t - from) / 3600.0, t));
        }
        self.integrated_from = (!retained).then_some((watts, t));
    }

    /// An energy counter value came, `retained` if the broker kept it from
    /// before
    pub fn energy(&mut self, watt_hours: f64, t: f64, retained: bool) {
        self.seen = Some(t);
        self.energy = Some((watt_hours, t));
        if self.has_power {
            return;
        }
        if retained {
            self.anchor = None;
            return;
        }
        match self.anchor {
            // reset or replaced, or after a gap: start again
            Some((from, at)) if watt_hours < from || t - at > STALE => {
                self.anchor = Some((watt_hours, t));
                self.power = None;
            }
            Some((from, at)) if t - at >= MIN_POWER_SPAN => {
                self.power = Some(((watt_hours - from) / ((t - at) / 3600.0), t));
                self.anchor = Some((watt_hours, t));
            }
            Some(_) => {}
            None => self.anchor = Some((watt_hours, t)),
        }
    }

    /// Whether the meter said nothing for too long at `now`
    pub fn stale(&self, now: f64) -> bool {
        self.seen.is_none_or(|seen| now - seen > STALE)
    }

    /// The power in W at `now`, unless stale
    pub fn watts(&self, now: f64) -> Option<f64> {
        if self.stale(now) {
            return None;
        }
        // derived from the counter: old once the counter stands still for longer than a step
        self.power
            .filter(|(_, at)| self.has_power || now - at <= STALE)
            .map(|(w, _)| w)
    }

    /// The counter in Wh at `now`, unless stale
    pub fn watt_hours(&self, now: f64) -> Option<f64> {
        if self.stale(now) {
            return None;
        }
        self.energy.map(|(wh, _)| wh)
    }
}

/// A meter being read
pub struct Meter {
    pub config: MeterConfig,
    pub reading: Reading,
}

/// The pseudo device of the meters' live values
pub const DEVICE: &str = "meter";

/// The device of a meter's history series: `power` (W) and `energy` (Wh)
pub fn series_device(id: &str) -> String {
    format!("meter_{id}")
}

/// The meters, read by [`run`]
pub struct Meters {
    pub meters: Vec<Meter>,
    /// The live COPs from the heat pump's heat
    pub cop: LiveCop,
    /// The live COPs from the external pair's heat (`[[heat_meter]]`)
    pub cop_ext: LiveCop,
    started: Instant,
}

impl Meters {
    /// The meters of `configs`; `counter` gives where the counter of a
    /// meter without one of its own goes on from (Wh, recorded before)
    pub fn new(configs: &[MeterConfig], counter: impl Fn(&str) -> Option<f64>) -> Self {
        Self {
            meters: configs
                .iter()
                .map(|config| Meter {
                    reading: Reading::new(
                        config.power.is_some(),
                        config.energy.is_some(),
                        counter(&config.id),
                    ),
                    config: config.clone(),
                })
                .collect(),
            cop: LiveCop::default(),
            cop_ext: LiveCop::default(),
            started: Instant::now(),
        }
    }

    /// Seconds since the meters were made: the clock of their readings
    pub fn now(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }

    /// The derived heat the COP is made of: after the backup heater if the
    /// meters measure it, else after the plate heat exchanger
    pub fn heat_series(&self) -> &'static str {
        if self.parts().contains(&Part::BackupHeater) {
            "heat_power"
        } else {
            "heat_power_phx"
        }
    }

    /// The parts the meters measure
    pub fn parts(&self) -> Vec<Part> {
        Part::ALL
            .into_iter()
            .filter(|part| self.meters.iter().any(|m| m.config.measures.contains(part)))
            .collect()
    }

    /// The live values: (name, value, decimals) – the meters' power in W
    /// and counter in kWh, summed; each meter's power. A sum is unknown
    /// while one of its meters is.
    pub fn values(&self) -> Vec<(String, Option<f64>, u32)> {
        let now = self.now();
        let sum = |f: &dyn Fn(&Reading) -> Option<f64>| {
            self.meters
                .iter()
                .map(|m| f(&m.reading))
                .sum::<Option<f64>>()
        };
        let mut values = vec![
            ("power".to_owned(), sum(&|r| r.watts(now)), 0),
            (
                "energy".to_owned(),
                sum(&|r| r.watt_hours(now)).map(|wh| wh / 1000.0),
                2,
            ),
        ];
        if self.meters.len() > 1 {
            for meter in &self.meters {
                values.push((
                    format!("{}_power", meter.config.id),
                    meter.reading.watts(now),
                    0,
                ));
            }
        }
        values
    }
}

/// Below this many W the COP now isn't worth showing: the compressor
/// draws far more while it runs (about 1 kW), and as it stops the power
/// falls within seconds while the heat lags – a COP of 70 for a moment
const COP_MIN_WATTS: f64 = 300.0;

/// For this many seconds after a defrost the COP now isn't shown: the
/// water it cooled passes the sensors, then warmer water
const COP_AFTER_DEFROST: f64 = 120.0;

/// A run's COP shows once it ran this long, in seconds
const RUN_MIN_SECONDS: f64 = 60.0;

/// The pump's run-on after the compressor stopped ends when the heat falls
/// to this (kW) …
pub const RUN_ON_END_KW: f64 = 0.05;

/// … or at the latest after this many seconds
pub const RUN_ON_MAX: f64 = 900.0;

/// The heat ends the run-on from this many seconds after the stop: the
/// mode may come a moment after the stop that begins a defrost
const RUN_ON_MIN: f64 = 30.0;

/// A stop up to this many seconds after a defrost ended is the defrost's:
/// the compressor pauses for a few minutes after it
const DEFROST_STOP: f64 = 120.0;

/// The compressor goes on for a few seconds shortly after some stops,
/// with no request: part of the outdoor unit's stop, not a start. One that
/// comes at most this many seconds after a stop …
pub const BLIP_GAP: f64 = 60.0;

/// … and lasts at most this long
pub const BLIP_LEN: f64 = 60.0;

/// The live COPs, at a heat value
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Cops {
    /// The heat now over the power now, while the compressor runs for a
    /// request, not in or right after a defrost
    pub now: Option<f64>,
    /// The heat over the electricity of the run so far: from the
    /// compressor's start through the pump's run-on, defrosts included;
    /// after the run the last run's
    pub run: Option<f64>,
    /// `run` is of a run in progress, not the last one
    pub running: bool,
}

/// A cycle of the compressor with its run-on: the heat and electricity so
/// far. The compressor stops around a defrost – before it, and for a few
/// minutes after it – and starts again: that is the same cycle.
#[derive(Debug)]
struct Run {
    started: f64,
    stopped: Option<f64>,
    /// It stopped around a defrost: the run-on lasts until it starts again,
    /// at the latest [`RUN_ON_MAX`] after the stop
    defrost_stop: bool,
    /// kW·s
    heat: f64,
    /// W·s
    electricity: f64,
    /// The meters weren't stale all the time
    complete: bool,
}

impl Run {
    fn cop(&self) -> Option<f64> {
        (self.complete && self.electricity > 0.0).then(|| self.heat * 1000.0 / self.electricity)
    }
}

/// The live COPs, see [`Cops`]. The times are [`Meters::now`].
#[derive(Debug, Default)]
pub struct LiveCop {
    /// The compressor's last state; `None` until it came
    compressor: Option<bool>,
    defrost: bool,
    /// The mode is "no request"
    idle: bool,
    /// When the compressor last stopped
    stopped: Option<f64>,
    /// The compressor went on at this time, maybe only a blip (see
    /// [`BLIP_GAP`]): its start waits
    blip: Option<f64>,
    /// When the last defrost ended
    defrost_ended: Option<f64>,
    /// The meters' power and since when
    power: Option<(f64, f64)>,
    /// The last heat value and since when
    heat: Option<(f64, f64)>,
    run: Option<Run>,
    /// The COP of the last finished run
    last_run: Option<f64>,
}

impl LiveCop {
    /// The compressor's state came: a start begins a run (unless the start
    /// wasn't seen), ending the one before – unless it stopped around a
    /// defrost: then the run goes on. A blip after a stop is no start.
    pub fn compressor(&mut self, on: bool, t: f64) {
        match (self.compressor, on) {
            (Some(false), true) if self.idle && self.stopped.is_some_and(|s| t - s <= BLIP_GAP) => {
                self.blip = Some(t);
            }
            (Some(false), true) => self.start(t),
            (Some(true), false) => match self.blip.take() {
                Some(blip) if t - blip <= BLIP_LEN => {}
                Some(blip) => {
                    self.start(blip);
                    self.stop(t);
                }
                None => self.stop(t),
            },
            _ => {}
        }
        self.compressor = Some(on);
    }

    fn start(&mut self, t: f64) {
        if let Some(run) = &mut self.run
            && run.stopped.is_some()
            && run.defrost_stop
        {
            run.stopped = None;
            run.defrost_stop = false;
            return;
        }
        // the electricity of the run before, up to now
        self.power(self.power.map(|(_, w)| w), t);
        self.finish();
        self.run = Some(Run {
            started: t,
            stopped: None,
            defrost_stop: false,
            heat: 0.0,
            electricity: 0.0,
            complete: self.power.is_some(),
        });
    }

    fn stop(&mut self, t: f64) {
        self.stopped = Some(t);
        if let Some(run) = &mut self.run {
            run.stopped = Some(t);
            run.defrost_stop =
                self.defrost || self.defrost_ended.is_some_and(|e| t - e <= DEFROST_STOP);
        }
    }

    /// A blip that turned out to be more is a start, at its time
    fn promote(&mut self) {
        if let Some(blip) = self.blip.take() {
            self.start(blip);
        }
    }

    /// The heat pump's mode came (its code). A defrost that begins while
    /// the compressor stands still is what it stopped for.
    pub fn mode(&mut self, code: Option<&str>, t: f64) {
        let defrost = code == Some("Defrost");
        self.idle = code == Some("NoRequest");
        if !self.idle {
            self.promote();
        }
        if self.defrost && !defrost {
            self.defrost_ended = Some(t);
        }
        if defrost
            && let Some(run) = &mut self.run
            && run.stopped.is_some()
        {
            run.defrost_stop = true;
        }
        self.defrost = defrost;
    }

    /// The meters' power came; `None` while one is stale or unknown
    pub fn power(&mut self, watts: Option<f64>, t: f64) {
        if let (Some(run), Some((since, w))) = (&mut self.run, self.power) {
            run.electricity += w * (t - since.max(run.started)).max(0.0);
        }
        if watts.is_none()
            && let Some(run) = &mut self.run
        {
            run.complete = false;
        }
        self.power = watts.map(|w| (t, w));
    }

    /// A heat value came (kW): the COPs now
    pub fn heat(&mut self, kw: f64, t: f64) -> Cops {
        if self.blip.is_some_and(|blip| t - blip > BLIP_LEN) {
            self.promote();
        }
        if let (Some(run), Some((since, last))) = (&mut self.run, self.heat) {
            run.heat += last * (t - since.max(run.started)).max(0.0);
        }
        self.heat = Some((t, kw));
        // the run-on ends: by the heat, unless it stopped around a defrost,
        // or by the time
        if self.run.as_ref().is_some_and(|r| {
            r.stopped.is_some_and(|stopped| {
                t - stopped >= RUN_ON_MAX
                    || (!r.defrost_stop && t - stopped >= RUN_ON_MIN && kw <= RUN_ON_END_KW)
            })
        }) {
            self.power(self.power.map(|(_, w)| w), t);
            self.finish();
        }
        let watts = self.power.map(|(_, w)| w);
        let now = match (self.compressor, watts) {
            // with no request it's about to stop: the power falls first
            (Some(true), Some(w))
                if !self.defrost
                    && !self.idle
                    && self.defrost_ended.is_none_or(|e| t - e > COP_AFTER_DEFROST)
                    && self.blip.is_none()
                    && w >= COP_MIN_WATTS =>
            {
                Some(kw * 1000.0 / w)
            }
            _ => None,
        };
        let run = match &self.run {
            Some(run) if t - run.started < RUN_MIN_SECONDS => None,
            Some(run) => {
                // the electricity up to now, not only to the last power value
                let pending = self
                    .power
                    .map_or(0.0, |(since, w)| w * (t - since.max(run.started)).max(0.0));
                (run.complete && run.electricity + pending > 0.0)
                    .then(|| run.heat * 1000.0 / (run.electricity + pending))
            }
            None => self.last_run,
        };
        Cops {
            now,
            run,
            running: self.run.is_some(),
        }
    }

    /// The run so far is over
    fn finish(&mut self) {
        if let Some(run) = self.run.take() {
            self.last_run = run.cop();
        }
    }
}

/// What the meters' values go to
pub trait Sink: Send + Sync + 'static {
    /// The live values changed (see [`Meters::values`])
    fn update(&self, values: Vec<(String, Option<f64>, u32)>) -> impl Future<Output = ()> + Send;

    /// A meter (`id`) read: its power (W) and counter (Wh), for the history
    fn record(&self, id: &str, watts: Option<f64>, watt_hours: Option<f64>);
}

/// Which value of a meter a topic carries
#[derive(Clone, Copy)]
enum Kind {
    Power(PowerUnit),
    Energy(EnergyUnit),
}

/// Reads the meters from MQTT until the client closes; hands every change to
/// `sink`, and checks for stale meters every 10 s
pub async fn run(client: Client, meters: Arc<Mutex<Meters>>, sink: impl Sink) {
    let configs: Vec<MeterConfig> = meters
        .lock()
        .await
        .meters
        .iter()
        .map(|m| m.config.clone())
        .collect();
    let mut sources = Vec::new();
    for (index, config) in configs.iter().enumerate() {
        if let Some(s) = &config.power {
            sources.push((
                (index, Kind::Power(s.unit)),
                s.topic.clone(),
                s.json.clone(),
            ));
        }
        if let Some(s) = &config.energy {
            sources.push((
                (index, Kind::Energy(s.unit)),
                s.topic.clone(),
                s.json.clone(),
            ));
        }
        info!("Reading meter {} ({:?})", config.id, config.measures);
    }
    let mut rx = mqtt_input::subscribe(&client, sources).await;
    let mut tick = tokio::time::interval(Duration::from_secs(10));
    let mut last = Vec::new();
    let mut warned = HashSet::new();
    loop {
        tokio::select! {
            received = rx.recv() => {
                let Some(Received { key: (index, kind), value, retained, topic }) = received else { break };
                let mut meters = meters.lock().await;
                let now = meters.now();
                let meter = &mut meters.meters[index];
                let Some(value) = value else {
                    if warned.insert(topic.clone()) {
                        warn!("Meter {}: {topic} sent no number", meter.config.id);
                    }
                    continue;
                };
                match kind {
                    Kind::Power(unit) => meter.reading.power(unit.watts(value), now, retained),
                    Kind::Energy(unit) => meter.reading.energy(unit.watt_hours(value), now, retained),
                }
                if !retained {
                    sink.record(
                        &meter.config.id,
                        meter.reading.watts(now),
                        meter.reading.watt_hours(now),
                    );
                }
            }
            _ = tick.tick() => {}
        }
        let values = {
            let mut meters = meters.lock().await;
            let values = meters.values();
            let now = meters.now();
            meters.cop.power(values[0].1, now);
            meters.cop_ext.power(values[0].1, now);
            values
        };
        if values != last {
            last = values.clone();
            sink.update(values).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use heinzel_sdk::mqtt::QoS;

    fn meter(toml: &str) -> MeterConfig {
        toml::from_str(toml).unwrap()
    }

    const DS100: &str = r#"
        id = "outdoor"
        measures = ["outdoor_unit"]
        power = { topic = "energy_meter_heat_pump/state/power", unit = "W" }
        energy = { topic = "energy_meter_heat_pump/state/energy", unit = "Wh" }
    "#;

    #[test]
    fn converts_units() {
        assert_eq!(PowerUnit::KW.watts(1.5), 1500.0);
        assert_eq!(EnergyUnit::KWh.watt_hours(2.0), 2000.0);
    }

    #[test]
    fn checks_meters() {
        assert_eq!(check(&[meter(DS100)]), Ok(()));
        let mut second = meter(DS100);
        assert_eq!(
            check(&[meter(DS100), second.clone()]),
            Err(MeterConfigError::DuplicateId("outdoor".into()))
        );
        second.id = "other".into();
        assert_eq!(
            check(&[meter(DS100), second.clone()]),
            Err(MeterConfigError::DuplicatePart(
                "other".into(),
                Part::OutdoorUnit
            ))
        );
        second.measures = vec![];
        assert_eq!(
            check(&[second.clone()]),
            Err(MeterConfigError::NoParts("other".into()))
        );
        second.measures = vec![Part::BackupHeater];
        second.power = None;
        second.energy = None;
        assert_eq!(
            check(&[second.clone()]),
            Err(MeterConfigError::NoSource("other".into()))
        );
        let mut wildcard = meter(DS100);
        wildcard.power.as_mut().unwrap().topic = "meter/+/power".into();
        assert!(matches!(
            check(&[wildcard]),
            Err(MeterConfigError::InvalidTopic(..))
        ));
        let mut pointer = meter(DS100);
        pointer.energy.as_mut().unwrap().json = Some("ENERGY".into());
        assert!(matches!(
            check(&[pointer]),
            Err(MeterConfigError::InvalidPointer(..))
        ));
        let mut id = meter(DS100);
        id.id = "Outdoor Unit".into();
        assert!(matches!(check(&[id]), Err(MeterConfigError::InvalidId(_))));
    }

    #[test]
    fn rejects_unknown_parts_and_units() {
        assert!(toml::from_str::<MeterConfig>(&DS100.replace("outdoor_unit", "pump")).is_err());
        assert!(toml::from_str::<MeterConfig>(&DS100.replace("\"Wh\"", "\"MWh\"")).is_err());
    }

    #[test]
    fn goes_stale() {
        let mut r = Reading::new(true, true, None);
        assert!(r.stale(0.0));
        r.power(900.0, 0.0, true);
        r.energy(5000.0, 0.0, true);
        assert_eq!(r.watts(60.0), Some(900.0));
        assert_eq!(r.watt_hours(60.0), Some(5000.0));
        assert_eq!(r.watts(121.0), None);
        assert_eq!(r.watt_hours(121.0), None);
        r.power(800.0, 130.0, false);
        assert_eq!(r.watts(131.0), Some(800.0));
    }

    #[test]
    fn power_from_energy_steps() {
        let mut r = Reading::new(false, true, None);
        // retained: no power from it, ever
        r.energy(1000.0, 0.0, true);
        r.energy(1010.0, 10.0, false);
        assert_eq!(r.watts(10.0), None);
        // too close for a power
        r.energy(1010.0, 20.0, false);
        assert_eq!(r.watts(20.0), None);
        // 30 Wh in 60 s: 1800 W
        r.energy(1040.0, 70.0, false);
        assert_eq!(r.watts(70.0), Some(1800.0));
        // a reset: start again, no power until the next step
        r.energy(5.0, 80.0, false);
        assert_eq!(r.watts(80.0), None);
        r.energy(15.0, 116.0, false);
        assert_eq!(r.watts(116.0), Some(1000.0));
        assert_eq!(r.watt_hours(116.0), Some(15.0));
    }

    #[test]
    fn energy_from_power() {
        let mut r = Reading::new(true, false, Some(500.0));
        r.power(1000.0, 0.0, true);
        // from a retained sample: nothing integrated
        r.power(1000.0, 10.0, false);
        assert_eq!(r.watt_hours(10.0), Some(500.0));
        // 1000 → 2000 W over 36 s: 15 Wh
        r.power(2000.0, 46.0, false);
        assert!((r.watt_hours(46.0).unwrap() - 515.0).abs() < 1e-9);
        // across a gap: nothing
        r.power(2000.0, 300.0, false);
        assert!((r.watt_hours(300.0).unwrap() - 515.0).abs() < 1e-9);
    }

    #[test]
    fn sums_meters() {
        let mut outdoor = meter(DS100);
        outdoor.energy = None;
        let mut heater = meter(DS100);
        heater.id = "heater".into();
        heater.measures = vec![Part::BackupHeater];
        heater.energy = None;
        let mut meters = Meters::new(&[outdoor, heater], |_| None);
        assert_eq!(meters.parts(), vec![Part::OutdoorUnit, Part::BackupHeater]);
        let now = meters.now();
        meters.meters[0].reading.power(800.0, now, true);
        let power = |m: &Meters| m.values().into_iter().find(|v| v.0 == "power").unwrap().1;
        // one meter unknown: no sum
        assert_eq!(power(&meters), None);
        meters.meters[1].reading.power(3000.0, now, true);
        assert_eq!(power(&meters), Some(3800.0));
        let names: Vec<_> = meters.values().into_iter().map(|v| v.0).collect();
        assert_eq!(names, ["power", "energy", "outdoor_power", "heater_power"]);
    }

    struct Collect(tokio::sync::mpsc::UnboundedSender<Vec<(String, Option<f64>, u32)>>);

    impl Sink for Collect {
        async fn update(&self, values: Vec<(String, Option<f64>, u32)>) {
            let _ = self.0.send(values);
        }

        fn record(&self, _: &str, _: Option<f64>, _: Option<f64>) {}
    }

    fn value(values: &[(String, Option<f64>, u32)], name: &str) -> Option<f64> {
        values.iter().find(|v| v.0 == name).and_then(|v| v.1)
    }

    #[tokio::test]
    async fn reads_from_mqtt() {
        use heinzel_sdk::mqtt::{MemoryBroker, Options};
        let broker = MemoryBroker::new();
        let meter_side = broker.connect(&Options::new("meter", "memory"));
        // the counter was there before thermagate
        meter_side
            .publish("ds100/energy", "1234.5", QoS::AtLeastOnce, true)
            .await
            .unwrap();
        let config = meter(
            r#"
            id = "outdoor"
            measures = ["outdoor_unit"]
            power = { topic = "ds100/power", unit = "W", json = "/power" }
            energy = { topic = "ds100/energy", unit = "kWh" }
            "#,
        );
        let meters = Arc::new(Mutex::new(Meters::new(&[config], |_| None)));
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let client = broker.connect(&Options::new("thermagate", "memory"));
        tokio::spawn(run(client, meters, Collect(tx)));
        let values = rx.recv().await.unwrap();
        assert_eq!(value(&values, "energy"), Some(1234.5));
        assert_eq!(value(&values, "power"), None);
        meter_side
            .publish("ds100/power", r#"{"power": 812}"#, QoS::AtLeastOnce, false)
            .await
            .unwrap();
        let values = rx.recv().await.unwrap();
        assert_eq!(value(&values, "power"), Some(812.0));
        assert_eq!(value(&values, "energy"), Some(1234.5));
    }

    #[test]
    fn live_cops() {
        let mut cop = LiveCop::default();
        // the gateway started while it ran: no run
        cop.compressor(true, 0.0);
        cop.power(Some(1000.0), 0.0);
        let first = cop.heat(3.0, 10.0);
        assert_eq!(first.now, Some(3.0));
        assert_eq!(first.run, None);
        cop.compressor(false, 20.0);
        cop.heat(0.0, 30.0);
        // a run: 10 minutes at 1 kW, the heat rising from 1 to 4 kW
        cop.power(Some(10.0), 30.0);
        cop.compressor(true, 100.0);
        cop.power(Some(1000.0), 100.0);
        let early = cop.heat(1.0, 130.0);
        assert_eq!(early.now, Some(1.0));
        assert_eq!(early.run, None, "too early");
        let mut last = Cops::default();
        for (i, t) in (160..=700).step_by(30).enumerate() {
            last = cop.heat((1.0 + i as f64 * 0.2).min(4.0), t as f64);
        }
        assert_eq!(last.now, Some(4.0));
        let running = last.run.unwrap();
        assert!(running > 2.0 && running < 4.0, "{running}");
        // a defrost: no COP now, the run goes on
        cop.mode(Some("Defrost"), 700.0);
        let defrost = cop.heat(-2.0, 730.0);
        assert_eq!(defrost.now, None);
        cop.mode(Some("Heating"), 760.0);
        // a value counts until the next one: the defrost's -2 kW lowers it
        let after = cop.heat(4.0, 760.0);
        assert!(after.run.unwrap() < defrost.run.unwrap(), "{after:?}");
        // right after the defrost: no COP now yet
        assert_eq!(after.now, None);
        assert_eq!(cop.heat(4.0, 890.0).now, Some(4.0));
        // no request: it's about to stop
        cop.mode(Some("NoRequest"), 900.0);
        assert_eq!(cop.heat(4.0, 930.0).now, None);
        // stopping: the power falls first, the heat lags – no COP now
        cop.power(Some(200.0), 995.0);
        assert_eq!(cop.heat(4.0, 998.0).now, None);
        // stopped: the run-on adds heat with little electricity
        cop.compressor(false, 1000.0);
        cop.power(Some(30.0), 1000.0);
        let stopped = cop.heat(2.0, 1030.0);
        assert_eq!(stopped.now, None);
        let run_on = cop.heat(1.0, 1100.0).run.unwrap();
        let done = cop.heat(0.0, 1160.0).run.unwrap();
        assert!(done > run_on, "{done} {run_on}");
        // the last run's stays
        assert_eq!(cop.heat(0.0, 2000.0).run, Some(done));
        // a stale meter spoils the next run
        cop.compressor(true, 3000.0);
        cop.power(None, 3100.0);
        cop.power(Some(1000.0), 3200.0);
        assert_eq!(cop.heat(4.0, 3300.0).run, None);
    }

    #[test]
    fn live_cop_ignores_a_blip() {
        let mut cop = LiveCop::default();
        cop.mode(Some("Heating"), 0.0);
        cop.compressor(false, 0.0);
        cop.power(Some(1000.0), 0.0);
        cop.compressor(true, 100.0);
        for t in (130..=700).step_by(30) {
            cop.heat(3.0, t as f64);
        }
        // no request, it stops, goes on for 10 s, off again
        cop.mode(Some("NoRequest"), 697.0);
        cop.compressor(false, 700.0);
        cop.power(Some(30.0), 700.0);
        cop.compressor(true, 706.0);
        let blip = cop.heat(2.0, 710.0);
        assert_eq!(blip.now, None);
        cop.compressor(false, 716.0);
        // the same run's run-on goes on, and ends by the heat
        let on = cop.heat(1.0, 740.0);
        assert!(on.running && on.run.unwrap() > 2.0, "{on:?}");
        assert!(!cop.heat(0.0, 770.0).running);
        // a start later than BLIP_GAP is one
        cop.compressor(true, 790.0);
        assert_eq!(cop.run.as_ref().map(|r| r.started), Some(790.0));
        // a longer one with no request too, from its beginning
        cop.compressor(false, 1500.0);
        cop.compressor(true, 1510.0);
        cop.heat(3.0, 1550.0);
        assert_eq!(cop.run.as_ref().map(|r| r.started), Some(790.0));
        cop.heat(3.0, 1580.0);
        assert_eq!(cop.run.as_ref().map(|r| r.started), Some(1510.0));
    }

    #[test]
    fn live_cop_through_a_defrost() {
        let mut cop = LiveCop::default();
        cop.compressor(false, 0.0);
        cop.power(Some(1000.0), 0.0);
        cop.compressor(true, 100.0);
        for t in (130..=700).step_by(30) {
            cop.heat(3.0, t as f64);
        }
        // it stops, the defrost comes a moment later; the heat falls at once
        cop.compressor(false, 700.0);
        assert!(cop.heat(-1.0, 705.0).running);
        cop.mode(Some("Defrost"), 702.0);
        cop.compressor(true, 710.0);
        cop.heat(-6.0, 730.0);
        // it stops at the end of the defrost and pauses for minutes
        cop.compressor(false, 900.0);
        cop.mode(Some("Heating"), 902.0);
        for t in (930..=1200).step_by(30) {
            assert!(cop.heat(-1.0, t as f64).running, "{t}");
        }
        // the same cycle goes on
        cop.compressor(true, 1230.0);
        let going = cop.heat(2.0, 1260.0);
        assert!(going.running);
        assert!(going.run.unwrap() < 3.0);
        // a stop with no defrost: the run-on ends by the heat
        cop.compressor(false, 2000.0);
        cop.heat(0.0, 2040.0);
        assert!(!cop.heat(0.0, 2070.0).running);

        // a defrost while it runs, the stop a little later: the same cycle
        cop.compressor(true, 2500.0);
        cop.mode(Some("Defrost"), 2600.0);
        cop.mode(Some("Heating"), 2800.0);
        cop.compressor(false, 2850.0);
        assert!(cop.heat(-1.0, 2900.0).running);
        cop.compressor(true, 2950.0);
        cop.compressor(false, 2990.0);
        cop.heat(0.0, 2995.0);
        assert!(!cop.heat(0.0, 3025.0).running);

        // a defrost that isn't followed by a start ends RUN_ON_MAX after the stop
        cop.compressor(true, 3000.0);
        cop.mode(Some("Defrost"), 3600.0);
        cop.compressor(false, 3800.0);
        cop.mode(Some("Heating"), 3802.0);
        assert!(cop.heat(-1.0, 3800.0 + RUN_ON_MAX - 1.0).running);
        assert!(!cop.heat(-1.0, 3800.0 + RUN_ON_MAX).running);
    }
}
