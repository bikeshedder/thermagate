//! `thermagate migrate-hass`: removes the Home Assistant entities of
//! thermagate 0.2 and their state topics, so `thermagate gateway` can
//! announce the new ones with the same entity IDs. Home Assistant keeps the
//! history of an entity ID, so it continues.

use std::{collections::HashSet, time::Duration};

use clap::Parser;
use heinzel_sdk::mqtt::{Client, Error as MqttError, Options, QoS};
use serde::Deserialize;
use tokio::time::timeout;
use tracing::info;

use crate::{
    catalog::{Catalog, param::ParamType},
    config::Config,
    selection,
};

/// How long to wait for more retained messages after the last one.
const QUIET: Duration = Duration::from_secs(1);
/// How long to wait for the broker.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Parser)]
pub struct Args {
    /// Only print what would be removed.
    #[clap(long)]
    pub dry_run: bool,
}

/// An entity announced by thermagate 0.2.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyEntity {
    /// The retained discovery config, e.g.
    /// `homeassistant/sensor/thermagate/thermagate_hg1_outside_temp/config`.
    pub config_topic: String,
    /// The object ID, so the entity ID is `sensor.<object_id>`.
    pub object_id: String,
    /// The device key, e.g. `hg1`.
    pub device: String,
    /// The param ID.
    pub param: u16,
    /// The retained value, e.g. `thermagate/HG1/outside_temp`.
    pub state_topic: Option<String>,
}

/// The discovery config fields thermagate 0.2 published that matter here.
#[derive(Deserialize)]
struct LegacyConfig {
    unique_id: String,
    object_id: String,
    state_topic: Option<String>,
}

/// The node ID of the old discovery topics and the start of the old unique
/// IDs: what is now the entity ID prefix.
pub fn legacy_node_id(config: &Config) -> String {
    config
        .home_assistant
        .entity_id_prefix
        .as_ref()
        .unwrap_or(&config.device.id)
        .to_string()
}

/// Parses a retained discovery config of thermagate 0.2; `None` if it is
/// something else.
fn parse_legacy(node_id: &str, topic: &str, payload: &[u8]) -> Option<LegacyEntity> {
    let config: LegacyConfig = serde_json::from_slice(payload).ok()?;
    // `<node_id>.<device>.<param ID as 4 hex digits>`
    let mut parts = config.unique_id.split('.');
    let (Some(node), Some(device), Some(param), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return None;
    };
    if node != node_id || param.len() != 4 {
        return None;
    }
    Some(LegacyEntity {
        config_topic: topic.to_owned(),
        object_id: config.object_id,
        device: device.to_owned(),
        param: u16::from_str_radix(param, 16).ok()?,
        state_topic: config.state_topic,
    })
}

/// Collects the retained discovery configs of thermagate 0.2.
pub async fn find_legacy_entities(
    client: &Client,
    discovery_prefix: &str,
    node_id: &str,
) -> Result<Vec<LegacyEntity>, MqttError> {
    let mut subscription = client
        .subscribe(
            format!("{discovery_prefix}/sensor/{node_id}/+/config"),
            QoS::AtLeastOnce,
        )
        .await?;
    let mut found = Vec::new();
    while let Ok(Some(message)) = timeout(QUIET, subscription.recv()).await {
        if let Some(entity) = parse_legacy(node_id, &message.topic, &message.payload) {
            found.push(entity);
        }
    }
    found.sort_by(|a, b| a.config_topic.cmp(&b.config_topic));
    Ok(found)
}

/// Connects a short-lived client next to the gateway's.
pub async fn connect(options: &Options, suffix: &str) -> Result<Client, String> {
    let mut options = options.clone();
    options.client_id = format!("{}_{suffix}", options.client_id);
    let client = Client::connect(&options);
    match timeout(CONNECT_TIMEOUT, client.wait_connected()).await {
        Ok(Ok(())) => Ok(client),
        _ => Err(format!(
            "Cannot connect to the MQTT broker at {}:{}",
            options.host, options.port
        )),
    }
}

/// Whether `topic` is a state topic of thermagate 0.2 below `root`,
/// `<root>/<Device>/<param>`, and none of the current ones.
fn is_legacy_state_topic(root: &str, topic: &str) -> bool {
    let parts: Vec<&str> = topic.split('/').collect();
    matches!(
        parts[..],
        [first, device, param]
            if first == root
                && !["state", "command", "availability"].contains(&device)
                && !device.is_empty()
                && !param.is_empty()
    )
}

/// What the migration does.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Plan {
    /// Topics to clear: discovery configs and state topics.
    pub clear: Vec<String>,
    /// State topics that are left alone because they aren't below the
    /// device ID.
    pub skipped: Vec<String>,
    /// Entity IDs that won't come back, because their param isn't
    /// published.
    pub not_published: Vec<String>,
    /// Entity IDs that come back as `binary_sensor.*`.
    pub binary: Vec<String>,
}

pub fn plan(config: &Config, catalog: &Catalog, entities: &[LegacyEntity]) -> Plan {
    let published: HashSet<(String, u16)> = selection::devices()
        .flat_map(|device| {
            selection::selection(catalog, device)
                .into_iter()
                .filter(|(_, tier)| tier.published())
                .map(move |(param, _)| (device.key(), param.id))
        })
        .collect();
    let root = config.device.id.as_str();
    let mut plan = Plan::default();
    for entity in entities {
        plan.clear.push(entity.config_topic.clone());
        if let Some(topic) = &entity.state_topic {
            if is_legacy_state_topic(root, topic) {
                plan.clear.push(topic.clone());
            } else {
                plan.skipped.push(topic.clone());
            }
        }
        let entity_id = format!("sensor.{}", entity.object_id);
        if !published.contains(&(entity.device.clone(), entity.param)) {
            plan.not_published.push(entity_id);
        } else if catalog
            .param_by_id(entity.param)
            .is_some_and(|param| matches!(param.r#type, ParamType::Bool(_)))
        {
            plan.binary.push(entity_id);
        }
    }
    plan
}

/// Clears `topics` (empty retained payloads).
pub async fn clear(client: &Client, topics: &[String]) -> Result<(), MqttError> {
    for topic in topics {
        client
            .publish(topic.as_str(), Vec::new(), QoS::AtLeastOnce, true)
            .await?;
    }
    Ok(())
}

pub async fn cmd(
    config: Config,
    catalog: Catalog,
    args: Args,
) -> Result<(), Box<dyn std::error::Error>> {
    let client = connect(&config.mqtt, "migrate").await?;
    let node_id = legacy_node_id(&config);
    info!(
        "Looking for Home Assistant entities of thermagate 0.2 on {}/sensor/{node_id}/…",
        config.home_assistant.discovery_prefix
    );
    let entities =
        find_legacy_entities(&client, &config.home_assistant.discovery_prefix, &node_id).await?;
    if entities.is_empty() {
        println!("Nothing to migrate: no Home Assistant entities of thermagate 0.2 found.");
        client.disconnect().await;
        return Ok(());
    }
    let plan = plan(&config, &catalog, &entities);
    let verb = if args.dry_run {
        "Would clear"
    } else {
        "Clearing"
    };
    println!(
        "{verb} {} retained topics of {} entities:",
        plan.clear.len(),
        entities.len()
    );
    for topic in &plan.clear {
        println!("  {topic}");
    }
    if !plan.skipped.is_empty() {
        println!(
            "\nLeft alone, because they aren't below `{}/`:",
            config.device.id
        );
        for topic in &plan.skipped {
            println!("  {topic}");
        }
    }
    if !plan.not_published.is_empty() {
        println!(
            "\nThese entities won't come back: thermagate publishes the values of the Information \
             and statistics menus and a few settings as controls, but not these:"
        );
        for entity_id in &plan.not_published {
            println!("  {entity_id}");
        }
    }
    if !plan.binary.is_empty() {
        println!(
            "\nThese entities come back as `binary_sensor.*`; their history stays with the old \
             entity ID:"
        );
        for entity_id in &plan.binary {
            println!("  {entity_id}");
        }
    }
    if args.dry_run {
        println!("\nDry run: nothing changed.");
    } else {
        clear(&client, &plan.clear).await?;
        println!("\nDone. Start `thermagate gateway` to announce the new entities.");
    }
    client.disconnect().await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use heinzel_sdk::mqtt::MemoryBroker;

    use super::*;

    fn legacy_config(device: &str, param: &str, id: u16) -> (String, String) {
        let object_id = format!("thermagate_{}_{}", device.to_lowercase(), param);
        (
            format!("homeassistant/sensor/thermagate/{object_id}/config"),
            serde_json::json!({
                "unique_id": format!("thermagate.{}.{id:04x}", device.to_lowercase()),
                "object_id": object_id,
                "name": "Thermagate",
                "state_topic": format!("thermagate/{device}/{param}"),
            })
            .to_string(),
        )
    }

    #[test]
    fn parses_legacy_configs() {
        let (topic, payload) = legacy_config("HG1", "outside_temp", 0x0930);
        let entity = parse_legacy("thermagate", &topic, payload.as_bytes()).unwrap();
        assert_eq!(
            entity,
            LegacyEntity {
                config_topic: topic.clone(),
                object_id: "thermagate_hg1_outside_temp".to_owned(),
                device: "hg1".to_owned(),
                param: 0x0930,
                state_topic: Some("thermagate/HG1/outside_temp".to_owned()),
            }
        );
        assert_eq!(parse_legacy("other", &topic, payload.as_bytes()), None);
        assert_eq!(parse_legacy("thermagate", &topic, b""), None);
        let current = r#"{"unique_id":"thermagate_0180_0930","object_id":"x"}"#;
        assert_eq!(parse_legacy("thermagate", &topic, current.as_bytes()), None);
    }

    #[test]
    fn legacy_state_topics() {
        assert!(is_legacy_state_topic(
            "thermagate",
            "thermagate/HG1/outside_temp"
        ));
        assert!(!is_legacy_state_topic("thermagate", "thermagate/state/hg1"));
        assert!(!is_legacy_state_topic(
            "thermagate",
            "thermagate/state/hg1/outside_temp"
        ));
        assert!(!is_legacy_state_topic(
            "thermagate",
            "thermagate/availability"
        ));
        assert!(!is_legacy_state_topic(
            "thermagate",
            "other/HG1/outside_temp"
        ));
        assert!(!is_legacy_state_topic("thermagate", "thermagate/HG1/a/b"));
    }

    #[tokio::test]
    async fn finds_and_clears_legacy_entities() {
        let config = Config::from_toml("").unwrap();
        let catalog = Catalog::load().unwrap();
        let broker = MemoryBroker::new();
        let client = broker.connect(&Options::new("test", "memory"));
        let seeded = [
            ("HG1", "outside_temp"),
            // Bool, published by default.
            ("Outdoor", "status_compressor"),
            // Not published by default.
            ("HG1", "party"),
        ];
        let mut retained = Vec::new();
        for (device, name) in seeded {
            let param = catalog.param_by_name(name).unwrap();
            let (topic, payload) = legacy_config(device, name, param.id);
            client
                .publish(topic.as_str(), payload, QoS::AtLeastOnce, true)
                .await
                .unwrap();
            let state = format!("thermagate/{device}/{name}");
            client
                .publish(state.as_str(), "1", QoS::AtLeastOnce, true)
                .await
                .unwrap();
            retained.push(topic);
            retained.push(state);
        }
        client
            .publish(
                "thermagate/state/hg1/outside_temp",
                "5.3",
                QoS::AtLeastOnce,
                true,
            )
            .await
            .unwrap();

        let entities = find_legacy_entities(&client, "homeassistant", "thermagate")
            .await
            .unwrap();
        assert_eq!(entities.len(), 3);
        let plan = plan(&config, &catalog, &entities);
        let mut cleared = plan.clear.clone();
        cleared.sort();
        retained.sort();
        assert_eq!(cleared, retained);
        assert_eq!(plan.not_published, ["sensor.thermagate_hg1_party"]);
        assert_eq!(plan.binary, ["sensor.thermagate_outdoor_status_compressor"]);

        clear(&client, &plan.clear).await.unwrap();
        for topic in &retained {
            assert_eq!(broker.retained(topic), None, "{topic}");
        }
        assert!(
            broker
                .retained("thermagate/state/hg1/outside_temp")
                .is_some()
        );
        let entities = find_legacy_entities(&client, "homeassistant", "thermagate")
            .await
            .unwrap();
        assert_eq!(entities, []);
    }
}
