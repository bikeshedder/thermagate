//! External temperature sensors, read from MQTT (`[[sensor]]` in the
//! config): sensors on the pipes that another program publishes. They are
//! recorded and shown; a feed/return pair of them (`[[heat_meter]]`) gives
//! a heat output of its own next to the heat pump's.

use std::{collections::HashSet, sync::Arc, time::Duration};

use heinzel_sdk::mqtt::Client;
use serde::Deserialize;
use thiserror::Error;
use tokio::{sync::Mutex, time::Instant};
use tracing::{info, warn};

use crate::mqtt_input::{self, Received};

/// The pseudo device of the sensors' live values and history series
pub const DEVICE: &str = "sensor";

/// Decimals of a sensor's value, live and in the history
pub const SCALE: u32 = 2;

fn default_stale_after() -> f64 {
    120.0
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Deserialize)]
pub enum SensorUnit {
    /// °C
    #[default]
    C,
}

/// A sensor: `[[sensor]]` in the config
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SensorConfig {
    /// Names its history series and live value (`sensor/<id>`): keep it
    pub id: String,
    /// Shown in the UI; the id without it
    pub name: Option<String>,
    pub topic: String,
    #[serde(default)]
    pub unit: SensorUnit,
    /// The value inside a JSON payload (RFC 6901 pointer); without it the
    /// payload is a plain number
    pub json: Option<String>,
    /// Added to every reading (K): from a calibration
    #[serde(default)]
    pub offset: f64,
    /// Seconds without a message until the value is unknown
    #[serde(default = "default_stale_after")]
    pub stale_after: f64,
}

/// `[[heat_meter]]`: a heat meter worked out from a feed/return pair of
/// sensors and the heat pump's volume flow. Only one for now: the flow is
/// the heat pump's, so a second pair would have nothing to measure with.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HeatMeterConfig {
    pub id: String,
    /// Shown in the UI
    pub name: Option<String>,
    pub feed: String,
    #[serde(rename = "return")]
    pub return_: String,
}

#[derive(Debug, Error, PartialEq)]
pub enum SensorConfigError {
    #[error("sensor id `{0}`: only a–z, 0–9 and _")]
    InvalidId(String),
    #[error("sensor `{0}` is configured twice")]
    DuplicateId(String),
    #[error("sensor `{0}`: topic `{1}` must name one topic, without + or #")]
    InvalidTopic(String, String),
    #[error("sensor `{0}`: `json = \"{1}\"` must start with /")]
    InvalidPointer(String, String),
    #[error("sensor `{0}`: `stale_after` must be positive")]
    InvalidStaleAfter(String),
    #[error("heat meter id `{0}`: only a–z, 0–9 and _")]
    InvalidHeatMeterId(String),
    #[error("only one [[heat_meter]] for now: its flow is the heat pump's")]
    TooManyHeatMeters,
    #[error("heat meter `{0}` names `{1}`, which is no [[sensor]]")]
    UnknownSensor(String, String),
    #[error("heat meter `{0}` needs two different sensors for feed and return")]
    SameSensor(String),
}

/// An id: a–z, 0–9 and _
fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// Checks the sensors and the heat meters' pairs
pub fn check(
    sensors: &[SensorConfig],
    heat_meters: &[HeatMeterConfig],
) -> Result<(), SensorConfigError> {
    let mut ids = HashSet::new();
    for sensor in sensors {
        let id = &sensor.id;
        if !valid_id(id) {
            return Err(SensorConfigError::InvalidId(id.clone()));
        }
        if !ids.insert(id.as_str()) {
            return Err(SensorConfigError::DuplicateId(id.clone()));
        }
        if !mqtt_input::valid_topic(&sensor.topic) {
            return Err(SensorConfigError::InvalidTopic(
                id.clone(),
                sensor.topic.clone(),
            ));
        }
        if let Some(pointer) = &sensor.json
            && !mqtt_input::valid_pointer(pointer)
        {
            return Err(SensorConfigError::InvalidPointer(
                id.clone(),
                pointer.clone(),
            ));
        }
        if sensor.stale_after.is_nan() || sensor.stale_after <= 0.0 {
            return Err(SensorConfigError::InvalidStaleAfter(id.clone()));
        }
    }
    if heat_meters.len() > 1 {
        return Err(SensorConfigError::TooManyHeatMeters);
    }
    for meter in heat_meters {
        if !valid_id(&meter.id) {
            return Err(SensorConfigError::InvalidHeatMeterId(meter.id.clone()));
        }
        for id in [&meter.feed, &meter.return_] {
            if !ids.contains(id.as_str()) {
                return Err(SensorConfigError::UnknownSensor(
                    meter.id.clone(),
                    id.clone(),
                ));
            }
        }
        if meter.feed == meter.return_ {
            return Err(SensorConfigError::SameSensor(meter.id.clone()));
        }
    }
    Ok(())
}

/// The sensors being read: their latest values, the offset applied
pub struct Sensors {
    pub configs: Vec<SensorConfig>,
    /// °C, and when it came
    values: Vec<Option<(f64, Instant)>>,
}

impl Sensors {
    pub fn new(configs: &[SensorConfig]) -> Self {
        Self {
            configs: configs.to_vec(),
            values: vec![None; configs.len()],
        }
    }

    /// A reading of sensor `index` came: the value with its offset
    fn set(&mut self, index: usize, raw: f64, now: Instant) -> f64 {
        let value = raw + self.configs[index].offset;
        self.values[index] = Some((value, now));
        value
    }

    fn fresh(&self, index: usize, now: Instant) -> Option<f64> {
        let stale_after = Duration::from_secs_f64(self.configs[index].stale_after);
        self.values[index]
            .filter(|(_, at)| now.duration_since(*at) <= stale_after)
            .map(|(value, _)| value)
    }

    /// The value of sensor `id` (°C), unless unknown or stale
    pub fn value(&self, id: &str) -> Option<f64> {
        let index = self.configs.iter().position(|c| c.id == id)?;
        self.fresh(index, Instant::now())
    }
}

/// What the sensors' values go to
pub trait Sink: Send + Sync + 'static {
    /// The live value of sensor `id` changed; `None`: unknown
    fn update(&self, id: &str, value: Option<f64>) -> impl Future<Output = ()> + Send;

    /// Sensor `id` read `value` (°C), for the history
    fn record(&self, id: &str, value: f64);
}

/// Reads the sensors from MQTT until the client closes; hands every value
/// to `sink`, and every 10 s makes the stale ones unknown
pub async fn run(client: Client, sensors: Arc<Mutex<Sensors>>, sink: impl Sink) {
    let configs = sensors.lock().await.configs.clone();
    let sources = configs
        .iter()
        .enumerate()
        .map(|(index, c)| (index, c.topic.clone(), c.json.clone()))
        .collect();
    info!("Reading {} sensor(s) from MQTT", configs.len());
    let mut rx = mqtt_input::subscribe(&client, sources).await;
    let mut tick = tokio::time::interval(Duration::from_secs(10));
    let mut warned = HashSet::new();
    let mut known = vec![false; configs.len()];
    loop {
        tokio::select! {
            received = rx.recv() => {
                let Some(Received { key: index, value, retained, topic }) = received else { break };
                let id = &configs[index].id;
                let Some(raw) = value else {
                    if warned.insert(topic.clone()) {
                        warn!("Sensor {id}: {topic} sent no number");
                    }
                    continue;
                };
                let value = sensors.lock().await.set(index, raw, Instant::now());
                known[index] = true;
                // a retained value may be old: shown, not recorded
                if !retained {
                    sink.record(id, value);
                }
                sink.update(id, Some(value)).await;
            }
            _ = tick.tick() => {
                let now = Instant::now();
                let stale: Vec<usize> = {
                    let sensors = sensors.lock().await;
                    (0..configs.len())
                        .filter(|i| known[*i] && sensors.fresh(*i, now).is_none())
                        .collect()
                };
                for index in stale {
                    known[index] = false;
                    warn!("Sensor {}: nothing for {} s", configs[index].id, configs[index].stale_after);
                    sink.update(&configs[index].id, None).await;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sensors(toml: &str) -> Vec<SensorConfig> {
        #[derive(Deserialize)]
        struct Wrapper {
            sensor: Vec<SensorConfig>,
        }
        toml::from_str::<Wrapper>(toml).unwrap().sensor
    }

    const PAIR: &str = r#"
        [[sensor]]
        id = "hp_feed"
        name = "Kompressor VL"
        topic = "nrg/ds18b20/00000ff854d3"

        [[sensor]]
        id = "hp_return"
        topic = "nrg/ds18b20/00000ff8e614"
        offset = -0.25
        stale_after = 90
    "#;

    fn heat(feed: &str, return_: &str) -> Vec<HeatMeterConfig> {
        vec![HeatMeterConfig {
            id: "heat_pump".into(),
            name: None,
            feed: feed.into(),
            return_: return_.into(),
        }]
    }

    #[test]
    fn checks() {
        let pair = sensors(PAIR);
        assert_eq!(pair[0].unit, SensorUnit::C);
        assert_eq!(pair[0].stale_after, 120.0);
        assert_eq!(pair[1].offset, -0.25);
        assert_eq!(check(&pair, &heat("hp_feed", "hp_return")), Ok(()));
        assert_eq!(
            check(&pair, &heat("hp_feed", "nope")),
            Err(SensorConfigError::UnknownSensor(
                "heat_pump".into(),
                "nope".into()
            ))
        );
        assert_eq!(
            check(&pair, &heat("hp_feed", "hp_feed")),
            Err(SensorConfigError::SameSensor("heat_pump".into()))
        );
        let two = [heat("hp_feed", "hp_return"), heat("hp_return", "hp_feed")].concat();
        assert_eq!(
            check(&pair, &two),
            Err(SensorConfigError::TooManyHeatMeters)
        );
        let mut meter = heat("hp_feed", "hp_return");
        meter[0].id = "Heat pump".into();
        assert!(matches!(
            check(&pair, &meter),
            Err(SensorConfigError::InvalidHeatMeterId(_))
        ));
        let mut twice = pair.clone();
        twice[1].id = "hp_feed".into();
        assert_eq!(
            check(&twice, &[]),
            Err(SensorConfigError::DuplicateId("hp_feed".into()))
        );
        let mut wildcard = pair.clone();
        wildcard[0].topic = "nrg/ds18b20/#".into();
        assert!(matches!(
            check(&wildcard, &[]),
            Err(SensorConfigError::InvalidTopic(..))
        ));
        let mut id = pair;
        id[0].id = "Feed".into();
        assert!(matches!(
            check(&id, &[]),
            Err(SensorConfigError::InvalidId(_))
        ));
    }

    #[test]
    fn offset_and_stale() {
        let mut s = Sensors::new(&sensors(PAIR));
        let start = Instant::now();
        assert_eq!(s.set(1, 31.5, start), 31.25);
        assert_eq!(s.fresh(1, start + Duration::from_secs(90)), Some(31.25));
        assert_eq!(s.fresh(1, start + Duration::from_secs(91)), None);
        assert_eq!(s.fresh(0, start), None);
    }

    /// Hands what `run` passes on to the test
    struct Collect(tokio::sync::mpsc::UnboundedSender<(String, Option<f64>, bool)>);

    impl Sink for Collect {
        async fn update(&self, id: &str, value: Option<f64>) {
            let _ = self.0.send((id.to_owned(), value, false));
        }

        fn record(&self, id: &str, value: f64) {
            let _ = self.0.send((id.to_owned(), Some(value), true));
        }
    }

    #[tokio::test]
    async fn reads_from_mqtt() {
        use heinzel_sdk::mqtt::{MemoryBroker, Options, QoS};
        let broker = MemoryBroker::new();
        let publisher = broker.connect(&Options::new("ds18b20", "memory"));
        // retained from before: shown, not recorded
        publisher
            .publish("nrg/ds18b20/00000ff8e614", "31.5", QoS::AtLeastOnce, true)
            .await
            .unwrap();
        let sensors = Arc::new(Mutex::new(Sensors::new(&sensors(PAIR))));
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let client = broker.connect(&Options::new("thermagate", "memory"));
        tokio::spawn(run(client, sensors.clone(), Collect(tx)));
        assert_eq!(
            rx.recv().await.unwrap(),
            ("hp_return".into(), Some(31.25), false)
        );
        publisher
            .publish(
                "nrg/ds18b20/00000ff854d3",
                "34.625",
                QoS::AtLeastOnce,
                false,
            )
            .await
            .unwrap();
        assert_eq!(
            rx.recv().await.unwrap(),
            ("hp_feed".into(), Some(34.625), true)
        );
        assert_eq!(
            rx.recv().await.unwrap(),
            ("hp_feed".into(), Some(34.625), false)
        );
        assert_eq!(sensors.lock().await.value("hp_feed"), Some(34.625));
    }
}
