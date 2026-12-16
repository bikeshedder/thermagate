//! The heat pump's own monthly statistics: per family (e.g. `energy_electrical`)
//! the kWh of each calendar month of the last 12, as a low and a high word
//! (`energy_electrical_03_low`, `energy_electrical_03_high`).

use std::collections::HashMap;

use crate::can::device::Device;

/// The device that keeps the statistics
pub const DEVICE: Device = Device::HG1;

/// The words of one month must come within this many seconds
const MAX_SKEW: i64 = 600;

/// One word of a month: the family, the month (1–12) and whether it is the
/// high word
pub fn parse(name: &str) -> Option<(&str, u8, bool)> {
    let (rest, high) = if let Some(rest) = name.strip_suffix("_high") {
        (rest, true)
    } else {
        (name.strip_suffix("_low")?, false)
    };
    let (family, month) = rest.rsplit_once('_')?;
    if !family.starts_with("energy_") || month.len() != 2 {
        return None;
    }
    let month: u8 = month.parse().ok()?;
    (1..=12).contains(&month).then_some((family, month, high))
}

/// The year of the device's month `month` at a date in `year`/`current`: the
/// months up to the current one are this year's, the others last year's.
pub fn year_of(month: u8, year: i16, current: u8) -> i16 {
    if month <= current { year } else { year - 1 }
}

/// Collects the two words of each month
#[derive(Default)]
pub struct Months {
    /// (family, month, high) → word and when it came
    words: HashMap<(String, u8, bool), (u16, i64)>,
}

impl Months {
    /// A word came in; returns the family, the month and its kWh once both
    /// words are there.
    pub fn word(&mut self, name: &str, data: [u8; 2], t: i64) -> Option<(String, u8, i64)> {
        let (family, month, high) = parse(name)?;
        let word = u16::from_be_bytes(data);
        self.words
            .insert((family.to_owned(), month, high), (word, t));
        let other = (family.to_owned(), month, !high);
        let (other_word, other_t) = *self.words.get(&other)?;
        if (t - other_t).abs() > MAX_SKEW {
            return None;
        }
        self.words.remove(&other);
        self.words.remove(&(family.to_owned(), month, high));
        let (low, high) = if high {
            (other_word, word)
        } else {
            (word, other_word)
        };
        Some((
            family.to_owned(),
            month,
            i64::from(high) * 65536 + i64::from(low),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(
            parse("energy_electrical_03_low"),
            Some(("energy_electrical", 3, false))
        );
        assert_eq!(
            parse("energy_hp_total_12_high"),
            Some(("energy_hp_total", 12, true))
        );
        assert_eq!(parse("energy_electrical"), None);
        assert_eq!(parse("energy_electrical_13_low"), None);
        assert_eq!(parse("water_pressure_low"), None);
    }

    #[test]
    fn words() {
        let mut months = Months::default();
        assert_eq!(months.word("energy_hp_total_02_high", [0, 1], 0), None);
        // the low word arrives as a signed I16: its bits count
        assert_eq!(
            months.word("energy_hp_total_02_low", [0x80, 0x01], 5),
            Some(("energy_hp_total".into(), 2, 65536 + 32769))
        );
        // too far apart
        assert_eq!(months.word("energy_hp_total_03_low", [0, 1], 0), None);
        assert_eq!(months.word("energy_hp_total_03_high", [0, 0], 1000), None);
    }

    #[test]
    fn years() {
        assert_eq!(year_of(3, 2026, 12), 2026);
        assert_eq!(year_of(12, 2026, 12), 2026);
        assert_eq!(year_of(12, 2026, 1), 2025);
    }
}
