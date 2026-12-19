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

/// The steps of a meter's counter: (from, to, rise) between each two
/// values (sorted by time). No u16 wrap: a drop means the meter was reset
/// or replaced, and that step counts nothing.
pub fn meter_steps(values: &[(i64, i64)]) -> Vec<(i64, i64, i64)> {
    values
        .windows(2)
        .map(|w| (w[0].0, w[1].0, (w[1].1 - w[0].1).max(0)))
        .collect()
}

/// The compressor's timeline without its blips: an "on" of at most `len`
/// seconds that comes at most `gap` seconds after a stop, while `mode` is
/// `idle` all through it, is part of the outdoor unit's stop, not a start
pub fn drop_blips(
    compressor: &Timeline,
    mode: &Timeline,
    idle: i64,
    gap: i64,
    len: i64,
) -> Timeline {
    let mode_at = |t: i64| {
        mode.changes
            .iter()
            .take_while(|(c, _)| *c <= t)
            .last()
            .map_or(mode.initial, |(_, s)| *s)
    };
    let idle_over = |a: i64, b: i64| {
        mode_at(a) == Some(idle)
            && mode
                .changes
                .iter()
                .all(|(t, s)| *t <= a || *t > b || *s == Some(idle))
    };
    let c = &compressor.changes;
    let mut changes = Vec::with_capacity(c.len());
    let mut i = 0;
    while i < c.len() {
        if i >= 1
            && i + 1 < c.len()
            && c[i - 1].1 == Some(0)
            && c[i].1.is_some_and(|v| v != 0)
            && c[i + 1].1 == Some(0)
            && c[i].0 - c[i - 1].0 <= gap
            && c[i + 1].0 - c[i].0 <= len
            && idle_over(c[i].0, c[i + 1].0)
        {
            i += 2;
            continue;
        }
        changes.push(c[i]);
        i += 1;
    }
    Timeline {
        changes,
        ..compressor.clone()
    }
}

/// The runs of a timeline: (from, to, state, the state before)
pub fn runs(timeline: &Timeline) -> Vec<(i64, i64, State, State)> {
    let mut runs = Vec::new();
    let (mut state, mut since, mut before) = (timeline.initial, timeline.from, None);
    for (t, next) in &timeline.changes {
        runs.push((since, *t, state, before));
        (before, state, since) = (state, *next, *t);
    }
    if timeline.to > since {
        runs.push((since, timeline.to, state, before));
    }
    runs
}

/// Spreads `amount`, which accrued evenly over `from..to`, over the runs:
/// each run's share goes to `add`, with its state and the one before; the
/// share outside all runs to `add` with unknown states.
pub fn spread(
    runs: &[(i64, i64, State, State)],
    from: i64,
    to: i64,
    amount: f64,
    mut add: impl FnMut(State, State, f64),
) {
    if to <= from {
        // a point: the run it falls into
        let run = runs.iter().find(|(a, b, ..)| *a <= from && from < *b);
        add(run.and_then(|r| r.2), run.and_then(|r| r.3), amount);
        return;
    }
    let mut covered = 0;
    for (a, b, state, before) in runs {
        let overlap = to.min(*b) - from.max(*a);
        if overlap > 0 {
            covered += overlap;
            add(
                *state,
                *before,
                amount * overlap as f64 / (to - from) as f64,
            );
        }
    }
    if covered < to - from {
        add(
            None,
            None,
            amount * (to - from - covered) as f64 / (to - from) as f64,
        );
    }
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

/// The compressor's runs in a timeline of its state: (start, stop), the
/// stop `None` while it still runs at the end. Only a start from a known
/// "off" counts – a run that was going when the gateway started has no
/// start. An unknown stretch of at most `bridge` seconds between two equal
/// states (the gateway restarted) is taken as that state.
pub fn compressor_runs(timeline: &Timeline, bridge: i64) -> Vec<(i64, Option<i64>)> {
    let on = |state: State| state.map(|v| v != 0);
    // the stretches of each state, short unknown ones bridged
    let mut stretches: Vec<(i64, i64, Option<bool>)> = Vec::new();
    for (from, to, state, _) in runs(timeline) {
        let state = on(state);
        stretches.push((from, to, state));
        let n = stretches.len();
        if n >= 3
            && stretches[n - 2].2.is_none()
            && stretches[n - 2].1 - stretches[n - 2].0 <= bridge
            && stretches[n - 3].2 == state
        {
            stretches.truncate(n - 2);
            stretches.last_mut().expect("a stretch").1 = to;
        } else if n >= 2 && stretches[n - 2].2 == state {
            stretches.pop();
            stretches.last_mut().expect("a stretch").1 = to;
        }
    }
    let mut out = Vec::new();
    for (i, (from, to, state)) in stretches.iter().enumerate() {
        if *state != Some(true) || i == 0 || stretches[i - 1].2 != Some(false) {
            continue;
        }
        match stretches.get(i + 1) {
            Some((_, _, Some(false))) => out.push((*from, Some(*to))),
            // the gateway stopped: when it stopped isn't known
            Some(_) => {}
            None => out.push((*from, (*to < timeline.to).then_some(*to))),
        }
    }
    out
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
    fn meter_steps_drop_to_zero() {
        assert_eq!(meter_steps(&[(0, 100)]), []);
        assert_eq!(
            meter_steps(&[(0, 65530), (60, 65600), (120, 10), (180, 30)]),
            [(0, 60, 70), (60, 120, 0), (120, 180, 20)]
        );
    }

    #[test]
    fn spreads_over_runs() {
        let tl = timeline(Some(1), &[(100, Some(3)), (200, Some(1)), (300, None)]);
        let runs = super::runs(&Timeline { to: 400, ..tl });
        assert_eq!(
            runs,
            [
                (0, 100, Some(1), None),
                (100, 200, Some(3), Some(1)),
                (200, 300, Some(1), Some(3)),
                (300, 400, None, Some(1)),
            ]
        );
        let mut got = Vec::new();
        spread(&runs, 50, 150, 10.0, |s, b, a| got.push((s, b, a)));
        assert_eq!(got, [(Some(1), None, 5.0), (Some(3), Some(1), 5.0)]);
        got.clear();
        spread(&runs, 350, 450, 4.0, |s, b, a| got.push((s, b, a)));
        assert_eq!(got, [(None, Some(1), 2.0), (None, None, 2.0)]);
        got.clear();
        spread(&runs, 150, 150, 1.0, |s, b, a| got.push((s, b, a)));
        assert_eq!(got, [(Some(3), Some(1), 1.0)]);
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

    #[test]
    fn compressor_runs_bridge_restarts() {
        let timeline = Timeline {
            from: 0,
            to: 10_000,
            initial: Some(1),
            changes: vec![
                // going when the gateway started: no start
                (100, Some(0)),
                (1000, Some(1)),
                // a restart of 30 s while it ran
                (1500, None),
                (1530, Some(1)),
                (2000, Some(0)),
                // a long gap: unknown how it went on
                (3000, Some(1)),
                (3100, None),
                (5000, Some(0)),
                // still running at the end
                (9000, Some(1)),
            ],
        };
        assert_eq!(
            compressor_runs(&timeline, 120),
            vec![(1000, Some(2000)), (9000, None)]
        );
    }

    #[test]
    fn blips_dropped() {
        let compressor = Timeline {
            from: 0,
            to: 10_000,
            initial: Some(0),
            changes: vec![
                (100, Some(1)),
                // stopped, a blip 6 s later: the stop's
                (1000, Some(0)),
                (1006, Some(1)),
                (1016, Some(0)),
                (2000, Some(1)),
                // a short run with a request: a start
                (3000, Some(0)),
                (3010, Some(1)),
                (3020, Some(0)),
                // a blip too late after the stop
                (4000, Some(1)),
                (5000, Some(0)),
                (5100, Some(1)),
                (5110, Some(0)),
                // too long
                (6000, Some(1)),
                (7000, Some(0)),
                (7010, Some(1)),
                (7100, Some(0)),
            ],
        };
        // no request (0) except 2900–3100
        let mode = Timeline {
            from: 0,
            to: 10_000,
            initial: Some(0),
            changes: vec![(2900, Some(1)), (3100, Some(0))],
        };
        let runs = compressor_runs(&drop_blips(&compressor, &mode, 0, 60, 60), 120);
        assert_eq!(
            runs,
            vec![
                (100, Some(1000)),
                (2000, Some(3000)),
                (3010, Some(3020)),
                (4000, Some(5000)),
                (5100, Some(5110)),
                (6000, Some(7000)),
                (7010, Some(7100)),
            ]
        );
    }
}
