//! Values worked out from several params, recorded like a measurement.
//!
//! Min, max and average of a difference aren't the difference of the mins,
//! maxes and averages, so these are computed per set of samples as they come
//! in and aggregated on their own.

use std::collections::{HashMap, HashSet};

use crate::{can::device::Device, catalog::Catalog, model::unit::Unit};

/// The device name of the derived series
pub const DEVICE: &str = "derived";

/// A param (device, name) and a test of its value
pub type Condition = (Device, &'static str, Test);

/// A value worked out from params
pub struct Derived {
    pub name: &'static str,
    /// English, German
    pub label: (&'static str, &'static str),
    pub unit: Option<Unit>,
    /// Decimals of the stored integers
    pub scale: u32,
    pub inputs: &'static [(Device, &'static str)],
    /// The value, from the inputs in their order
    pub formula: fn(&[f64]) -> f64,
    /// Recorded only while this param's latest value passes the test
    pub condition: Option<Condition>,
}

/// Water's heat capacity: Wh per litre and kelvin
const WATER_WH_PER_L_K: f64 = 1.163;

/// The `Mode` enum's value while heating
const MODE_HEATING: f64 = 1.0;

fn difference(v: &[f64]) -> f64 {
    v[0] - v[1]
}

/// kW from l/h and the supply and return temperatures
fn heat_power(v: &[f64]) -> f64 {
    heat_kw(v[0], v[1], v[2])
}

/// kW from the flow (l/h) and the feed and return temperatures
pub fn heat_kw(flow: f64, feed: f64, return_: f64) -> f64 {
    flow * (feed - return_) * WATER_WH_PER_L_K / 1000.0
}

fn positive(v: f64) -> bool {
    v > 0.0
}

fn heating(v: f64) -> bool {
    v == MODE_HEATING
}

fn on(v: f64) -> bool {
    v != 0.0
}

pub const DERIVED: &[Derived] = &[
    Derived {
        name: "delta_t",
        label: ("Delta T", "Spreizung"),
        unit: Some(Unit::Kelvin),
        scale: 2,
        inputs: &[
            (Device::HG1, "feed_temperature_current"),
            (Device::HG1, "return_flow_temp"),
        ],
        formula: difference,
        condition: Some((Device::HG1, "volume_flow", positive)),
    },
    Derived {
        name: "heat_power",
        label: ("Heat output", "Heizleistung"),
        unit: Some(Unit::KiloWatt),
        scale: 3,
        inputs: &[
            (Device::HG1, "volume_flow"),
            (Device::HG1, "feed_temperature_current"),
            (Device::HG1, "return_flow_temp"),
        ],
        formula: heat_power,
        condition: None,
    },
    Derived {
        name: "heat_power_phx",
        label: ("Heat output heat pump", "Heizleistung Wärmepumpe"),
        unit: Some(Unit::KiloWatt),
        scale: 3,
        // after the plate heat exchanger, before the backup heater: what
        // the compressor made
        inputs: &[
            (Device::HG1, "volume_flow"),
            (Device::HG1, "feed_temp_phx"),
            (Device::HG1, "return_flow_temp"),
        ],
        formula: heat_power,
        condition: None,
    },
    Derived {
        name: "feed_deviation",
        label: ("Supply deviation", "Abweichung Vorlauf"),
        unit: Some(Unit::Kelvin),
        scale: 2,
        inputs: &[
            (Device::HG1, "feed_temperature_current"),
            (Device::HG1, "feed_temperature_target"),
        ],
        formula: difference,
        condition: Some((Device::HG1, "mode", heating)),
    },
    Derived {
        name: "hc2_feed_deviation",
        label: ("Supply deviation mixer 2", "Abweichung Vorlauf Mischer 2"),
        unit: Some(Unit::Kelvin),
        scale: 2,
        inputs: &[
            (Device::HCM2, "feed_temp_hc_current"),
            (Device::HC2, "feed_temp_hc_target"),
        ],
        formula: difference,
        condition: Some((Device::HCM2, "mixer_pump_status", on)),
    },
];

/// The heat now over the meters' power now (see `meter::LiveCop`): not
/// paired from params
pub static COP: Derived = Derived {
    name: "cop",
    label: ("COP", "COP"),
    unit: None,
    scale: 2,
    inputs: &[],
    formula: |_| f64::NAN,
    condition: None,
};

/// The COP of the compressor's run so far, or of the last one (see
/// `meter::LiveCop`): not paired from params
pub static COP_RUN: Derived = Derived {
    name: "cop_run",
    label: ("COP of the run", "COP des Laufs"),
    unit: None,
    scale: 2,
    inputs: &[],
    formula: |_| f64::NAN,
    condition: None,
};

/// The external pair's feed − return (`[[heat_meter]]`): not paired from params,
/// worked out in the gateway from the sensors
pub static DELTA_T_EXT: Derived = Derived {
    name: "delta_t_ext",
    label: ("Delta T (own sensors)", "Spreizung (eigene Sensoren)"),
    unit: Some(Unit::Kelvin),
    scale: 2,
    inputs: &[],
    formula: |_| f64::NAN,
    condition: None,
};

/// The heat output from the RoCon's volume flow and the external pair
pub static HEAT_POWER_EXT: Derived = Derived {
    name: "heat_power_ext",
    label: (
        "Heat output (own sensors)",
        "Heizleistung (eigene Sensoren)",
    ),
    unit: Some(Unit::KiloWatt),
    scale: 3,
    inputs: &[],
    formula: |_| f64::NAN,
    condition: None,
};

/// The values from the external pair
pub static EXT: [&Derived; 2] = [&DELTA_T_EXT, &HEAT_POWER_EXT];

/// The COP now from the external pair's heat
pub static COP_EXT: Derived = Derived {
    name: "cop_ext",
    label: ("COP (own sensors)", "COP (eigene Sensoren)"),
    unit: None,
    scale: 2,
    inputs: &[],
    formula: |_| f64::NAN,
    condition: None,
};

/// The COP of the run from the external pair's heat
pub static COP_RUN_EXT: Derived = Derived {
    name: "cop_run_ext",
    label: (
        "COP of the run (own sensors)",
        "COP des Laufs (eigene Sensoren)",
    ),
    unit: None,
    scale: 2,
    inputs: &[],
    formula: |_| f64::NAN,
    condition: None,
};

/// The COPs from the meters
pub static COPS: [&Derived; 2] = [&COP, &COP_RUN];

/// The COPs from the meters and the external pair
pub static COPS_EXT: [&Derived; 2] = [&COP_EXT, &COP_RUN_EXT];

/// The derived series called `name`
pub fn by_name(name: &str) -> Option<&'static Derived> {
    DERIVED
        .iter()
        .chain(COPS)
        .chain(EXT)
        .chain(COPS_EXT)
        .find(|d| d.name == name)
}

/// A param of a device: (device, param ID)
type Key = (Device, u16);

/// A test of a param's latest value
type Test = fn(f64) -> bool;

/// A derived series being recorded
struct Active {
    def: &'static Derived,
    inputs: Vec<Key>,
    /// The condition's param and test
    condition: Option<(Key, Test)>,
    /// The latest sample of each input: value, time, not used yet
    slots: Vec<Option<(f64, i64, bool)>>,
}

/// Pairs the samples of the inputs: a derived value comes once every input
/// has a sample not used yet, all within `max_skew` seconds. A sample is
/// used once; a stale one is never paired with a new one.
pub struct Pairer {
    active: Vec<Active>,
    /// The latest value of each condition param
    latest: HashMap<(Device, u16), f64>,
}

impl Pairer {
    /// The pairer of the derived series whose params are all queried; the
    /// others are returned with a param that isn't.
    pub fn new(
        catalog: &Catalog,
        queried: &HashSet<(Device, u16)>,
    ) -> (Self, Vec<(&'static str, String)>) {
        let mut active = Vec::new();
        let mut disabled = Vec::new();
        'defs: for def in DERIVED {
            let condition = def
                .condition
                .map(|(device, name, test)| ((device, name), test));
            let mut ids = Vec::new();
            for (device, name) in def
                .inputs
                .iter()
                .copied()
                .chain(condition.map(|(param, _)| param))
            {
                match catalog.param_by_name(name) {
                    Some(param) if queried.contains(&(device, param.id)) => {
                        ids.push((device, param.id));
                    }
                    _ => {
                        disabled.push((def.name, format!("{device}/{name}")));
                        continue 'defs;
                    }
                }
            }
            let condition = condition.map(|(_, test)| (ids.pop().expect("condition param"), test));
            active.push(Active {
                def,
                slots: vec![None; ids.len()],
                inputs: ids,
                condition,
            });
        }
        (
            Self {
                active,
                latest: HashMap::new(),
            },
            disabled,
        )
    }

    /// A sample came in; returns the derived values it completes, with
    /// their time (the newest input's).
    pub fn sample(
        &mut self,
        device: Device,
        param: u16,
        value: f64,
        t: i64,
        max_skew: i64,
    ) -> Vec<(&'static Derived, i64, f64)> {
        let key = (device, param);
        if self
            .active
            .iter()
            .any(|a| a.condition.is_some_and(|(p, _)| p == key))
        {
            self.latest.insert(key, value);
        }
        let mut derived = Vec::new();
        for active in &mut self.active {
            let Some(index) = active.inputs.iter().position(|input| *input == key) else {
                continue;
            };
            active.slots[index] = Some((value, t, true));
            if !active
                .slots
                .iter()
                .all(|s| s.is_some_and(|(_, _, new)| new))
            {
                continue;
            }
            let times = active.slots.iter().flatten().map(|(_, t, _)| *t);
            let newest = times.clone().max().expect("inputs");
            let oldest = times.min().expect("inputs");
            if newest - oldest > max_skew {
                // too far apart: the old ones wait for a new sample
                for slot in active.slots.iter_mut().flatten() {
                    if slot.1 < newest - max_skew {
                        slot.2 = false;
                    }
                }
                continue;
            }
            let values: Vec<f64> = active.slots.iter().flatten().map(|(v, _, _)| *v).collect();
            for slot in active.slots.iter_mut().flatten() {
                slot.2 = false;
            }
            let passes = match active.condition {
                Some((param, test)) => self.latest.get(&param).is_some_and(|v| test(*v)),
                None => true,
            };
            if passes {
                derived.push((active.def, newest, (active.def.formula)(&values)));
            }
        }
        derived
    }
}

/// The stored integer of a derived value
pub fn raw(def: &Derived, value: f64) -> i64 {
    (value * 10f64.powi(def.scale as i32)).round() as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heat_from_the_external_pair() {
        // 935 l/h over 3.27 K: about 3.56 kW
        let kw = heat_kw(935.0, 34.75, 31.48);
        assert!((kw - 3.556).abs() < 0.01, "{kw}");
        assert_eq!(
            by_name("heat_power_ext").map(|d| d.unit),
            Some(Some(Unit::KiloWatt))
        );
        assert!(by_name("delta_t_ext").is_some());
    }

    struct Ids {
        feed: (Device, u16),
        ret: (Device, u16),
        flow: (Device, u16),
    }

    fn setup(catalog: &Catalog) -> (Pairer, Ids) {
        let id = |name| catalog.param_by_name(name).unwrap().id;
        let ids = Ids {
            feed: (Device::HG1, id("feed_temperature_current")),
            ret: (Device::HG1, id("return_flow_temp")),
            flow: (Device::HG1, id("volume_flow")),
        };
        let queried = [ids.feed, ids.ret, ids.flow].into_iter().collect();
        let (pairer, disabled) = Pairer::new(catalog, &queried);
        let names: Vec<_> = disabled.iter().map(|(n, _)| *n).collect();
        assert_eq!(
            names,
            ["heat_power_phx", "feed_deviation", "hc2_feed_deviation"]
        );
        (pairer, ids)
    }

    fn names(values: &[(&'static Derived, i64, f64)]) -> Vec<(&'static str, f64)> {
        values
            .iter()
            .map(|(d, _, v)| (d.name, (v * 1000.0).round() / 1000.0))
            .collect()
    }

    #[test]
    fn pairs_new_samples() {
        let catalog = Catalog::load().unwrap();
        let (mut p, ids) = setup(&catalog);
        let mut sample = |(device, param): (Device, u16), v, t| p.sample(device, param, v, t, 20);
        assert!(sample(ids.flow, 1000.0, 0).is_empty());
        assert!(sample(ids.feed, 35.0, 2).is_empty());
        assert_eq!(
            names(&sample(ids.ret, 30.0, 4)),
            [("delta_t", 5.0), ("heat_power", 5.815)]
        );
        // each sample is used once: a new return alone completes nothing
        assert!(sample(ids.ret, 29.0, 30).is_empty());
        assert_eq!(names(&sample(ids.feed, 34.0, 31)), [("delta_t", 5.0)]);
    }

    #[test]
    fn skips_stale_and_conditions() {
        let catalog = Catalog::load().unwrap();
        let (mut p, ids) = setup(&catalog);
        let mut sample = |(device, param): (Device, u16), v, t| p.sample(device, param, v, t, 20);
        sample(ids.flow, 0.0, 0);
        sample(ids.feed, 35.0, 0);
        // 60 s later: the feed is too old to pair with
        assert!(sample(ids.ret, 30.0, 60).is_empty());
        assert!(sample(ids.flow, 0.0, 61).is_empty());
        // no flow: no delta T, a heat power of 0
        assert_eq!(names(&sample(ids.feed, 31.0, 62)), [("heat_power", 0.0)]);
    }

    #[test]
    fn stored_integers() {
        let def = by_name("delta_t").unwrap();
        assert_eq!(raw(def, 4.256), 426);
        assert_eq!(raw(def, -0.004), 0);
    }
}
