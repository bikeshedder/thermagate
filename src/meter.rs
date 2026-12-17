//! External electricity meters, read from MQTT: what another program
//! publishes for a meter on the heat pump's supply (`[[meter]]` in the
//! config). Each meter measures one or more parts of the heat pump; the
//! meters add up.
//!
//! A meter gives its power, its energy counter or both. With only the
//! counter, the power comes from its steps; with only the power, the energy
//! is integrated from it.

use std::{collections::HashSet, fmt, sync::Arc, time::Duration};

use heinzel_sdk::mqtt::{Client, QoS, Subscription};
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;
use thiserror::Error;
use tokio::{sync::Mutex, time::Instant};
use tracing::{info, warn};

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
            if topic.is_empty() || topic.contains(['+', '#']) {
                return Err(MeterConfigError::InvalidTopic(id.clone(), topic.clone()));
            }
            if let Some(pointer) = json
                && !pointer.starts_with('/')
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

/// The number in `payload`: the payload itself, or the value at `pointer`
/// in a JSON payload
pub fn parse(payload: &[u8], pointer: Option<&str>) -> Option<f64> {
    let text = std::str::from_utf8(payload).ok()?.trim();
    let value = match pointer {
        None => text.parse::<f64>().ok()?,
        Some(pointer) => {
            let json: Json = serde_json::from_str(text).ok()?;
            match json.pointer(pointer)? {
                Json::Number(n) => n.as_f64()?,
                Json::String(s) => s.trim().parse().ok()?,
                _ => return None,
            }
        }
    };
    value.is_finite().then_some(value)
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
    /// The COP of the last minutes
    pub cop: LiveCop,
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

/// How long the live COP looks back, in seconds
pub const COP_WINDOW: f64 = 600.0;

/// How much of the start of the window samples may miss, in seconds
const COP_SLACK: f64 = 60.0;

/// Below this many W the COP isn't worth showing
const COP_MIN_WATTS: f64 = 50.0;

/// The COP of the last [`COP_WINDOW`] seconds: the heat's average over the
/// metered power's. Only while the compressor ran the whole window without
/// a defrost and the meters weren't stale. The times are [`Meters::now`].
#[derive(Debug, Default)]
pub struct LiveCop {
    /// (t, W) of the meters together
    power: Vec<(f64, f64)>,
    /// (t, kW)
    heat: Vec<(f64, f64)>,
    running_since: Option<f64>,
    /// When the last defrost was seen; `INFINITY` while it lasts
    defrost: Option<f64>,
}

impl LiveCop {
    /// The compressor's state came
    pub fn compressor(&mut self, on: bool, t: f64) {
        match (on, self.running_since) {
            (true, None) => self.running_since = Some(t),
            (false, _) => self.running_since = None,
            _ => {}
        }
    }

    /// The heat pump's mode came: whether it defrosts
    pub fn mode(&mut self, defrost: bool, t: f64) {
        match (defrost, self.defrost) {
            (true, _) => self.defrost = Some(f64::INFINITY),
            (false, Some(f64::INFINITY)) => self.defrost = Some(t),
            _ => {}
        }
    }

    /// The meters' power came; `None` while one is stale or unknown
    pub fn power(&mut self, watts: Option<f64>, t: f64) {
        match watts {
            Some(watts) if self.power.last().is_none_or(|(_, w)| *w != watts) => {
                self.power.push((t, watts));
                prune(&mut self.power, t);
            }
            Some(_) => {}
            None => self.power.clear(),
        }
    }

    /// A heat value came (kW): the COP now, if there is one
    pub fn heat(&mut self, kw: f64, t: f64) -> Option<f64> {
        self.heat.push((t, kw));
        prune(&mut self.heat, t);
        let start = t - COP_WINDOW;
        if self.running_since.is_none_or(|since| since > start)
            || self.defrost.is_some_and(|d| d > start)
        {
            return None;
        }
        let heat = average(&self.heat, start, t)?;
        let watts = average(&self.power, start, t)?;
        (watts >= COP_MIN_WATTS).then(|| heat * 1000.0 / watts)
    }
}

/// Drops the samples that ended before the window, keeping the one that
/// holds at its start
fn prune(samples: &mut Vec<(f64, f64)>, now: f64) {
    let start = now - COP_WINDOW;
    let held = samples.iter().rposition(|(t, _)| *t <= start).unwrap_or(0);
    samples.drain(..held);
}

/// The average of `samples` over `from..to`, each held until the next;
/// unknown if they start more than [`COP_SLACK`] late
fn average(samples: &[(f64, f64)], from: f64, to: f64) -> Option<f64> {
    if samples.first()?.0 > from + COP_SLACK {
        return None;
    }
    let mut area = 0.0;
    for (i, (t, value)) in samples.iter().enumerate() {
        let end = samples.get(i + 1).map_or(to, |(next, _)| *next).min(to);
        let begin = t.max(from);
        if end > begin {
            area += value * (end - begin);
        }
    }
    let covered = to - samples[0].0.max(from);
    (covered > 0.0).then(|| area / covered)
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
    let mut subscriptions: Vec<(usize, Kind, Option<String>, Subscription)> = Vec::new();
    let configs: Vec<MeterConfig> = meters
        .lock()
        .await
        .meters
        .iter()
        .map(|m| m.config.clone())
        .collect();
    for (index, config) in configs.iter().enumerate() {
        let sources = [
            config
                .power
                .as_ref()
                .map(|s| (&s.topic, Kind::Power(s.unit), s.json.clone())),
            config
                .energy
                .as_ref()
                .map(|s| (&s.topic, Kind::Energy(s.unit), s.json.clone())),
        ];
        for (topic, kind, json) in sources.into_iter().flatten() {
            match client.subscribe(topic.clone(), QoS::AtLeastOnce).await {
                Ok(subscription) => subscriptions.push((index, kind, json, subscription)),
                Err(e) => warn!("Meter {}: can't subscribe to {topic}: {e}", config.id),
            }
        }
        info!("Reading meter {} ({:?})", config.id, config.measures);
    }
    let (tx, mut rx) = tokio::sync::mpsc::channel(64);
    for (index, kind, json, mut subscription) in subscriptions {
        let tx = tx.clone();
        tokio::spawn(async move {
            while let Some(message) = subscription.recv().await {
                let value = parse(&message.payload, json.as_deref());
                let received = (index, kind, value, message.retain, message.topic);
                if tx.send(received).await.is_err() {
                    break;
                }
            }
        });
    }
    drop(tx);
    let mut tick = tokio::time::interval(Duration::from_secs(10));
    let mut last = Vec::new();
    let mut warned = HashSet::new();
    loop {
        tokio::select! {
            received = rx.recv() => {
                let Some((index, kind, value, retained, topic)) = received else { break };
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
    fn parses_plain_and_json_payloads() {
        assert_eq!(parse(b"1234.5", None), Some(1234.5));
        assert_eq!(parse(b" 42\n", None), Some(42.0));
        assert_eq!(parse(b"on", None), None);
        assert_eq!(parse(b"NaN", None), None);
        let json = br#"{"ENERGY": {"Power": 812, "Total": "3.25"}}"#;
        assert_eq!(parse(json, Some("/ENERGY/Power")), Some(812.0));
        assert_eq!(parse(json, Some("/ENERGY/Total")), Some(3.25));
        assert_eq!(parse(json, Some("/ENERGY/Missing")), None);
        assert_eq!(parse(b"12", Some("/x")), None);
    }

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
    fn live_cop() {
        let mut cop = LiveCop::default();
        cop.compressor(true, 0.0);
        cop.mode(false, 0.0);
        let mut results = Vec::new();
        for t in (0..=700).step_by(10) {
            cop.power(Some(if t % 20 == 0 { 900.0 } else { 1100.0 }), t as f64);
            results.push(cop.heat(4.0, t as f64));
        }
        // not yet running the whole window
        assert_eq!(results[50], None);
        let now = results[70].unwrap();
        assert!((now - 4.0).abs() < 0.01, "{now}");
        // a defrost: nothing until it is a window ago
        cop.mode(true, 710.0);
        assert_eq!(cop.heat(4.0, 720.0), None);
        cop.mode(false, 900.0);
        for t in (730..=1490).step_by(10) {
            assert_eq!(cop.heat(4.0, t as f64), None, "{t}");
        }
        assert!(cop.heat(4.0, 1510.0).is_some());
        // a stale meter
        cop.power(None, 1520.0);
        assert_eq!(cop.heat(4.0, 1530.0), None);
        // the compressor stopped
        cop.power(Some(1000.0), 1530.0);
        cop.compressor(false, 1540.0);
        cop.compressor(true, 1550.0);
        assert_eq!(cop.heat(4.0, 2100.0), None);
        assert!(cop.heat(4.0, 2200.0).is_some());
    }
}
