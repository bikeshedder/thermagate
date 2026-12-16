//! Publishing the params to MQTT and announcing them to Home Assistant.
//!
//! The gateway is the root device (`thermagate`), every CAN device with a
//! published param is a child (`hg1`, `outdoor`, …) once it was found on the
//! bus, every published param an entity of its device: `thermagate/state/hg1/outside_temp`. Home
//! Assistant identifies the devices by their CAN address and the entities by
//! their param ID (`thermagate_0180_0930`), so renaming them keeps the
//! entities.

use std::{collections::HashMap, sync::Mutex};

use heinzel_sdk::{
    Category, Device as _, DeviceHandle, DynValue, EntityBuilder, EntitySet, Info, Numeric,
    Running, Sensor, Settings, State,
    hass::Component,
    vocabulary::{
        BinarySensorDeviceClass, SensorDeviceClass, StateClass, Unit as HassUnit,
        unit::{
            UnitOfElectricCurrent, UnitOfEnergy, UnitOfPower, UnitOfPressure, UnitOfRatio,
            UnitOfTemperature, UnitOfTime, UnitOfVolumeFlowRate,
        },
    },
};
use num_traits::ToPrimitive;
use tokio::sync::watch;

use crate::{
    can::{device::Device, driver::BusState},
    catalog::param::{Param, ParamType},
    config::{Config, Language},
    model::{unit::Unit, value::Value},
};

/// The gateway, root of the device tree. Home Assistant only shows a
/// device with an entity, so it has one.
#[derive(heinzel_sdk::Device)]
#[device(
    manufacturer = "Thermagate",
    model = "Thermagate",
    sw_version = env!("CARGO_PKG_VERSION")
)]
pub struct Gateway {
    /// Whether the CAN bus is connected.
    #[entity(
        name = "CAN bus",
        category = Category::Diagnostic,
        device_class = BinarySensorDeviceClass::Connectivity
    )]
    can_bus: Sensor<bool>,
}

/// A device on the CAN bus.
#[derive(heinzel_sdk::Device)]
#[device(manufacturer = "ROTEX / Daikin")]
pub struct BusDevice;

type Command = std::convert::Infallible;

/// The published params, by device and param ID.
type Entities = HashMap<(Device, u16), Entity>;

/// A published param.
struct Entity {
    state: State<DynValue>,
    /// Liters per hour, published as m³/h.
    liters_per_hour: bool,
}

/// Publishes the values of the configured params.
pub struct Publisher {
    entities: Mutex<Entities>,
    handle: DeviceHandle<Command>,
    /// The name of the gateway, which prefixes the device names.
    name: String,
    language: Language,
}

impl Publisher {
    /// Connects to the broker and announces the gateway and the state of the
    /// CAN bus. The devices follow with [`add_device`](Self::add_device).
    pub async fn start(
        config: &Config,
        bus: watch::Receiver<BusState>,
    ) -> Result<Self, heinzel_sdk::Error> {
        let settings =
            Settings::from(config.mqtt.clone()).home_assistant_config(&config.home_assistant);
        Self::start_with(config, settings, bus).await
    }

    /// Like [`start`](Self::start) with `settings`, e.g. on a broker in memory.
    async fn start_with(
        config: &Config,
        settings: Settings,
        mut bus: watch::Receiver<BusState>,
    ) -> Result<Self, heinzel_sdk::Error> {
        let Running {
            entities: gateway,
            handle,
            ..
        } = Gateway::builder(config.device.id.clone())
            .name(config.device.name.clone())
            .start(settings)
            .await?;
        tokio::spawn(async move {
            loop {
                let connected = *bus.borrow_and_update() == BusState::Connected;
                gateway.can_bus.publish(connected);
                if bus.changed().await.is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            entities: Mutex::default(),
            handle,
            name: config.device.name.clone(),
            language: config.language,
        })
    }

    /// Announces `device` with its software version and the entities of
    /// `params`, whose values are published from now on.
    pub async fn add_device(
        &self,
        device: Device,
        sw_version: Option<String>,
        params: &[&Param],
    ) -> Result<(), heinzel_sdk::Error> {
        let mut child = BusDevice::builder(device.key())
            .key(format!("{:04x}", device.id()))
            .name(format!("{} {}", self.name, device));
        if let Some(sw_version) = sw_version {
            child = child.info(Info::default().sw_version(sw_version));
        }
        let entities: Vec<_> = params
            .iter()
            .map(|param| {
                let entity = Entity {
                    state: add_param(&mut child, param, self.language),
                    liters_per_hour: param.unit() == Some(Unit::LitersPerHour),
                };
                ((device, param.id), entity)
            })
            .collect();
        self.handle.add_child(self.handle.id(), child).await?;
        self.entities.lock().unwrap().extend(entities);
        Ok(())
    }

    /// Publishes the value of `param` of `device`; unknown if `None`. Does
    /// nothing if the param isn't published.
    pub fn publish(&self, device: Device, param: &Param, value: Option<&Value>) {
        let entities = self.entities.lock().unwrap();
        let Some(entity) = entities.get(&(device, param.id)) else {
            return;
        };
        match value.and_then(|value| dyn_value(value, entity.liters_per_hour)) {
            Some(value) => entity.state.publish(value),
            None => entity.state.clear(),
        }
    }
}

/// Adds the entity of `param` to `set`.
fn add_param(set: &mut EntitySet<Command>, param: &Param, language: Language) -> State<DynValue> {
    let id = param.name.to_lowercase();
    let key = format!("{:04x}", param.id);
    let name = match language {
        Language::DE => param.label.de,
        Language::EN => param.label.en,
    }
    .to_string();
    let unit = param.unit();
    match &param.r#type {
        ParamType::Bool(_) => set.sensor::<bool>(id).key(key).name(name).into(),
        ParamType::Dec(_) => numeric(set.sensor::<f64>(id), param)
            .key(key)
            .name(name)
            .into(),
        // Liters per hour become m³/h, which needs a float.
        _ if unit == Some(Unit::LitersPerHour) => numeric(set.sensor::<f64>(id), param)
            .key(key)
            .name(name)
            .into(),
        ParamType::I8(_) | ParamType::I16(_) | ParamType::U16(_) => {
            numeric(set.sensor::<i64>(id), param)
                .key(key)
                .name(name)
                .into()
        }
        ParamType::Enum8(e) => set
            .sensor::<String>(id)
            .key(key)
            .name(name)
            .options(e.variants.iter().map(|v| v.code.to_string()))
            .into(),
        ParamType::Enum16(e) => set
            .sensor::<String>(id)
            .key(key)
            .name(name)
            .options(e.variants.iter().map(|v| v.code.to_string()))
            .into(),
        ParamType::Time(_) | ParamType::TimeRange(_) => {
            set.sensor::<String>(id).key(key).name(name).into()
        }
    }
}

/// Home Assistant's unit of `unit`, with the state class and device class
/// where they differ from heinzel's defaults.
fn hass_unit(
    unit: Unit,
    param: &Param,
) -> (HassUnit, Option<StateClass>, Option<SensorDeviceClass>) {
    match unit {
        Unit::DegCelsius => (UnitOfTemperature::Celsius.into(), None, None),
        // A temperature *difference* (hysteresis, spread): converted as a
        // difference, not as an absolute temperature.
        Unit::Kelvin => (
            UnitOfTemperature::Kelvin.into(),
            None,
            Some(SensorDeviceClass::TemperatureDelta),
        ),
        Unit::KiloWatt => (UnitOfPower::KiloWatt.into(), None, None),
        Unit::KiloWattHours => (UnitOfEnergy::KiloWattHour.into(), None, None),
        Unit::LitersPerHour => (UnitOfVolumeFlowRate::CubicMetersPerHour.into(), None, None),
        // The unit implies no device class.
        Unit::Bar => (
            UnitOfPressure::Bar.into(),
            None,
            Some(SensorDeviceClass::Pressure),
        ),
        // Read-only hours are operating hours, which only increase.
        Unit::Hours => (
            UnitOfTime::Hours.into(),
            (!param.write).then_some(StateClass::TotalIncreasing),
            None,
        ),
        Unit::Percent => (UnitOfRatio::Percentage.into(), None, None),
        Unit::Ampere => (UnitOfElectricCurrent::Ampere.into(), None, None),
        Unit::Minutes => (UnitOfTime::Minutes.into(), None, None),
        Unit::Seconds => (UnitOfTime::Seconds.into(), None, None),
    }
}

/// Configures the unit of a numeric `sensor` and what follows from it.
/// Writable params are settings: Home Assistant keeps the history of their
/// changes, but no statistics (no state class).
fn numeric<'a, T>(
    mut sensor: EntityBuilder<'a, Sensor<T>>,
    param: &Param,
) -> EntityBuilder<'a, Sensor<T>>
where
    T: Numeric<SensorClass = SensorDeviceClass>,
{
    if let Some(unit) = param.unit() {
        let (hass_unit, state_class, device_class) = hass_unit(unit, param);
        sensor = sensor
            .unit(hass_unit)
            .maybe(state_class, |sensor, class| sensor.state_class(class))
            .maybe(device_class, |sensor, class| sensor.device_class(class));
    }
    if !param.write {
        return sensor;
    }
    sensor.hass(|component| {
        if let Component::Sensor(sensor) = component {
            sensor.state_class = None;
        }
    })
}

/// The value as published; `None` for an enum value without a name.
fn dyn_value(value: &Value, liters_per_hour: bool) -> Option<DynValue> {
    let number = |v: f64| {
        if liters_per_hour {
            DynValue::Float(v / 1000.0)
        } else {
            DynValue::Float(v)
        }
    };
    Some(match value {
        Value::Bool(v) => DynValue::Boolean(*v),
        Value::I8(v) if liters_per_hour => number(f64::from(*v)),
        Value::I16(v) if liters_per_hour => number(f64::from(*v)),
        Value::U16(v) if liters_per_hour => number(f64::from(*v)),
        Value::I8(v) => DynValue::Integer(i64::from(*v)),
        Value::I16(v) => DynValue::Integer(i64::from(*v)),
        Value::U16(v) => DynValue::Integer(i64::from(*v)),
        Value::Dec(v) => number(v.to_f64()?),
        Value::Enum8(_, code) => DynValue::String(code.as_ref()?.to_string()),
        Value::Enum16(_, code) => DynValue::String(code.as_ref()?.to_string()),
        Value::Time(v) => DynValue::String(v.to_string()),
        Value::TimeRange(v) => DynValue::String(v.to_string()),
    })
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use crate::catalog::Catalog;
    use heinzel_sdk::mqtt::MemoryBroker;
    use rust_decimal::Decimal;
    use serde_json::Value as Json;

    use super::*;

    const PARAMS: &str = r#"
        [[params]]
        device = "HG1"
        param = "outside_temp"
        [[params]]
        device = "HG1"
        param = "v"
        [[params]]
        device = "HG1"
        param = "water_pressure"
        [[params]]
        device = "HG1"
        param = "runtime_compressor"
        [[params]]
        device = "HG1"
        param = "heating_support_hysteresis"
        [[params]]
        device = "HG1"
        param = "operating_mode"
        [[params]]
        device = "HG1"
        param = "energy_hp_total"
        [[params]]
        device = "Outdoor"
        param = "status_compressor"
        [[params]]
        device = "HC1"
        param = "outside_temp"
        publish = false
    "#;

    struct Running {
        broker: MemoryBroker,
        publisher: Publisher,
        catalog: Catalog,
        bus: watch::Sender<BusState>,
    }

    async fn start(toml: &str) -> Running {
        let config = Config::from_toml(toml).unwrap();
        let catalog = Catalog::load().unwrap();
        config.check_params(&catalog).unwrap();
        let broker = MemoryBroker::new();
        let settings = Settings::memory(&broker).home_assistant_config(&config.home_assistant);
        let (bus, bus_state) = watch::channel(BusState::Connecting);
        let publisher = Publisher::start_with(&config, settings, bus_state)
            .await
            .unwrap();
        let mut by_device: Vec<(Device, Vec<&Param>)> = Vec::new();
        for param in config.params.iter().filter(|param| param.publish) {
            let catalog_param = catalog.param_by_name(&param.param).unwrap();
            match by_device
                .iter_mut()
                .find(|(device, _)| *device == param.device)
            {
                Some((_, params)) => params.push(catalog_param),
                None => by_device.push((param.device, vec![catalog_param])),
            }
        }
        for (device, params) in by_device {
            let sw_version = (device == Device::HG1).then(|| "425".to_string());
            publisher
                .add_device(device, sw_version, &params)
                .await
                .unwrap();
        }
        Running {
            broker,
            publisher,
            catalog,
            bus,
        }
    }

    impl Running {
        fn retained(&self, topic: &str) -> Option<String> {
            self.broker
                .retained(topic)
                .map(|message| String::from_utf8_lossy(&message.payload).into_owned())
        }

        /// Waits for the retained value of `topic` to become `expected`.
        async fn wait_for(&self, topic: &str, expected: Option<&str>) {
            for _ in 0..100 {
                if self.retained(topic).as_deref() == expected {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            panic!("{topic} is {:?}, not {expected:?}", self.retained(topic));
        }

        async fn discovery(&self, device: &str) -> Json {
            let topic = format!("homeassistant/device/{device}/config");
            for _ in 0..100 {
                if let Some(payload) = self.retained(&topic) {
                    return serde_json::from_str(&payload).unwrap();
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            panic!("no discovery on {topic}");
        }

        fn key(&self, param: &str) -> String {
            format!("{:04x}", self.catalog.param_by_name(param).unwrap().id)
        }

        fn param(&self, param: &str) -> &Param {
            self.catalog.param_by_name(param).unwrap()
        }
    }

    #[tokio::test]
    async fn announces_devices_by_address_and_params_by_id() {
        let running = start(PARAMS).await;
        let hg1 = running.discovery("thermagate_0180").await;
        assert_eq!(
            hg1["device"]["identifiers"],
            serde_json::json!(["thermagate_0180"])
        );
        assert_eq!(hg1["device"]["via_device"], "thermagate");
        assert_eq!(hg1["device"]["name"], "Thermagate HG1");
        assert_eq!(hg1["device"]["sw_version"], "425");
        let key = running.key("outside_temp");
        let outside_temp = &hg1["components"][&key];
        assert_eq!(outside_temp["unique_id"], format!("thermagate_0180_{key}"));
        assert_eq!(
            outside_temp["default_entity_id"],
            "sensor.thermagate_hg1_outside_temp"
        );
        assert_eq!(
            outside_temp["state_topic"],
            "thermagate/state/hg1/outside_temp"
        );
        assert_eq!(outside_temp["name"], "Außentemperatur");
        assert_eq!(outside_temp["device_class"], "temperature");
        assert_eq!(outside_temp["unit_of_measurement"], "°C");

        let outdoor = running.discovery("thermagate_0500").await;
        let compressor = &outdoor["components"][&running.key("status_compressor")];
        assert_eq!(compressor["platform"], "binary_sensor");
        assert_eq!(compressor["payload_on"], "true");

        let gateway = running.discovery("thermagate").await;
        let can_bus = &gateway["components"]["can_bus"];
        assert_eq!(can_bus["platform"], "binary_sensor");
        assert_eq!(can_bus["device_class"], "connectivity");
        assert_eq!(can_bus["entity_category"], "diagnostic");
        assert_eq!(can_bus["state_topic"], "thermagate/state/can_bus");

        // Not published, so no device for HC1.
        assert_eq!(
            running.retained("homeassistant/device/thermagate_0300/config"),
            None
        );
        assert_eq!(running.publisher.entities.lock().unwrap().len(), 8);
    }

    #[tokio::test]
    async fn units_and_classes() {
        let running = start(PARAMS).await;
        let hg1 = running.discovery("thermagate_0180").await;
        let component = |param: &str| hg1["components"][&running.key(param)].clone();

        let v = component("v");
        assert_eq!(v["unit_of_measurement"], "m³/h");
        assert_eq!(v["device_class"], "volume_flow_rate");

        let pressure = component("water_pressure");
        assert_eq!(pressure["unit_of_measurement"], "bar");
        assert_eq!(pressure["device_class"], "pressure");

        let runtime = component("runtime_compressor");
        assert_eq!(runtime["unit_of_measurement"], "h");
        assert_eq!(runtime["state_class"], "total_increasing");

        // A setting: a temperature difference, but no statistic.
        let hysteresis = component("heating_support_hysteresis");
        assert_eq!(hysteresis["unit_of_measurement"], "K");
        assert_eq!(hysteresis["device_class"], "temperature_delta");
        assert_eq!(hysteresis.get("state_class"), None);

        let outside_temp = component("outside_temp");
        assert_eq!(outside_temp["state_class"], "measurement");

        let energy = component("energy_hp_total");
        assert_eq!(energy["device_class"], "energy");
        assert_eq!(energy["state_class"], "total_increasing");

        let mode = component("operating_mode");
        assert!(
            mode["options"]
                .as_array()
                .unwrap()
                .contains(&Json::from("Standby")),
            "{mode}"
        );
    }

    #[tokio::test]
    async fn labels_in_the_configured_language() {
        let running = start(&format!("language = \"en\"\n{PARAMS}")).await;
        let hg1 = running.discovery("thermagate_0180").await;
        let outside_temp = &hg1["components"][&running.key("outside_temp")];
        assert_eq!(
            outside_temp["name"],
            running.param("outside_temp").label.en.as_str()
        );
        assert_ne!(outside_temp["name"], "Außentemperatur");
    }

    #[tokio::test]
    async fn publishes_the_bus_state() {
        let running = start(PARAMS).await;
        running
            .wait_for("thermagate/state/can_bus", Some("false"))
            .await;
        running.bus.send(BusState::Connected).unwrap();
        running
            .wait_for("thermagate/state/can_bus", Some("true"))
            .await;
        running.bus.send(BusState::Disconnected).unwrap();
        running
            .wait_for("thermagate/state/can_bus", Some("false"))
            .await;
    }

    #[tokio::test]
    async fn entity_id_prefix() {
        let running = start(&format!(
            "[home_assistant]\nentity_id_prefix = \"altherma\"\n{PARAMS}"
        ))
        .await;
        let hg1 = running.discovery("thermagate_0180").await;
        let outside_temp = &hg1["components"][&running.key("outside_temp")];
        assert_eq!(
            outside_temp["default_entity_id"],
            "sensor.altherma_hg1_outside_temp"
        );
        assert_eq!(
            outside_temp["state_topic"],
            "thermagate/state/hg1/outside_temp"
        );
    }

    #[tokio::test]
    async fn publishes_and_clears_values() {
        let running = start(PARAMS).await;
        let publish = |device, param: &str, value: Option<Value>| {
            running
                .publisher
                .publish(device, running.param(param), value.as_ref())
        };

        publish(
            Device::HG1,
            "outside_temp",
            Some(Value::Dec(Decimal::new(53, 1))),
        );
        running
            .wait_for("thermagate/state/hg1/outside_temp", Some("5.3"))
            .await;
        publish(Device::HG1, "outside_temp", None);
        running
            .wait_for("thermagate/state/hg1/outside_temp", None)
            .await;

        // Liters per hour as m³/h.
        publish(Device::HG1, "v", Some(Value::I16(1500)));
        running
            .wait_for("thermagate/state/hg1/v", Some("1.5"))
            .await;

        publish(
            Device::HG1,
            "operating_mode",
            Some(Value::Enum8(1, Some(String::from("Standby").into()))),
        );
        running
            .wait_for("thermagate/state/hg1/operating_mode", Some("Standby"))
            .await;
        // An unknown enum value is unknown.
        publish(Device::HG1, "operating_mode", Some(Value::Enum8(99, None)));
        running
            .wait_for("thermagate/state/hg1/operating_mode", None)
            .await;

        publish(
            Device::Outdoor,
            "status_compressor",
            Some(Value::Bool(true)),
        );
        running
            .wait_for("thermagate/state/outdoor/status_compressor", Some("true"))
            .await;

        // Not published: ignored.
        publish(
            Device::HC1,
            "outside_temp",
            Some(Value::Dec(Decimal::new(53, 1))),
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(running.retained("thermagate/state/hc1/outside_temp"), None);
    }
}
