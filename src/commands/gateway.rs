use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashMap, hash_map::Entry},
    sync::Arc,
    time::Duration,
};

use internment::Intern;
use serde::Serialize;
use tokio::{
    sync::{Mutex, broadcast},
    time::{Instant, sleep_until},
};
use tracing::{debug, info, warn};

use crate::{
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
    if config.home_assistant.enabled {
        check_no_legacy_entities(&config).await?;
    }
    let catalog = Arc::new(catalog);
    let can = Arc::new(CanDriver::new(&config.can.interface));
    let (params_tx, _) = broadcast::channel(100); // FIXME size?
    let params: Params = Params {
        values: Arc::new(Mutex::new(HashMap::new())),
        tx: params_tx,
    };
    {
        let mut values = params.values.lock().await;
        for param in &config.params {
            values
                .entry(param.device.key())
                .or_default()
                .insert(Intern::from_ref(&param.param), Param::Loading);
        }
    }
    info!(
        "Publishing {} params to the MQTT broker at {}:{}",
        config.params.iter().filter(|param| param.publish).count(),
        config.mqtt.host,
        config.mqtt.port
    );
    let publisher = Publisher::start(&config, &catalog, can.watch_state()).await?;
    let queries = config
        .params
        .iter()
        .filter_map(|param| {
            let interval = param.query_interval(&config.query)?;
            let catalog_param = catalog.param_by_name(&param.param)?;
            Some(Query {
                device: param.device,
                param: catalog_param.id,
                interval,
            })
        })
        .collect();
    tokio::spawn(recv_params(
        params.clone(),
        can.rx(),
        publisher,
        catalog.clone(),
    ));
    tokio::spawn(query_params(
        queries,
        config.query.timeout,
        catalog.clone(),
        can.clone(),
    ));
    run_server(&config.http, catalog.clone(), params, can).await;
    Ok(())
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
struct Query {
    device: Device,
    param: u16,
    interval: Duration,
}

/// Queries every param at its interval. Requests are sent one at a time; a
/// slow bus delays the next ones instead of sending them in bursts.
async fn query_params(
    queries: Vec<Query>,
    timeout: Duration,
    catalog: Arc<Catalog>,
    can: Arc<CanDriver>,
) {
    let start = Instant::now();
    let mut due: BinaryHeap<Reverse<(Instant, usize)>> = (0..queries.len())
        .map(|index| Reverse((start, index)))
        .collect();
    while let Some(Reverse((at, index))) = due.pop() {
        sleep_until(at).await;
        let query = &queries[index];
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
            }
            Ok(_) => {}
        }
        let next = at.max(Instant::now()) + query.interval;
        due.push(Reverse((next, index)));
    }
}

async fn recv_params(
    params: Params,
    mut rx: broadcast::Receiver<ReceivedMessage>,
    publisher: Publisher,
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
                if let Entry::Vacant(e) = params
                    .values
                    .lock()
                    .await
                    .entry(message.receiver.key())
                    .or_default()
                    .entry(param.name)
                {
                    e.insert(Param::Loading);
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
