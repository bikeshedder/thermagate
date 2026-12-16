//! Which params thermagate queries, records and publishes. Nothing to
//! configure: the values of the Information and statistics menus are read
//! regularly and recorded; the settings are read now and then, to see
//! changes made while thermagate wasn't running (changes made on the bus
//! are seen right away).

use std::time::Duration;

use crate::{
    can::device::Device,
    catalog::{Catalog, param::Param},
    config::QueryConfig,
    history,
};

/// How a param is read
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tier {
    /// A value whose changes are counted (compressor starts, defrosts):
    /// read every `FAST_INTERVAL`
    Fast,
    /// A value of the Information or statistics menus: read every
    /// `[query] interval`
    Value,
    /// A setting that Home Assistant gets as a control: read like a value
    Control,
    /// Any other setting: read every `[query] settings_interval`
    Setting,
}

impl Tier {
    /// Whether the history keeps statistics of it (settings: their changes)
    pub fn recorded(self) -> bool {
        matches!(self, Self::Fast | Self::Value)
    }

    /// Whether it is published to MQTT and Home Assistant
    pub fn published(self) -> bool {
        self != Self::Setting
    }

    pub fn interval(self, query: &QueryConfig) -> Duration {
        match self {
            Self::Fast => FAST_INTERVAL,
            Self::Value | Self::Control => query.interval,
            Self::Setting => query.settings_interval,
        }
    }
}

pub const FAST_INTERVAL: Duration = Duration::from_secs(10);

const FAST: &[&str] = &["status_compressor", "mode"];

/// The menus whose params are values
const VALUE_MENUS: &[&str] = &[
    "Start screen",
    "Information ::",
    "Mixer module :: Information ::",
    "Statistics :: Total",
];

/// Values in no menu
const EXTRA_VALUES: &[&str] = &["hot_water_active", "current_error", "room_temp"];

/// The same value as another param under another ID
const MIRRORS: &[&str] = &["v", "t_r", "t_dhw"];

/// The settings Home Assistant gets as controls
const CONTROLS: &[&str] = &[
    "operating_mode",
    "room_temp_target_1",
    "room_temp_target_2",
    "room_temp_target_3",
    "reduce_room_temp",
    "room_temp_absent",
    "hot_water_temp_target_1",
    "hot_water_temp_target_2",
    "hot_water_temp_target_3",
    "load_hot_water",
    "party",
    "absent",
];

/// The devices that have params of their own besides the external mixers
pub const BUILT_IN: [Device; 3] = [Device::HG1, Device::HC1, Device::Outdoor];

/// The device whose params `device` has, if it is an external mixer: HC2
/// for HC2–HC16, HCM2 for HCM2–HCM16. HC1/HCM1 are part of the heat pump.
fn mixer_template(device: Device) -> Option<Device> {
    match device.id() {
        0x301..=0x30f => Some(Device::HC2),
        0x601..=0x60f => Some(Device::HCM2),
        _ => None,
    }
}

/// Every device that may have params: the built-in ones and the external
/// mixers
pub fn devices() -> impl Iterator<Item = Device> {
    BUILT_IN
        .into_iter()
        .chain((0x301..=0x30f).chain(0x601..=0x60f).map(Device::from))
}

/// Whether `device` has `param`
pub fn belongs_to(param: &Param, device: Device) -> bool {
    param.device == Some(device)
        || (param.mixer_device.is_some() && param.mixer_device == mixer_template(device))
}

/// How `param` is read by any device that has it, if at all
fn tier(param: &Param) -> Option<Tier> {
    let name = param.name.as_str();
    if !param.read
        || MIRRORS.contains(&name)
        || history::CLOCK.contains(&name)
        || history::months::parse(name).is_some()
    {
        None
    } else if FAST.contains(&name) {
        Some(Tier::Fast)
    } else if param.write {
        Some(if CONTROLS.contains(&name) {
            Tier::Control
        } else {
            Tier::Setting
        })
    } else if EXTRA_VALUES.contains(&name)
        || VALUE_MENUS.iter().any(|m| param.menu_title.starts_with(m))
    {
        Some(Tier::Value)
    } else {
        None
    }
}

/// How `device` reads `param`, if at all
pub fn tier_of(param: &Param, device: Device) -> Option<Tier> {
    belongs_to(param, device).then(|| tier(param)).flatten()
}

/// The params `device` reads, in catalog order
pub fn selection(catalog: &Catalog, device: Device) -> Vec<(&Param, Tier)> {
    catalog
        .params
        .iter()
        .filter_map(|param| Some((param, tier_of(param, device)?)))
        .collect()
}

/// The params every device that may have params reads
pub fn all(catalog: &Catalog) -> impl Iterator<Item = (Device, &Param, Tier)> {
    devices().flat_map(move |device| {
        selection(catalog, device)
            .into_iter()
            .map(move |(param, tier)| (device, param, tier))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tiers(device: Device) -> Vec<(String, Tier)> {
        let catalog = Catalog::load().unwrap();
        selection(&catalog, device)
            .into_iter()
            .map(|(p, t)| (p.name.to_string(), t))
            .collect()
    }

    fn get(tiers: &[(String, Tier)], name: &str) -> Option<Tier> {
        tiers.iter().find(|(n, _)| n == name).map(|(_, t)| *t)
    }

    #[test]
    fn heat_generator() {
        let hg1 = tiers(Device::HG1);
        for name in [
            "volume_flow",
            "runtime_pump",
            "current_error",
            "outside_temp",
        ] {
            assert_eq!(get(&hg1, name), Some(Tier::Value), "{name}");
        }
        assert_eq!(get(&hg1, "mode"), Some(Tier::Fast));
        assert_eq!(get(&hg1, "operating_mode"), Some(Tier::Control));
        assert_eq!(get(&hg1, "hot_water_hysteresis"), Some(Tier::Setting));
        for name in [
            "v",
            "t_dhw",
            "energy_electrical_01_low",
            "time_minute",
            "module_id",
        ] {
            assert_eq!(get(&hg1, name), None, "{name}");
        }
        // HC1's
        assert_eq!(get(&hg1, "heating_curve"), None);
    }

    #[test]
    fn devices() {
        assert_eq!(
            get(&tiers(Device::Outdoor), "status_compressor"),
            Some(Tier::Fast)
        );
        let hc1 = tiers(Device::HC1);
        assert_eq!(get(&hc1, "heating_curve"), Some(Tier::Setting));
        assert_eq!(get(&hc1, "room_temp"), Some(Tier::Value));
        // an external mixer at address 3
        let hc3 = tiers(Device::HC3);
        assert_eq!(get(&hc3, "heating_curve"), Some(Tier::Setting));
        assert_eq!(get(&hc3, "operating_mode"), Some(Tier::Control));
        assert_eq!(
            get(&tiers(Device::HCM3), "feed_temp_hc_current"),
            Some(Tier::Value)
        );
        // part of the heat pump: nothing of its own
        assert!(tiers(Device::HCM1).is_empty());
        assert!(tiers(Device::HG2).is_empty());
    }

    #[test]
    fn published_and_recorded() {
        for (name, tier) in tiers(Device::HG1) {
            assert_eq!(tier.published(), tier != Tier::Setting, "{name}");
            assert_eq!(
                tier.recorded(),
                matches!(tier, Tier::Fast | Tier::Value),
                "{name}"
            );
        }
    }
}
