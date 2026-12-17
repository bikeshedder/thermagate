//! Values read from MQTT topics that other programs publish: the
//! electricity meters and the external sensors. A payload is a plain
//! number, or a JSON document with the number at a pointer.

use heinzel_sdk::mqtt::{Client, QoS};
use serde_json::Value as Json;
use tokio::sync::mpsc;
use tracing::warn;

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

/// A topic to subscribe to: one topic, no wildcards
pub fn valid_topic(topic: &str) -> bool {
    !topic.is_empty() && !topic.contains(['+', '#'])
}

/// A JSON pointer (RFC 6901)
pub fn valid_pointer(pointer: &str) -> bool {
    pointer.starts_with('/')
}

/// A message of one of the sources
#[derive(Debug)]
pub struct Received<K> {
    /// What the source is to the caller
    pub key: K,
    /// The number in it; `None` if there wasn't one
    pub value: Option<f64>,
    /// The broker kept it from before
    pub retained: bool,
    pub topic: String,
}

/// Subscribes to each source – (key, topic, JSON pointer) – and hands
/// their messages over, parsed, until the client closes
pub async fn subscribe<K: Clone + Send + 'static>(
    client: &Client,
    sources: Vec<(K, String, Option<String>)>,
) -> mpsc::Receiver<Received<K>> {
    let (tx, rx) = mpsc::channel(64);
    for (key, topic, json) in sources {
        let mut subscription = match client.subscribe(topic.clone(), QoS::AtLeastOnce).await {
            Ok(subscription) => subscription,
            Err(e) => {
                warn!("Can't subscribe to {topic}: {e}");
                continue;
            }
        };
        let tx = tx.clone();
        tokio::spawn(async move {
            while let Some(message) = subscription.recv().await {
                let received = Received {
                    key: key.clone(),
                    value: parse(&message.payload, json.as_deref()),
                    retained: message.retain,
                    topic: message.topic,
                };
                if tx.send(received).await.is_err() {
                    break;
                }
            }
        });
    }
    rx
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
