use std::{
    collections::{HashMap, hash_map::Entry},
    sync::Arc,
    time::Duration,
};

use internment::Intern;
use nrg_hass::{
    config::HomeAssistantConfig,
    discovery::{Discovery, announce},
    state::State,
};
use nrg_mqtt::config::MqttConfig;
use num_traits::ToPrimitive;
use rumqttc::{AsyncClient, ClientError, QoS};
use serde::Serialize;
use serde_json::json;
use tokio::{
    sync::{
        Mutex,
        broadcast::{self, error::RecvError},
    },
    time::sleep,
};
use tracing::{debug, error, info, warn};

use crate::{
    RECONNECT_DELAY,
    can::{
        driver::{CanDriver, GetError, ReceivedMessage},
        message::MessageType,
    },
    catalog::Catalog,
    config::{Config, ConfigError, QueryConfig},
    hass::make_hass_sensor,
    model::{unit::Unit, value::Value},
    web::{ParamUpdate, run_server},
};

#[derive(Debug, Clone, Serialize)]
pub enum Param {
    Loading,
    Value(Option<Value>),
}

type Values = HashMap<String, HashMap<Intern<String>, Param>>;

#[derive(Clone)]
pub struct Params {
    pub values: Arc<Mutex<Values>>,
    pub tx: broadcast::Sender<Arc<ParamUpdate>>,
}

pub async fn cmd(config: Config, catalog: Catalog) -> Result<(), Box<dyn std::error::Error>> {
    let catalog = Arc::new(catalog);
    let can = Arc::new(CanDriver::new(&config.can.interface));
    let (params_tx, _) = broadcast::channel(100); // FIXME size?
    let params: Params = Params {
        values: Arc::new(Mutex::new(HashMap::new())),
        tx: params_tx,
    };
    let (mqtt, mut mqtt_event_loop) = config.mqtt.client();
    tokio::spawn(async move {
        loop {
            match mqtt_event_loop.poll().await {
                Ok(_) => {}
                Err(e) => {
                    warn!("MQTT error: {:?}", e);
                    tokio::time::sleep(RECONNECT_DELAY).await;
                }
            }
        }
    });
    // announce parameters to HA via MQTT
    info!(
        "Announcing {} parameters to HA via MQTT",
        config.query.params.len()
    );
    for param in &config.query.params {
        params
            .values
            .lock()
            .await
            .entry(param.device.to_string())
            .or_default()
            .insert(Intern::from_ref(&param.param), Param::Loading);
        let catalog_param = catalog
            .param_by_name(&param.param)
            .ok_or_else(|| ConfigError::UnsupportedParam(param.param.clone()))?;
        let sensor = make_hass_sensor(
            param.device,
            catalog_param,
            &config.hass.object_id,
            &config.mqtt.topic_prefix,
        );
        loop {
            info!("Announcing {}/{}", param.device.to_string(), param.param);
            match announce(&mqtt, &config.hass, &config.hass.object_id, &sensor).await {
                Ok(_) => break,
                Err(e) => {
                    error!("Failed to announce device to MQTT broker: {:?}", e);
                    sleep(Duration::from_secs(5)).await;
                }
            }
        }
    }
    let recv_task = tokio::spawn(recv_params(
        params.clone(),
        can.rx(),
        mqtt,
        config.hass.clone(),
        config.mqtt.clone(),
        catalog.clone(),
    ));
    tokio::spawn(query_params(
        config.query.clone(),
        catalog.clone(),
        can.clone(),
    ));
    tokio::select! {
        _ = run_server(&config.http, catalog.clone(), params, can) => Ok(()),
        // Without this task no values reach MQTT anymore. Exit instead of
        // running on silently, so that a service manager can restart us.
        result = recv_task => {
            error!("Receiving CAN messages stopped: {:?}", result);
            Err("receiving CAN messages stopped".into())
        }
    }
}

async fn query_params(config: QueryConfig, catalog: Arc<Catalog>, can: Arc<CanDriver>) {
    let params = config
        .params
        .iter()
        .map(|entry| {
            (
                entry.device,
                catalog
                    .param_by_name(&entry.param)
                    // FIXME implement proper error handling/config parsing
                    .expect("Unknown parameter"),
            )
        })
        .collect::<Vec<_>>();
    loop {
        for &(device, param) in params.iter() {
            debug!("Requesting {}/{}", device.name(), param.name);
            match can.get(device, param, config.timeout).await {
                Err(GetError::Shutdown) => return,
                Err(GetError::QueueFull) => {
                    warn!("Send queue is full")
                }
                Err(GetError::Timeout) => {
                    warn!("Timeout while getting parameter {device}.{param}");
                }
                Ok(_) => {}
            }
        }
        // XXX It would be nicer to implement a proper scheduler that doesn't
        // just loop and sleep.
        tokio::time::sleep(config.interval).await;
    }
}

async fn recv_params(
    params: Params,
    mut rx: broadcast::Receiver<ReceivedMessage>,
    mqtt: AsyncClient,
    hass_cfg: HomeAssistantConfig,
    mqtt_cfg: MqttConfig,
    catalog: Arc<Catalog>,
) {
    let mut publisher = StatePublisher::new(mqtt);
    while let Some(message) = recv_skipping_lagged(&mut rx).await {
        let Some((param, value)) = message.decode_param(&catalog) else {
            continue;
        };
        if message.sender.is_other() {
            continue;
        }
        let mqtt_value = if let Some(value) = &value {
            match (&value, param.unit()) {
                (Value::Bool(b), _) => json!(b),
                (Value::I8(v), _) => json!(v),
                (Value::I16(v), _) => json!(v),
                (Value::U16(v), _) => json!(v),
                (Value::Dec(v), Some(Unit::LitersPerHour)) => {
                    // Convert liters per hour to cubic meters per hour
                    json!(v.to_f64().map(|v| v / 1000f64))
                }
                (Value::Dec(v), _) => json!(v.to_f64()),
                (Value::Enum8(_, n), _) => json!(n),
                (Value::Enum16(_, n), _) => json!(n),
                (Value::TimeRange(v), _) => json!(v.to_string()),
                (Value::Time(v), _) => json!(v.to_string()),
            }
        } else {
            json!(null)
        };
        match message.r#type {
            MessageType::Request => {
                if let Entry::Vacant(e) = params
                    .values
                    .lock()
                    .await
                    .entry(message.receiver.to_string())
                    .or_default()
                    .entry(param.name)
                {
                    let sensor = make_hass_sensor(
                        message.receiver,
                        param,
                        &hass_cfg.object_id,
                        &mqtt_cfg.topic_prefix,
                    );
                    // Only remember the parameter once it is announced, so a
                    // failed announcement is retried on the next request.
                    if publisher.try_announce(&hass_cfg, &sensor) {
                        e.insert(Param::Loading);
                    }
                }
            }
            MessageType::Response => {
                params
                    .values
                    .lock()
                    .await
                    .entry(message.sender.to_string())
                    .or_default()
                    .insert(param.name, Param::Value(value.clone()));
                let sensor = make_hass_sensor(
                    message.sender,
                    param,
                    &hass_cfg.object_id,
                    &mqtt_cfg.topic_prefix,
                );
                publisher.try_publish_state(&sensor, mqtt_value);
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

/// Receive the next message, skipping messages that were dropped because this
/// receiver fell behind. Returns `None` once the channel is closed.
async fn recv_skipping_lagged<T: Clone>(rx: &mut broadcast::Receiver<T>) -> Option<T> {
    loop {
        match rx.recv().await {
            Ok(message) => return Some(message),
            Err(RecvError::Lagged(skipped)) => {
                warn!("Receiver fell behind, skipped {skipped} CAN messages");
            }
            Err(RecvError::Closed) => return None,
        }
    }
}

/// Publishes to MQTT without waiting for the MQTT event loop.
///
/// While the broker is unreachable, the request queue of the MQTT client
/// fills up and `AsyncClient::publish` blocks until the connection is back.
/// Blocking here would stall the receive loop and make the CAN receiver lag
/// behind. The values are queried again periodically, so it is safe to drop
/// them while the broker is unreachable.
struct StatePublisher {
    mqtt: AsyncClient,
    dropped: u64,
}

impl StatePublisher {
    fn new(mqtt: AsyncClient) -> Self {
        Self { mqtt, dropped: 0 }
    }

    fn try_publish_state<T: Serialize>(&mut self, entity: &impl State, payload: T) -> bool {
        let json = serde_json::to_string(&payload).unwrap();
        let result = self
            .mqtt
            .try_publish(entity.topic(), QoS::AtLeastOnce, true, json);
        self.track(result)
    }

    fn try_announce(&mut self, cfg: &HomeAssistantConfig, discovery: &impl Discovery) -> bool {
        let topic = discovery.topic(&cfg.discovery_prefix, &cfg.object_id);
        let json = serde_json::to_string(discovery).unwrap();
        let result = self.mqtt.try_publish(topic, QoS::AtLeastOnce, true, json);
        self.track(result)
    }

    /// Log once when messages start being dropped and once when publishing
    /// works again, instead of once per message.
    fn track(&mut self, result: Result<(), ClientError>) -> bool {
        match result {
            Ok(()) => {
                if self.dropped > 0 {
                    info!(
                        "Publishing to MQTT broker resumed, {} messages were dropped",
                        self.dropped
                    );
                    self.dropped = 0;
                }
                true
            }
            Err(e) => {
                if self.dropped == 0 {
                    warn!(
                        "Failed to publish to MQTT broker, dropping messages until it works again: {e:?}"
                    );
                }
                self.dropped += 1;
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn recv_skipping_lagged_continues_after_lag() {
        let (tx, mut rx) = broadcast::channel(2);
        for i in 0..5 {
            tx.send(i).unwrap();
        }
        // The first three messages were dropped, the receiver must go on
        // with the remaining ones instead of giving up.
        assert_eq!(recv_skipping_lagged(&mut rx).await, Some(3));
        assert_eq!(recv_skipping_lagged(&mut rx).await, Some(4));
        drop(tx);
        assert_eq!(recv_skipping_lagged(&mut rx).await, None);
    }

    #[tokio::test]
    async fn publisher_drops_messages_when_queue_is_full() {
        // The event loop is never polled, like while the broker is
        // unreachable, so the request queue fills up.
        let options = rumqttc::MqttOptions::new("test", "localhost", 1883);
        let (mqtt, _event_loop) = AsyncClient::new(options, 2);
        let mut publisher = StatePublisher::new(mqtt);
        let publish = |publisher: &mut StatePublisher| {
            let result = publisher
                .mqtt
                .try_publish("topic", QoS::AtLeastOnce, true, "1");
            publisher.track(result)
        };
        assert!(publish(&mut publisher));
        assert!(publish(&mut publisher));
        assert!(!publish(&mut publisher));
        assert!(!publish(&mut publisher));
        assert_eq!(publisher.dropped, 2);
    }
}
