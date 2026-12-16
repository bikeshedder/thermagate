use std::{
    collections::HashSet,
    net::SocketAddr,
    path::{Path, PathBuf},
    time::Duration,
};

use figment::{
    Figment,
    providers::{Format, Toml},
};
use heinzel_sdk::{DeviceConfig, HomeAssistantConfig, mqtt::Options};
use serde::{Deserialize, Serialize};
use serde_with::{DurationSecondsWithFrac, serde_as};
use thiserror::Error;

use crate::{can::device::Device, catalog::Catalog};

pub const DEFAULT_CONFIG: &str = include_str!("default.toml");

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub log: LogConfig,
    pub language: Language,
    pub http: HttpConfig,
    pub can: CanConfig,
    pub device: DeviceConfig,
    pub mqtt: Options,
    #[serde(default)]
    pub home_assistant: HomeAssistantConfig,
    pub query: QueryConfig,
    pub history: HistoryConfig,
    #[serde(default)]
    pub params: Vec<ParamConfig>,
}

impl Config {
    /// Loads the default configuration, overridden by `config_file` if it
    /// exists. Fails with upgrade instructions if `config_file` has keys of
    /// thermagate 0.2.
    pub fn load(config_file: &str) -> Result<Self, ConfigError> {
        let toml = if Path::new(config_file).exists() {
            std::fs::read_to_string(config_file)
                .map_err(|e| ConfigError::Read(config_file.to_owned(), e))?
        } else {
            String::new()
        };
        Self::from_toml(&toml)
    }

    /// The default configuration, overridden by `toml`.
    pub fn from_toml(toml: &str) -> Result<Self, ConfigError> {
        let outdated = outdated_keys(toml);
        if !outdated.is_empty() {
            return Err(ConfigError::Outdated(outdated));
        }
        Figment::new()
            .merge(Toml::string(DEFAULT_CONFIG))
            .merge(Toml::string(toml))
            .extract()
            .map_err(|e| ConfigError::Invalid(Box::new(e)))
    }

    /// Checks the config against the catalog and the system: see
    /// `check_params`; the history's time zone must exist.
    pub fn check(&self, catalog: &Catalog) -> Result<(), ConfigError> {
        self.check_params(catalog)?;
        self.history
            .time_zone()
            .map_err(|e| ConfigError::TimeZone(Box::new(e)))?;
        Ok(())
    }

    /// Checks the params against the catalog: they must exist and be
    /// configured only once per device.
    pub fn check_params(&self, catalog: &Catalog) -> Result<(), ConfigError> {
        let mut seen = HashSet::new();
        for param in &self.params {
            if catalog.param_by_name(&param.param).is_none() {
                return Err(ConfigError::UnknownParam(param.param.clone()));
            }
            if !seen.insert((param.device, param.param.as_str())) {
                return Err(ConfigError::DuplicateParam(
                    param.device.to_string(),
                    param.param.clone(),
                ));
            }
        }
        Ok(())
    }
}

/// The keys of thermagate 0.2 config files that moved, with where to.
const MOVED_KEYS: &[(&[&str], &str)] = &[
    (
        &["mqtt", "topic_prefix"],
        "`[mqtt] topic_prefix` is now `[device] id`",
    ),
    (
        &["mqtt", "keepalive"],
        "`[mqtt] keepalive` is now `[mqtt] keep_alive`, in seconds (`keep_alive = 5`)",
    ),
    (
        &["mqtt", "capacity"],
        "`[mqtt] capacity` is gone; `[mqtt] request_capacity` replaces it (default: 256)",
    ),
    (
        &["http", "allow_origin"],
        "`[http] allow_origin` was never used: remove it",
    ),
    (
        &["hass"],
        "`[hass]` is now `[home_assistant]`: `discovery_prefix` stays, `name` moved to `[device] name`, `object_id` is now `entity_id_prefix`",
    ),
    (
        &["features"],
        "`[features] hass` is now `[home_assistant] enabled`",
    ),
    (
        &["query", "params"],
        "`[query] params` is now a list of `[[params]]` tables with `device` and `param` (see `thermagate default-config`)",
    ),
];

/// Describes the keys of `toml` that thermagate 0.2 used and that moved
/// since. An empty string in `username` or `password` meant "no login" and
/// must be removed now, so those count, too.
fn outdated_keys(toml: &str) -> Vec<String> {
    let Ok(table) = toml.parse::<toml::Table>() else {
        // Reported by figment with a better message.
        return Vec::new();
    };
    let get = |path: &[&str]| {
        let (first, rest) = path.split_first()?;
        rest.iter()
            .try_fold(table.get(*first)?, |value, key| value.get(key))
    };
    let mut outdated: Vec<String> = MOVED_KEYS
        .iter()
        .filter(|(path, _)| get(path).is_some())
        .map(|(_, hint)| (*hint).to_owned())
        .collect();
    for key in ["username", "password"] {
        if get(&["mqtt", key]).and_then(|v| v.as_str()) == Some("") {
            outdated.push(format!(
                "`[mqtt] {key} = \"\"` is no longer \"no login\": remove the key"
            ));
        }
    }
    outdated
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LogConfig {
    pub level: LogLevel,
}

#[derive(Debug, Copy, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Trace,
    Debug,
    #[default]
    Info,
    Warn,
    Error,
}

impl From<LogLevel> for tracing::Level {
    fn from(value: LogLevel) -> Self {
        match value {
            LogLevel::Trace => tracing::Level::TRACE,
            LogLevel::Debug => tracing::Level::DEBUG,
            LogLevel::Info => tracing::Level::INFO,
            LogLevel::Warn => tracing::Level::WARN,
            LogLevel::Error => tracing::Level::ERROR,
        }
    }
}

impl From<LogLevel> for tracing::level_filters::LevelFilter {
    fn from(value: LogLevel) -> Self {
        tracing::Level::from(value).into()
    }
}

#[derive(Debug, Copy, Clone, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    DE,
    EN,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HttpConfig {
    pub listen: SocketAddr,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CanConfig {
    pub interface: String,
}

#[serde_as]
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QueryConfig {
    /// Default query interval of the params.
    #[serde_as(as = "DurationSecondsWithFrac")]
    pub interval: Duration,
    #[serde(default = "default_timeout")]
    #[serde_as(as = "DurationSecondsWithFrac")]
    pub timeout: Duration,
    /// A page of the web UI reads its params again when their value is older.
    #[serde(default = "default_max_age")]
    #[serde_as(as = "DurationSecondsWithFrac")]
    pub max_age: Duration,
    /// How long a device gets to take a written value before it is read back.
    #[serde(default = "default_write_settle")]
    #[serde_as(as = "DurationSecondsWithFrac")]
    pub write_settle: Duration,
}

fn default_timeout() -> Duration {
    Duration::from_millis(100)
}

fn default_max_age() -> Duration {
    Duration::from_secs(60)
}

fn default_write_settle() -> Duration {
    Duration::from_millis(500)
}

/// The built-in history: settings changes and statistics, in SQLite.
#[serde_as]
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HistoryConfig {
    pub enabled: bool,
    /// The database file
    pub path: PathBuf,
    /// How often what is collected in RAM is written. A power cut loses at
    /// most this much; longer intervals spare the SD card.
    #[serde_as(as = "DurationSecondsWithFrac")]
    pub flush_interval: Duration,
    /// How far apart the samples of a derived value (delta T) may be.
    #[serde_as(as = "DurationSecondsWithFrac")]
    pub max_skew: Duration,
    /// The time zone of days and months (`Europe/Berlin`); default: the
    /// system's.
    #[serde(default)]
    pub timezone: Option<String>,
    /// Days to keep the 1-minute statistics
    pub retention_1m: u32,
    /// Days to keep the 5-minute statistics (hourly ones are kept forever)
    pub retention_5m: u32,
}

impl HistoryConfig {
    pub fn time_zone(&self) -> Result<jiff::tz::TimeZone, jiff::Error> {
        match &self.timezone {
            Some(name) => jiff::tz::TimeZone::get(name),
            None => Ok(jiff::tz::TimeZone::system()),
        }
    }
}

/// A param to publish and query.
#[serde_as]
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParamConfig {
    pub device: Device,
    pub param: String,
    /// Query interval; the default interval if unset; zero: never query.
    #[serde(default)]
    #[serde_as(as = "Option<DurationSecondsWithFrac>")]
    pub interval: Option<Duration>,
    /// Publish to MQTT and Home Assistant. Default: `true`.
    #[serde(default = "yes")]
    pub publish: bool,
    /// Keep its statistics in the history. Default: `true`.
    #[serde(default = "yes")]
    pub record: bool,
}

impl ParamConfig {
    /// The query interval, `None` if the param isn't queried.
    pub fn query_interval(&self, query: &QueryConfig) -> Option<Duration> {
        Some(self.interval.unwrap_or(query.interval)).filter(|interval| !interval.is_zero())
    }
}

fn yes() -> bool {
    true
}

#[derive(Error, Debug)]
pub enum ConfigError {
    #[error("Cannot read {0}: {1}")]
    Read(String, #[source] std::io::Error),
    #[error(
        "The config file is from an older thermagate. Please update it:\n{}",
        .0.iter().map(|hint| format!("  - {hint}")).collect::<Vec<_>>().join("\n")
    )]
    Outdated(Vec<String>),
    #[error("Invalid config: {0}")]
    Invalid(#[source] Box<figment::Error>),
    #[error("Unknown param in config: {0}")]
    UnknownParam(String),
    #[error("Param {1} of device {0} is configured twice")]
    DuplicateParam(String, String),
    #[error("Unknown time zone in [history] timezone: {0}")]
    TimeZone(#[source] Box<jiff::Error>),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(toml: &str) -> Result<Config, ConfigError> {
        Config::from_toml(toml)
    }

    #[test]
    fn default_config() {
        let config = load("").unwrap();
        assert_eq!(config.device.id.as_str(), "thermagate");
        assert!(config.home_assistant.enabled);
        assert_eq!(config.params.len(), 49);
        assert!(config.params.iter().all(|p| p.publish));
        config.check(&Catalog::load().unwrap()).unwrap();
        assert!(config.history.enabled);
        assert_eq!(config.history.flush_interval, Duration::from_secs(900));
        assert_eq!(config.history.retention_1m, 14);
        assert_eq!(config.history.retention_5m, 365);
        let unrecorded: Vec<&str> = config
            .params
            .iter()
            .filter(|p| !p.record)
            .map(|p| p.param.as_str())
            .collect();
        assert_eq!(
            unrecorded,
            [
                "v",
                "t_r",
                "t_dhw",
                "mixer_info_1",
                "mixer_info_2",
                "mixer_info_3",
                "mixer_info_4"
            ]
        );
    }

    #[test]
    fn params_with_interval_and_publish() {
        let config = load(
            "[[params]]\ndevice = \"HG1\"\nparam = \"outside_temp\"\ninterval = 60\n\
             [[params]]\ndevice = \"HC1\"\nparam = \"outside_temp\"\ninterval = 0\npublish = false\n",
        )
        .unwrap();
        assert_eq!(config.params.len(), 2, "replaces the default params");
        let [hg1, hc1] = &config.params[..] else {
            unreachable!()
        };
        assert_eq!(
            hg1.query_interval(&config.query),
            Some(Duration::from_secs(60))
        );
        assert!(hg1.publish);
        assert_eq!(hc1.query_interval(&config.query), None);
        assert!(!hc1.publish);
    }

    #[test]
    fn default_interval() {
        let config = load("[[params]]\ndevice = \"HG1\"\nparam = \"outside_temp\"\n").unwrap();
        assert_eq!(
            config.params[0].query_interval(&config.query),
            Some(Duration::from_secs(30))
        );
    }

    #[test]
    fn unknown_and_duplicate_params() {
        let catalog = Catalog::load().unwrap();
        let config = load("[[params]]\ndevice = \"HG1\"\nparam = \"nope\"\n").unwrap();
        assert!(matches!(
            config.check_params(&catalog),
            Err(ConfigError::UnknownParam(_))
        ));
        let config = load(
            "[[params]]\ndevice = \"HG1\"\nparam = \"outside_temp\"\n\
             [[params]]\ndevice = \"HG1\"\nparam = \"outside_temp\"\n",
        )
        .unwrap();
        assert!(matches!(
            config.check_params(&catalog),
            Err(ConfigError::DuplicateParam(..))
        ));
    }

    #[test]
    fn history_time_zone() {
        let catalog = Catalog::load().unwrap();
        let config = load("[history]\ntimezone = \"Europe/Berlin\"\n").unwrap();
        config.check(&catalog).unwrap();
        let config = load("[history]\ntimezone = \"Mars/Olympus\"\n").unwrap();
        assert!(matches!(
            config.check(&catalog),
            Err(ConfigError::TimeZone(_))
        ));
    }

    #[test]
    fn invalid_device_id() {
        let err = load("[device]\nid = \"Thermagate\"\n").unwrap_err();
        assert!(err.to_string().contains("Invalid config"), "{err}");
    }

    #[test]
    fn unknown_keys() {
        let err = load("[mqtt]\ncolor = \"red\"\n").unwrap_err();
        assert!(matches!(err, ConfigError::Invalid(_)), "{err}");
    }

    #[test]
    fn outdated_config() {
        let err = load(
            "[features]\nhass = true\n\
             [http]\nallow_origin = [\"*\"]\n\
             [mqtt]\nhost = \"broker\"\nusername = \"\"\npassword = \"\"\ntopic_prefix = \"thermagate\"\n\
             [hass]\ndiscovery_prefix = \"homeassistant\"\nobject_id = \"thermagate\"\nname = \"thermagate\"\n\
             [query]\ninterval = 30\nparams = [{ device = \"HG1\", param = \"outside_temp\" }]\n",
        )
        .unwrap_err();
        let ConfigError::Outdated(hints) = &err else {
            panic!("{err}");
        };
        let text = err.to_string();
        for key in [
            "topic_prefix",
            "[hass]",
            "[features]",
            "[query] params",
            "allow_origin",
            "username",
            "password",
        ] {
            assert!(text.contains(key), "{key} missing in {text}");
        }
        assert_eq!(hints.len(), 7);
    }
}
