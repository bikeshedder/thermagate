//! What the history holds in RAM: the open buckets of each tier, and what is
//! waiting for the next flush. Queries read it, too, so charts reach "now".

use std::collections::{HashMap, hash_map::Entry};

/// The bucket lengths of the tiers, in seconds: 1 minute, 5 minutes, 1 hour
pub const TIERS: [i64; 3] = [60, 300, 3600];

/// The samples of one bucket
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Acc {
    pub n: i64,
    pub min: i64,
    pub max: i64,
    pub sum: i64,
}

impl Acc {
    pub fn new(raw: i64) -> Self {
        Self {
            n: 1,
            min: raw,
            max: raw,
            sum: raw,
        }
    }

    pub fn add(&mut self, raw: i64) {
        self.merge(&Self::new(raw));
    }

    pub fn merge(&mut self, other: &Self) {
        self.n += other.n;
        self.min = self.min.min(other.min);
        self.max = self.max.max(other.max);
        self.sum += other.sum;
    }

    /// The average (of the stored integers)
    pub fn avg(&self) -> f64 {
        self.sum as f64 / self.n as f64
    }
}

/// A bucket of one series, starting at `t`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bucket {
    pub t: i64,
    pub series: i64,
    pub acc: Acc,
}

/// A state: `None` is unknown
pub type State = Option<i64>;

/// What waits for the next flush
#[derive(Debug, Default)]
pub struct Pending {
    /// Closed buckets, by tier
    pub samples: [Vec<Bucket>; 3],
    /// (t, series, state)
    pub states: Vec<(i64, i64, State)>,
    /// (t, series, value)
    pub counters: Vec<(i64, i64, i64)>,
    /// (family, YYYY-MM, kWh)
    pub months: Vec<(String, String, i64)>,
    /// Settings seen for the first time: (t, device, param ID, data). Not a
    /// change, so they wait for the flush; changes are written at once.
    pub settings: Vec<(i64, String, u16, u16)>,
}

impl Pending {
    pub fn is_empty(&self) -> bool {
        self.samples.iter().all(Vec::is_empty)
            && self.states.is_empty()
            && self.counters.is_empty()
            && self.months.is_empty()
            && self.settings.is_empty()
    }

    pub fn len(&self) -> usize {
        self.samples.iter().map(Vec::len).sum::<usize>()
            + self.states.len()
            + self.counters.len()
            + self.months.len()
            + self.settings.len()
    }
}

#[derive(Debug, Default)]
pub struct Buffer {
    /// The open bucket of each series, by tier
    open: [HashMap<i64, Bucket>; 3],
    pub pending: Pending,
    last_state: HashMap<i64, State>,
    last_counter: HashMap<i64, i64>,
}

impl Buffer {
    /// A sample of a measurement
    pub fn sample(&mut self, series: i64, t: i64, raw: i64) {
        for (tier, len) in TIERS.iter().enumerate() {
            let start = t - t.rem_euclid(*len);
            let new = Bucket {
                t: start,
                series,
                acc: Acc::new(raw),
            };
            match self.open[tier].entry(series) {
                Entry::Occupied(mut e) if e.get().t == start => e.get_mut().acc.add(raw),
                // another bucket (the next one, or an earlier one when the
                // clock went back): the open one is done
                Entry::Occupied(mut e) => {
                    let done = std::mem::replace(e.get_mut(), new);
                    self.pending.samples[tier].push(done);
                }
                Entry::Vacant(e) => {
                    e.insert(new);
                }
            }
        }
    }

    /// A state; kept only if it changed. Returns whether it did.
    pub fn state(&mut self, series: i64, t: i64, state: State) -> bool {
        if self.last_state.get(&series) == Some(&state) {
            return false;
        }
        // nothing known yet and nothing known now: no change
        if state.is_none() && !self.last_state.contains_key(&series) {
            return false;
        }
        self.last_state.insert(series, state);
        self.pending.states.push((t, series, state));
        true
    }

    /// The value of a counter; kept only if it changed. Returns whether it did.
    pub fn counter(&mut self, series: i64, t: i64, raw: i64) -> bool {
        if self.last_counter.insert(series, raw) == Some(raw) {
            return false;
        }
        self.pending.counters.push((t, series, raw));
        true
    }

    /// A month of the heat pump's statistics
    pub fn month(&mut self, family: &str, month: String, kwh: i64) {
        self.pending.months.push((family.to_owned(), month, kwh));
    }

    /// The states known from earlier runs
    pub fn set_last_states(&mut self, states: HashMap<i64, State>) {
        self.last_state = states;
    }

    /// The counter values known from earlier runs
    pub fn set_last_counters(&mut self, counters: HashMap<i64, i64>) {
        self.last_counter = counters;
    }

    /// The series whose last state is known
    pub fn known_states(&self) -> Vec<i64> {
        self.last_state
            .iter()
            .filter(|(_, state)| state.is_some())
            .map(|(series, _)| *series)
            .collect()
    }

    /// Closes the buckets that ended by `now`: a series that stopped
    /// getting samples isn't held back.
    pub fn close_until(&mut self, now: i64) {
        for (tier, len) in TIERS.iter().enumerate() {
            let pending = &mut self.pending.samples[tier];
            self.open[tier].retain(|_, bucket| {
                let done = bucket.t + len <= now;
                if done {
                    pending.push(*bucket);
                }
                !done
            });
        }
    }

    /// Closes every bucket, finished or not (on shutdown). A bucket written
    /// partially is merged with the rest when that comes.
    pub fn close_all(&mut self) {
        for tier in 0..TIERS.len() {
            let open = std::mem::take(&mut self.open[tier]);
            self.pending.samples[tier].extend(open.into_values());
        }
    }

    /// The buckets of `series` in RAM that start in `from..to`, pending and
    /// open, sorted by time. A pending and an open bucket of the same time
    /// (after a clock jump) are merged.
    pub fn buckets(&self, tier: usize, series: i64, from: i64, to: i64) -> Vec<Bucket> {
        let mut buckets: Vec<Bucket> = Vec::new();
        let candidates = self.pending.samples[tier]
            .iter()
            .chain(self.open[tier].get(&series));
        for bucket in candidates {
            if bucket.series != series || bucket.t < from || bucket.t >= to {
                continue;
            }
            match buckets.iter_mut().find(|b| b.t == bucket.t) {
                Some(b) => b.acc.merge(&bucket.acc),
                None => buckets.push(*bucket),
            }
        }
        buckets.sort_by_key(|b| b.t);
        buckets
    }

    /// The pending states of `series` up to `to`, sorted by time
    pub fn states(&self, series: i64, to: i64) -> Vec<(i64, State)> {
        self.pending
            .states
            .iter()
            .filter(|(t, s, _)| *s == series && *t <= to)
            .map(|(t, _, state)| (*t, *state))
            .collect()
    }

    /// The pending values of the counter `series` up to `to`, sorted by time
    pub fn counters(&self, series: i64, to: i64) -> Vec<(i64, i64)> {
        self.pending
            .counters
            .iter()
            .filter(|(t, s, _)| *s == series && *t <= to)
            .map(|(t, _, raw)| (*t, *raw))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The start of an hour
    const T0: i64 = 1_800_000_000;

    #[test]
    fn buckets_roll_over() {
        let mut buffer = Buffer::default();
        buffer.sample(1, T0 + 10, 200);
        buffer.sample(1, T0 + 40, 220);
        assert!(buffer.pending.is_empty());
        // the next minute closes the first 1 m bucket only
        buffer.sample(1, T0 + 70, 180);
        assert_eq!(
            buffer.pending.samples[0],
            vec![Bucket {
                t: T0,
                series: 1,
                acc: Acc {
                    n: 2,
                    min: 200,
                    max: 220,
                    sum: 420
                }
            }]
        );
        assert!(buffer.pending.samples[1].is_empty());
        // queries see the open buckets
        let open = buffer.buckets(1, 1, T0, T0 + 3600);
        assert_eq!(open.len(), 1);
        assert_eq!(open[0].acc.n, 3);
        assert_eq!(open[0].acc.min, 180);

        buffer.sample(1, T0 + 3600, 100);
        assert_eq!(buffer.pending.samples[0].len(), 2);
        assert_eq!(buffer.pending.samples[1].len(), 1);
        assert_eq!(buffer.pending.samples[2].len(), 1);
        assert_eq!(buffer.pending.samples[2][0].acc.n, 3);
    }

    #[test]
    fn close_until_and_all() {
        let mut buffer = Buffer::default();
        buffer.sample(1, T0 + 10, 1);
        buffer.sample(2, T0 + 70, 1);
        buffer.close_until(T0 + 60);
        assert_eq!(buffer.pending.samples[0].len(), 1);
        assert_eq!(buffer.pending.samples[0][0].series, 1);
        buffer.close_all();
        assert_eq!(buffer.pending.samples[0].len(), 2);
        assert_eq!(buffer.pending.samples[1].len(), 2);
        assert_eq!(buffer.pending.samples[2].len(), 2);
        assert!(buffer.buckets(0, 1, 0, i64::MAX).len() == 1);
    }

    #[test]
    fn clock_going_back() {
        let mut buffer = Buffer::default();
        buffer.sample(1, T0 + 130, 1);
        buffer.sample(1, T0 + 10, 3);
        assert_eq!(buffer.pending.samples[0].len(), 1);
        let buckets = buffer.buckets(0, 1, T0, T0 + 3600);
        assert_eq!(
            buckets.iter().map(|b| b.t).collect::<Vec<_>>(),
            [T0, T0 + 120]
        );
    }

    #[test]
    fn states_and_counters_only_change() {
        let mut buffer = Buffer::default();
        assert!(!buffer.state(1, T0, None));
        assert!(buffer.state(1, T0, Some(0)));
        assert!(!buffer.state(1, T0 + 10, Some(0)));
        assert!(buffer.state(1, T0 + 20, Some(1)));
        assert!(buffer.state(1, T0 + 30, None));
        assert_eq!(
            buffer.states(1, T0 + 20),
            vec![(T0, Some(0)), (T0 + 20, Some(1))]
        );
        assert!(buffer.counter(2, T0, 100));
        assert!(!buffer.counter(2, T0 + 10, 100));
        assert!(buffer.counter(2, T0 + 20, 101));
        assert_eq!(buffer.counters(2, i64::MAX).len(), 2);

        // known from an earlier run
        let mut buffer = Buffer::default();
        buffer.set_last_states(HashMap::from([(1, Some(1))]));
        assert!(!buffer.state(1, T0, Some(1)));
        assert_eq!(buffer.known_states(), vec![1]);
    }
}
