//! Statistics worked out from what the history holds: run times and starts
//! from transitions, energy from counters and from power buckets.

use serde::Serialize;

use super::buffer::{Acc, Bucket, State};

/// The states of a series in a range: the one it started with, then each
/// change, sorted by time
#[derive(Debug, Clone, Default)]
pub struct Timeline {
    pub from: i64,
    pub to: i64,
    /// The state at `from` (`None`: unknown)
    pub initial: State,
    /// (t, state) with `from < t <= to`
    pub changes: Vec<(i64, State)>,
}

/// How long a state held and how often it began
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OnStats {
    /// Seconds in the state
    pub seconds: i64,
    /// Changes into the state from a known other one
    pub starts: u32,
    /// Since when the state holds, if it holds at the end
    pub since: Option<i64>,
}

impl Timeline {
    /// The time spent in the states `is_on` accepts and how often they
    /// began. A change from unknown doesn't count as a start (the gateway
    /// started then, not the compressor).
    pub fn on(&self, is_on: impl Fn(i64) -> bool) -> OnStats {
        let on = |state: State| state.is_some_and(&is_on);
        let mut stats = OnStats::default();
        let (mut state, mut since) = (self.initial, self.from);
        if on(state) {
            stats.since = Some(self.from);
        }
        for (t, next) in &self.changes {
            if on(state) {
                stats.seconds += t - since;
            }
            if !on(state) && on(*next) {
                if state.is_some() {
                    stats.starts += 1;
                }
                stats.since = Some(*t);
            } else if !on(*next) {
                stats.since = None;
            }
            (state, since) = (*next, *t);
        }
        if on(state) {
            stats.seconds += self.to - since;
        }
        stats
    }
}

/// How much a counter rose over `values` (sorted by time; the first is the
/// value at the range's start). A u16 counter that wrapped is followed; one
/// that went back a little was corrected and counts nothing.
pub fn counter_delta(values: &[i64]) -> Option<i64> {
    let first = values.first()?;
    let mut delta = 0;
    let mut previous = *first;
    for value in &values[1..] {
        let d = value - previous;
        delta += match d {
            d if d < -32768 => d + 65536,
            d if d < 0 => 0,
            d => d,
        };
        previous = *value;
    }
    Some(delta)
}

/// The energy (in units × hours) of power buckets of `len` seconds: each
/// bucket's average held for its length. Time without buckets counts 0;
/// no buckets at all: unknown.
pub fn energy(buckets: &[Bucket], len: i64, scale: u32) -> Option<f64> {
    if buckets.is_empty() {
        return None;
    }
    let factor = 10f64.powi(scale as i32);
    Some(
        buckets
            .iter()
            .map(|b| b.acc.avg() / factor * len as f64 / 3600.0)
            .sum(),
    )
}

/// Min, average and max over buckets
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct MinAvgMax {
    pub min: f64,
    pub avg: f64,
    pub max: f64,
}

pub fn min_avg_max(buckets: &[Bucket], scale: u32) -> Option<MinAvgMax> {
    let mut iter = buckets.iter();
    let mut acc: Acc = iter.next()?.acc;
    for b in iter {
        acc.merge(&b.acc);
    }
    let factor = 10f64.powi(scale as i32);
    Some(MinAvgMax {
        min: acc.min as f64 / factor,
        avg: acc.avg() / factor,
        max: acc.max as f64 / factor,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn timeline(initial: State, changes: &[(i64, State)]) -> Timeline {
        Timeline {
            from: 0,
            to: 100,
            initial,
            changes: changes.to_vec(),
        }
    }

    #[test]
    fn runs() {
        let on = |v: i64| v == 1;
        // on at the start (a run from before), off, on again till the end
        let t = timeline(Some(1), &[(10, Some(0)), (40, Some(1))]);
        assert_eq!(
            t.on(on),
            OnStats {
                seconds: 70,
                starts: 1,
                since: Some(40)
            }
        );
        // unknown (gateway stopped), then on: no start
        let t = timeline(Some(0), &[(10, None), (50, Some(1)), (60, Some(0))]);
        assert_eq!(
            t.on(on),
            OnStats {
                seconds: 10,
                starts: 0,
                since: None
            }
        );
        // entries into an enum value: defrosts
        let t = timeline(
            Some(1),
            &[(10, Some(3)), (15, Some(1)), (50, Some(3)), (55, Some(4))],
        );
        assert_eq!(t.on(|v| v == 3).starts, 2);
        assert_eq!(t.on(|v| v == 3).seconds, 10);
    }

    #[test]
    fn counters() {
        assert_eq!(counter_delta(&[]), None);
        assert_eq!(counter_delta(&[5]), Some(0));
        assert_eq!(counter_delta(&[5, 7, 9]), Some(4));
        assert_eq!(counter_delta(&[65534, 65535, 1]), Some(3));
        assert_eq!(counter_delta(&[10, 9, 12]), Some(3));
    }

    #[test]
    fn energy_and_ranges() {
        let bucket = |t, n, min, max, sum| Bucket {
            t,
            series: 1,
            acc: Acc { n, min, max, sum },
        };
        // 2.0 kW for one hour of 1 m buckets
        let buckets: Vec<_> = (0..60)
            .map(|i| bucket(i * 60, 2, 2000, 2000, 4000))
            .collect();
        assert!((energy(&buckets, 60, 3).unwrap() - 2.0).abs() < 1e-9);
        assert_eq!(energy(&[], 60, 3), None);
        let range = min_avg_max(&[bucket(0, 2, 10, 30, 40), bucket(60, 2, -10, 0, -10)], 1);
        assert_eq!(
            range,
            Some(MinAvgMax {
                min: -1.0,
                avg: 0.75,
                max: 3.0
            })
        );
    }
}
