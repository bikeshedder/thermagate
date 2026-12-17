use std::time::Duration;

pub mod bus_scan;
pub mod can;
pub mod catalog;
pub mod commands;
pub mod config;
pub mod history;
pub mod meter;
pub mod model;
pub mod mqtt;
pub mod mqtt_input;
pub mod selection;
pub mod sensor;
pub mod utils;
pub mod web;

pub const RECONNECT_DELAY: Duration = Duration::from_secs(5);
