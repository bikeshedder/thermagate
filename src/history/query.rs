//! The read side: series, transitions and statistics for the API, from the
//! database merged with what the buffer still holds in RAM.

use std::{
    collections::BTreeMap,
    path::Path,
    sync::{Arc, RwLock},
};

use deadpool_sqlite::{Config as PoolConfig, Pool, PoolConfig as PoolSize, Runtime};
use jiff::{Timestamp, tz::TimeZone};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use super::{
    HistoryError, Source,
    buffer::{Acc, Bucket, Buffer, State, TIERS},
    db::{SAMPLE_TABLES, configure},
    derived, scale,
    stats::{
        MinAvgMax, Timeline, compressor_runs, counter_delta, drop_blips, energy, meter_steps,
        min_avg_max, runs as runs_of, spread,
    },
    unix_now, value_of,
};
use crate::{
    catalog::{
        Catalog,
        param::{Param, ParamType},
    },
    meter::{self, BLIP_GAP, BLIP_LEN, MeterConfig, Part, RUN_ON_END_KW, RUN_ON_MAX},
    model::{unit::Unit, value::Value},
    sensor,
};

/// The most points a series gets: a finer tier is used while it stays below
/// (a week of 5-minute buckets, a day of 1-minute ones)
const MAX_POINTS: i64 = 7 * 288;

/// The most days `daily` returns
const MAX_DAYS: usize = 400;

/// How far back a run that is still going is looked for
const LOOKBACK: i64 = 2 * 86400;

/// How far back a cycle that reaches into the cycles' window is looked for
const CYCLE_LOOKBACK: i64 = 12 * 3600;

/// The params the statistics are made of: (device, param)
const COMPRESSOR: (&str, &str) = ("outdoor", "status_compressor");
const MODE: (&str, &str) = ("hg1", "mode");
const OUTSIDE: (&str, &str) = ("hg1", "outside_temp");
const BACKUP_HEATER: (&str, &str) = ("hg1", "buh_current_output");
const HEAT_POWER: (&str, &str) = (derived::DEVICE, "heat_power");
const HEAT_POWER_PHX: (&str, &str) = (derived::DEVICE, "heat_power_phx");
const DELTA_T: (&str, &str) = (derived::DEVICE, "delta_t");
const HEAT_POWER_EXT: (&str, &str) = (derived::DEVICE, "heat_power_ext");
const DELTA_T_EXT: (&str, &str) = (derived::DEVICE, "delta_t_ext");
const VOLUME_FLOW: (&str, &str) = ("hg1", "volume_flow");
const FEED_PHX: (&str, &str) = ("hg1", "feed_temp_phx");
const RETURN: (&str, &str) = ("hg1", "return_flow_temp");

/// A standby period counts from this long (s) …
const STANDBY_MIN: i64 = 600;

/// … with the pump moving at least this (l/h)
const STANDBY_MIN_FLOW: f64 = 100.0;

/// An unknown stretch of the compressor's state at most this long (s) is a
/// restart of the gateway, the state the same as on both sides
const RESTART_BRIDGE: i64 = 120;

/// A run's heat and electricity are known if the buckets cover this share
/// of it
const RUN_COVERAGE: f64 = 0.9;

/// Below this many kWh of electricity a COP isn't worth showing
const MIN_COP_KWH: f64 = 0.5;
const HEAT: &str = "energy_hp_total";
const ELECTRICAL: &str = "energy_electrical";
const COUNTERS: &[&str] = &[
    "energy_hp_heating",
    "energy_hp_cooling",
    "energy_hot_water",
    HEAT,
    ELECTRICAL,
    "energy_ext_hot_water",
    "energy_ext_heating",
    "runtime_compressor",
    "runtime_pump",
];

/// Reads the history
#[derive(Clone)]
pub struct History {
    pool: Pool,
    buffer: Arc<RwLock<Buffer>>,
    catalog: Arc<Catalog>,
    tz: TimeZone,
    /// How long each tier is kept, in seconds
    retention: [i64; 3],
    meters: Arc<Vec<MeterConfig>>,
}

/// A series' buckets: `[t, avg, min, max]`
#[derive(Debug, Serialize)]
pub struct Series {
    pub device: String,
    pub param: String,
    pub unit: Option<Unit>,
    /// The bucket length in seconds
    pub step: i64,
    pub points: Vec<[f64; 4]>,
}

/// A state's changes
#[derive(Debug, Serialize)]
pub struct States {
    pub device: String,
    pub param: String,
    /// The state at `from`
    pub initial: Option<Value>,
    /// `[t, state]`; `null`: unknown (thermagate wasn't running)
    pub changes: Vec<(i64, Option<Value>)>,
}

/// The compressor in a range
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Compressor {
    /// Seconds it ran
    pub runtime: i64,
    pub starts: u32,
    /// Seconds per start
    pub average_run: Option<i64>,
    /// When the current run began, if it runs at the end of the range
    pub running_since: Option<i64>,
}

/// The statistics of a range
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub from: i64,
    pub to: i64,
    pub compressor: Option<Compressor>,
    pub defrosts: Option<u32>,
    pub hot_water_cycles: Option<u32>,
    /// How much each counter rose (kWh, h)
    pub counters: BTreeMap<&'static str, i64>,
    /// Heat ÷ electrical energy, from the counters
    pub cop: Option<f64>,
    /// kWh of the backup heater
    pub backup_heater: Option<f64>,
    /// kWh of heat worked out from volume flow and delta T
    pub heat_estimate: Option<f64>,
    pub outside_temp: Option<MinAvgMax>,
    pub delta_t: Option<MinAvgMax>,
    /// From the meters, if there are any
    #[serde(skip_serializing_if = "Option::is_none")]
    pub electricity: Option<Electricity>,
    /// kWh the water lost outside the compressor's runs, from the external
    /// pair (`[[heat_meter]]`) if it was recorded: with the compressor off
    /// the pump still moves water through the outdoor unit. Includes the
    /// pair's offset until it is calibrated.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub standby_loss: Option<f64>,
}

/// The metered electricity of a range, and the heat it made
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Electricity {
    /// The parts of the heat pump the meters measure
    pub parts: Vec<Part>,
    /// The parts they don't
    pub missing: Vec<Part>,
    /// kWh of all meters; unknown while one of them has no values
    pub total: Option<f64>,
    /// `total` by the heat pump's mode
    pub by_mode: ByMode,
    /// From the heat pump's sensors: after the backup heater if it is
    /// metered, else after the plate heat exchanger (the compressor's)
    #[serde(flatten)]
    pub heat: HeatFigures,
    /// From the external pair (`[[heat_meter]]`), if it was recorded
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ext: Option<HeatFigures>,
}

/// The heat of a range and the COPs with the metered electricity
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HeatFigures {
    /// kWh, standby as 0
    pub heat: Option<f64>,
    pub heat_by_mode: ByMode,
    /// heat ÷ total, defrosts included
    pub cop: Option<f64>,
    /// Each defrost counted in the mode it interrupted
    pub cop_by_mode: CopByMode,
}

/// kWh of heat, of the external pair's heat and of electricity, unrounded
type Figures = (Option<f64>, Option<f64>, Option<f64>);

/// A run of the compressor, through its run-on
#[derive(Debug, Clone, Copy)]
struct Piece {
    start: i64,
    /// `None` while it runs
    stop: Option<i64>,
    /// The end of the run-on; `None` while it goes on
    end: Option<i64>,
    /// The next run belongs to the same cycle
    joined: bool,
}

/// A stop of the compressor up to this long (s) after a defrost ended is
/// the defrost's: it ends the defrost with a pause of a few minutes
const DEFROST_STOP: i64 = 120;

/// Whether the stop at `stop` belongs to a defrost, the compressor starting
/// again at `next` (or not)
fn defrost_stop(defrosts: &[(i64, i64)], stop: i64, next: Option<i64>) -> bool {
    defrosts
        .iter()
        .any(|(a, b)| *b >= stop - DEFROST_STOP && *a <= next.unwrap_or(stop))
}

/// The compressor's runs, cycle by cycle, and the heats over them, as (t,
/// kW) buckets
#[derive(Debug, Default)]
struct Spans {
    tier: usize,
    runs: Vec<Piece>,
    /// The defrosts: (from, to)
    defrosts: Vec<(i64, i64)>,
    heat: Vec<(i64, f64)>,
    heat_ext: Vec<(i64, f64)>,
}

/// kWh by the heat pump's mode. Every other mode is standby; unknown is
/// while thermagate didn't know the mode.
#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ByMode {
    pub heating: f64,
    pub hot_water: f64,
    pub cooling: f64,
    pub defrost: f64,
    pub standby: f64,
    pub unknown: f64,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CopByMode {
    pub heating: Option<f64>,
    pub hot_water: Option<f64>,
    pub cooling: Option<f64>,
}

/// Where a share of electricity or heat goes
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ModeBucket {
    Heating,
    HotWater,
    Cooling,
    /// With the mode it interrupted, if that was one of the three above
    Defrost(Option<usize>),
    Standby,
    Unknown,
}

/// Adds up kWh by mode; a defrost also into the mode it interrupted
#[derive(Debug, Default)]
struct ModeSums {
    by_mode: ByMode,
    /// heating, hot water, cooling, each with its defrosts
    with_defrosts: [f64; 3],
}

impl ModeSums {
    fn add(&mut self, bucket: ModeBucket, kwh: f64) {
        let m = &mut self.by_mode;
        match bucket {
            ModeBucket::Heating => m.heating += kwh,
            ModeBucket::HotWater => m.hot_water += kwh,
            ModeBucket::Cooling => m.cooling += kwh,
            ModeBucket::Defrost(_) => m.defrost += kwh,
            ModeBucket::Standby => m.standby += kwh,
            ModeBucket::Unknown => m.unknown += kwh,
        }
        match bucket {
            ModeBucket::Heating => self.with_defrosts[0] += kwh,
            ModeBucket::HotWater => self.with_defrosts[1] += kwh,
            ModeBucket::Cooling => self.with_defrosts[2] += kwh,
            ModeBucket::Defrost(Some(i)) => self.with_defrosts[i] += kwh,
            _ => {}
        }
    }

    fn rounded(&self) -> ByMode {
        let m = &self.by_mode;
        ByMode {
            heating: round3(m.heating),
            hot_water: round3(m.hot_water),
            cooling: round3(m.cooling),
            defrost: round3(m.defrost),
            standby: round3(m.standby),
            unknown: round3(m.unknown),
        }
    }
}

fn round3(v: f64) -> f64 {
    // an empty sum is -0.0
    (v * 1000.0).round() / 1000.0 + 0.0
}

/// heat ÷ electricity, with enough electricity
fn cop(heat: f64, electricity: f64) -> Option<f64> {
    (electricity >= MIN_COP_KWH).then(|| (heat / electricity * 100.0).round() / 100.0)
}

/// A stretch with the pump running and nothing heating: what the sensors
/// show is their offset plus the heat the water loses on its way through
/// the outdoor unit (and, for the external pair, the pipes outside)
#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct StandbyPeriod {
    pub from: i64,
    pub to: i64,
    /// l/h, mean
    pub flow: f64,
    /// The heat pump's t-V − t-R (`feed_temp_phx` − `return_flow_temp`), mean
    pub delta_t: Option<f64>,
    /// The external pair's (`delta_t_ext`), mean
    pub delta_t_ext: Option<f64>,
    /// kW lost, from the external pair (−`heat_power_ext`), mean
    pub loss_ext: Option<f64>,
}

/// A run of the compressor with the pump's run-on after it, or a cycle of
/// such runs (see [`Cycle`])
#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Run {
    pub start: i64,
    /// When the compressor stopped; `None` while it runs
    pub stop: Option<i64>,
    /// When the run-on ended (the heat fell to 0.05 kW, at the latest 15
    /// minutes after the stop); `None` while it goes on. A run that the
    /// next one of its cycle follows ends where that one starts.
    pub end: Option<i64>,
    /// The mode it ran in the longest: Heating, HotWater or Cooling; a run
    /// that is mostly a defrost: Defrost
    pub mode: Option<String>,
    pub defrosts: u32,
    /// kWh of heat, from start to end (so far): the heat pump's sensors
    pub heat: Option<f64>,
    /// The same from the external pair, if it was recorded
    pub heat_ext: Option<f64>,
    /// kWh the meters counted from start to end (so far)
    pub electricity: Option<f64>,
    pub cop: Option<f64>,
    pub cop_ext: Option<f64>,
}

/// A cycle of the compressor: from its start through the pump's run-on,
/// defrosts included. The compressor may stop for a moment before a defrost
/// and pauses for a few minutes after it; those stops don't end the cycle.
#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Cycle {
    #[serde(flatten)]
    pub total: Run,
    /// Its parts, oldest first: each defrost – from its start until the
    /// compressor heats again – and the runs between them
    pub runs: Vec<Run>,
}

/// The statistics of a local day
#[derive(Debug, Serialize)]
pub struct Day {
    /// YYYY-MM-DD
    pub date: String,
    #[serde(flatten)]
    pub summary: Summary,
}

/// A month of the heat pump's statistics
#[derive(Debug, Serialize)]
pub struct Month {
    pub family: String,
    /// YYYY-MM
    pub month: String,
    pub kwh: i64,
}

/// A change of a setting
#[derive(Debug, Serialize)]
pub struct SettingChange {
    pub t: i64,
    pub device: String,
    pub param: String,
    pub old: Option<Value>,
    pub new: Option<Value>,
    pub source: Option<Source>,
}

/// What a query needs besides the connection
struct Ctx<'a> {
    conn: &'a Connection,
    buffer: &'a Buffer,
    catalog: &'a Catalog,
    retention: [i64; 3],
    meters: &'a [MeterConfig],
    now: i64,
}

impl History {
    pub fn new(
        path: &Path,
        buffer: Arc<RwLock<Buffer>>,
        catalog: Arc<Catalog>,
        tz: TimeZone,
        retention: [i64; 2],
        meters: Vec<MeterConfig>,
    ) -> Result<Self, HistoryError> {
        let mut config = PoolConfig::new(path);
        config.pool = Some(PoolSize::new(2));
        let pool = config
            .create_pool(Runtime::Tokio1)
            .map_err(|e| HistoryError::Pool(e.to_string()))?;
        Ok(Self {
            pool,
            buffer,
            catalog,
            tz,
            retention: [retention[0], retention[1], i64::MAX],
            meters: Arc::new(meters),
        })
    }

    /// The newest value of a counter
    pub async fn last_counter(
        &self,
        device: &str,
        param: &str,
    ) -> Result<Option<i64>, HistoryError> {
        let (device, param) = (device.to_owned(), param.to_owned());
        self.with(move |ctx, _| match ctx.series_id(&device, &param)? {
            Some(id) => Ok(ctx
                .counter_rows(id, ctx.now, ctx.now)?
                .last()
                .map(|(_, raw)| *raw)),
            None => Ok(None),
        })
        .await
    }

    /// Runs `f` on a pooled connection while the buffer can't be flushed: what
    /// it reads from the database and from RAM is one consistent state.
    async fn with<R, F>(&self, f: F) -> Result<R, HistoryError>
    where
        R: Send + 'static,
        F: FnOnce(&Ctx, &TimeZone) -> rusqlite::Result<R> + Send + 'static,
    {
        let conn = self
            .pool
            .get()
            .await
            .map_err(|e| HistoryError::Pool(e.to_string()))?;
        let buffer = self.buffer.clone();
        let catalog = self.catalog.clone();
        let tz = self.tz.clone();
        let retention = self.retention;
        let meters = self.meters.clone();
        conn.interact(move |conn| {
            configure(conn)?;
            conn.execute_batch("PRAGMA query_only = 1")?;
            let buffer = buffer.read().expect("history buffer");
            let ctx = Ctx {
                conn,
                buffer: &buffer,
                catalog: &catalog,
                retention,
                meters: &meters,
                now: unix_now(),
            };
            f(&ctx, &tz)
        })
        .await
        .map_err(|e| HistoryError::Pool(e.to_string()))?
        .map_err(HistoryError::from)
    }

    /// The buckets of `params` of `device` in `from..to`. `step` (60, 300,
    /// 3600) picks the tier; else the finest one that still has the range
    /// and gives at most `MAX_POINTS`.
    pub async fn series(
        &self,
        device: String,
        params: Vec<String>,
        from: i64,
        to: i64,
        step: Option<i64>,
    ) -> Result<Vec<Series>, HistoryError> {
        self.with(move |ctx, _| {
            let tier = step
                .and_then(|step| TIERS.iter().position(|len| *len == step))
                .unwrap_or_else(|| ctx.tier(from, to));
            let mut series = Vec::new();
            for param in params {
                let Some((unit, scale)) = ctx.meta(&device, &param) else {
                    continue;
                };
                let factor = 10f64.powi(scale as i32);
                let points = match ctx.series_id(&device, &param)? {
                    Some(id) => ctx
                        .buckets(tier, id, from, to)?
                        .iter()
                        .map(|b| {
                            [
                                b.t as f64,
                                b.acc.avg() / factor,
                                b.acc.min as f64 / factor,
                                b.acc.max as f64 / factor,
                            ]
                        })
                        .collect(),
                    None => Vec::new(),
                };
                series.push(Series {
                    device: device.clone(),
                    param,
                    unit,
                    step: TIERS[tier],
                    points,
                });
            }
            Ok(series)
        })
        .await
    }

    /// The changes of a state in `from..=to`, and its state at `from`
    pub async fn states(
        &self,
        device: String,
        param: String,
        from: i64,
        to: i64,
    ) -> Result<Option<States>, HistoryError> {
        self.with(move |ctx, _| {
            let Some(catalog_param) = ctx.catalog.param_by_name(&param) else {
                return Ok(None);
            };
            let timeline = match ctx.series_id(&device, &param)? {
                Some(id) => ctx.timeline(id, from, to)?,
                None => Timeline::default(),
            };
            let value = |state: State| state.and_then(|raw| value_of(catalog_param, raw));
            Ok(Some(States {
                initial: value(timeline.initial),
                changes: timeline
                    .changes
                    .iter()
                    .map(|(t, state)| (*t, value(*state)))
                    .collect(),
                device,
                param,
            }))
        })
        .await
    }

    /// The statistics of `from..to`
    pub async fn summary(&self, from: i64, to: i64) -> Result<Summary, HistoryError> {
        self.with(move |ctx, _| ctx.summary(from, to)).await
    }

    /// The statistics of each local day that `from..to` touches
    pub async fn daily(&self, from: i64, to: i64) -> Result<Vec<Day>, HistoryError> {
        self.with(move |ctx, tz| {
            let mut days = Vec::new();
            let Ok(start) = Timestamp::from_second(from) else {
                return Ok(days);
            };
            let mut date = start.to_zoned_datetime(tz.clone()).date();
            while days.len() < MAX_DAYS {
                let (Ok(day), Ok(next)) = (
                    date.to_zoned_datetime(tz.clone()),
                    date.tomorrow()
                        .and_then(|d| d.to_zoned_datetime(tz.clone())),
                ) else {
                    break;
                };
                let (day_from, day_to) =
                    (day.timestamp().as_second(), next.timestamp().as_second());
                if day_from >= to {
                    break;
                }
                days.push(Day {
                    date: date.to_string(),
                    summary: ctx.summary(day_from, day_to)?,
                });
                date = next.date();
            }
            Ok(days)
        })
        .await
    }

    /// The compressor's cycles that started in `from..to`, oldest first
    pub async fn cycles(&self, from: i64, to: i64) -> Result<Vec<Cycle>, HistoryError> {
        self.with(move |ctx, _| ctx.cycles(from, to)).await
    }

    /// The standby periods in `from..to`, see [`StandbyPeriod`]
    pub async fn standby(&self, from: i64, to: i64) -> Result<Vec<StandbyPeriod>, HistoryError> {
        self.with(move |ctx, _| ctx.standby(from, to)).await
    }

    /// The heat pump's monthly statistics
    pub async fn months(&self) -> Result<Vec<Month>, HistoryError> {
        self.with(|ctx, _| {
            let mut stmt = ctx
                .conn
                .prepare("SELECT family, month, kwh FROM device_months ORDER BY month, family")?;
            stmt.query_map([], |row| {
                Ok(Month {
                    family: row.get(0)?,
                    month: row.get(1)?,
                    kwh: row.get(2)?,
                })
            })?
            .collect()
        })
        .await
    }

    /// The changes of settings in `from..to`, newest first (at most `limit`)
    pub async fn settings_log(
        &self,
        from: i64,
        to: i64,
        device: Option<String>,
        param: Option<String>,
        limit: u32,
    ) -> Result<Vec<SettingChange>, HistoryError> {
        self.with(move |ctx, _| {
            let param_id = match &param {
                Some(name) => match ctx.catalog.param_by_name(name) {
                    Some(p) => Some(p.id),
                    None => return Ok(Vec::new()),
                },
                None => None,
            };
            let mut stmt = ctx.conn.prepare(
                "SELECT t, device, param_id, old_raw, new_raw, source FROM settings_log
                 WHERE t >= ?1 AND t < ?2 AND (?3 IS NULL OR device = ?3)
                     AND (?4 IS NULL OR param_id = ?4)
                 ORDER BY t DESC LIMIT ?5",
            )?;
            let rows = stmt.query_map(params![from, to, device, param_id, limit], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, u16>(2)?,
                    row.get::<_, Option<u16>>(3)?,
                    row.get::<_, u16>(4)?,
                    row.get::<_, i64>(5)?,
                ))
            })?;
            let mut changes = Vec::new();
            for row in rows {
                let (t, device, param_id, old, new, source) = row?;
                let param = ctx.catalog.param_by_id(param_id);
                let decode = |raw: Option<u16>| {
                    use crate::can::param::CanParam;
                    param
                        .zip(raw)
                        .and_then(|(p, raw)| p.decode(raw.to_be_bytes()))
                };
                changes.push(SettingChange {
                    t,
                    device,
                    param: param
                        .map_or_else(|| format!("0x{param_id:04x}"), |p| p.name.to_string()),
                    old: decode(old),
                    new: decode(Some(new)),
                    source: Source::from_i64(source),
                });
            }
            Ok(changes)
        })
        .await
    }
}

impl Ctx<'_> {
    /// The unit and scale of a series
    fn meta(&self, device: &str, param: &str) -> Option<(Option<Unit>, u32)> {
        if device == derived::DEVICE {
            return derived::by_name(param).map(|d| (d.unit, d.scale));
        }
        if device == sensor::DEVICE {
            return Some((Some(Unit::DegCelsius), sensor::SCALE));
        }
        if device.starts_with("meter_") {
            return match param {
                "power" => Some((Some(Unit::Watt), 0)),
                "energy" => Some((Some(Unit::WattHours), 0)),
                _ => None,
            };
        }
        self.catalog
            .param_by_name(param)
            .map(|p| (p.unit(), scale(p)))
    }

    /// The finest tier that still has `from` and gives at most `MAX_POINTS`
    fn tier(&self, from: i64, to: i64) -> usize {
        TIERS
            .iter()
            .zip(self.retention)
            .position(|(len, kept)| {
                (to - from) / len <= MAX_POINTS && from >= self.now.saturating_sub(kept)
            })
            .unwrap_or(TIERS.len() - 1)
    }

    fn series_id(&self, device: &str, param: &str) -> rusqlite::Result<Option<i64>> {
        self.conn
            .query_row(
                "SELECT id FROM series WHERE device = ?1 AND param = ?2",
                params![device, param],
                |row| row.get(0),
            )
            .optional()
    }

    /// The buckets of a series starting in `from..to`, from the database and RAM
    fn buckets(
        &self,
        tier: usize,
        series: i64,
        from: i64,
        to: i64,
    ) -> rusqlite::Result<Vec<Bucket>> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT t, n, min, max, sum FROM {} WHERE t >= ?1 AND t < ?2 AND series = ?3 ORDER BY t",
            SAMPLE_TABLES[tier]
        ))?;
        let mut buckets: Vec<Bucket> = stmt
            .query_map(params![from, to, series], |row| {
                Ok(Bucket {
                    t: row.get(0)?,
                    series,
                    acc: Acc {
                        n: row.get(1)?,
                        min: row.get(2)?,
                        max: row.get(3)?,
                        sum: row.get(4)?,
                    },
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        for bucket in self.buffer.buckets(tier, series, from, to) {
            // a bucket written partially at a shutdown, continued since
            match buckets.binary_search_by_key(&bucket.t, |b| b.t) {
                Ok(index) => buckets[index].acc.merge(&bucket.acc),
                Err(index) => buckets.insert(index, bucket),
            }
        }
        Ok(buckets)
    }

    /// The compressor's states in `from..=to`, its blips (see
    /// [`BLIP_GAP`]) dropped
    fn compressor_timeline(&self, id: i64, from: i64, to: i64) -> rusqlite::Result<Timeline> {
        let timeline = self.timeline(id, from, to)?;
        let (Some(mode), Some(idle)) = (
            self.series_id(MODE.0, MODE.1)?,
            self.enum_value(MODE.1, "NoRequest"),
        ) else {
            return Ok(timeline);
        };
        let mode = self.timeline(mode, from, to)?;
        Ok(drop_blips(
            &timeline,
            &mode,
            idle,
            BLIP_GAP as i64,
            BLIP_LEN as i64,
        ))
    }

    /// The states of a series in `from..=to`, from the database and RAM
    fn timeline(&self, series: i64, from: i64, to: i64) -> rusqlite::Result<Timeline> {
        let initial = self
            .conn
            .prepare_cached(
                "SELECT t, raw FROM states WHERE series = ?1 AND t <= ?2 ORDER BY t DESC LIMIT 1",
            )?
            .query_row(params![series, from], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, State>(1)?))
            })
            .optional()?;
        let mut rows: Vec<(i64, State)> = initial.into_iter().collect();
        let mut stmt = self.conn.prepare_cached(
            "SELECT t, raw FROM states WHERE series = ?1 AND t > ?2 AND t <= ?3 ORDER BY t",
        )?;
        for row in stmt.query_map(params![series, from, to], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })? {
            rows.push(row?);
        }
        rows.extend(self.buffer.states(series, to));
        rows.sort_by_key(|(t, _)| *t);
        let mut timeline = Timeline {
            from,
            to: to.min(self.now),
            ..Default::default()
        };
        for (t, state) in rows {
            if t <= from {
                timeline.initial = state;
            } else if timeline
                .changes
                .last()
                .map_or(timeline.initial, |(_, s)| *s)
                != state
            {
                timeline.changes.push((t, state));
            }
        }
        Ok(timeline)
    }

    /// The values of a counter: the one at `from` (if known), then each in
    /// `from..=to`
    fn counter_values(&self, series: i64, from: i64, to: i64) -> rusqlite::Result<Vec<i64>> {
        Ok(self
            .counter_rows(series, from, to)?
            .into_iter()
            .map(|(_, raw)| raw)
            .collect())
    }

    /// `counter_values` with their times
    fn counter_rows(&self, series: i64, from: i64, to: i64) -> rusqlite::Result<Vec<(i64, i64)>> {
        let mut rows: Vec<(i64, i64)> = Vec::new();
        let initial = self
            .conn
            .prepare_cached(
                "SELECT t, raw FROM counters WHERE series = ?1 AND t <= ?2 ORDER BY t DESC LIMIT 1",
            )?
            .query_row(params![series, from], |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()?;
        rows.extend(initial);
        let mut stmt = self.conn.prepare_cached(
            "SELECT t, raw FROM counters WHERE series = ?1 AND t > ?2 AND t <= ?3 ORDER BY t",
        )?;
        for row in stmt.query_map(params![series, from, to], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })? {
            rows.push(row?);
        }
        rows.extend(self.buffer.counters(series, to));
        rows.sort_by_key(|(t, _)| *t);
        // the last value at or before `from` starts it
        let start = rows.iter().rposition(|(t, _)| *t <= from).unwrap_or(0);
        rows.drain(..start);
        Ok(rows)
    }

    /// The heat pump's heat series: after the backup heater if it is
    /// metered, else at the plate heat exchanger (the compressor's)
    fn heat_series(&self) -> (&'static str, &'static str) {
        if self
            .meters
            .iter()
            .any(|m| m.measures.contains(&Part::BackupHeater))
        {
            HEAT_POWER
        } else {
            HEAT_POWER_PHX
        }
    }

    /// (t, kW) of the buckets of a heat series starting in `from..to`
    fn heat_buckets(
        &self,
        tier: usize,
        (device, param): (&str, &str),
        from: i64,
        to: i64,
    ) -> rusqlite::Result<Vec<(i64, f64)>> {
        let factor = 10f64.powi(derived::by_name(param).map_or(0, |d| d.scale) as i32);
        Ok(match self.series_id(device, param)? {
            Some(id) => self
                .buckets(tier, id, from, to)?
                .iter()
                .map(|b| (b.t, b.acc.avg() / factor))
                .collect(),
            None => Vec::new(),
        })
    }

    /// The compressor's runs of the cycles that started in `from..to`, with
    /// the end of the pump's run-on, and the heats over them: the heat
    /// pump's and, if it was recorded, the external pair's. The run-on ends
    /// by the external pair's heat if there is one: the heat pump's own may
    /// sit off by an offset that ends it at once.
    ///
    /// A stop that belongs to a defrost (see [`defrost_stop`]) doesn't end
    /// the cycle if the compressor starts again within [`RUN_ON_MAX`]; if
    /// it doesn't, the run-on lasts that long: the heat is below 0 then.
    ///
    /// With `overlapping` a cycle that started before `from` (up to
    /// [`CYCLE_LOOKBACK`]) and may reach into it is kept too.
    fn spans(&self, from: i64, to: i64, overlapping: bool) -> rusqlite::Result<Spans> {
        let mut spans = Spans::default();
        let Some(id) = self.series_id(COMPRESSOR.0, COMPRESSOR.1)? else {
            return Ok(spans);
        };
        let to_now = to.min(self.now);
        let gap = RUN_ON_MAX as i64;
        // a run-on may reach past `to`, and the run needs the off before it
        let lookback = if overlapping { CYCLE_LOOKBACK } else { 3600 };
        let timeline =
            self.compressor_timeline(id, from - lookback, (to_now + gap).min(self.now))?;
        let all = compressor_runs(&timeline, RESTART_BRIDGE);
        spans.defrosts = self.defrosts(timeline.from, timeline.to)?;
        let joined: Vec<bool> = (0..all.len())
            .map(|i| match (all[i].1, all.get(i + 1)) {
                (Some(stop), Some((next, _))) => {
                    next - stop <= gap && defrost_stop(&spans.defrosts, stop, Some(*next))
                }
                _ => false,
            })
            .collect();
        // the start of each run's cycle
        let mut cycle_start = Vec::with_capacity(all.len());
        for (i, (start, _)) in all.iter().enumerate() {
            let first = if i > 0 && joined[i - 1] {
                cycle_start[i - 1]
            } else {
                *start
            };
            cycle_start.push(first);
        }
        // the latest its cycle may end: its last run's stop plus the run-on
        let mut cycle_reach = vec![i64::MAX; all.len()];
        for i in (0..all.len()).rev() {
            cycle_reach[i] = match all[i].1 {
                _ if joined[i] => cycle_reach[i + 1],
                Some(stop) => stop + gap,
                None => i64::MAX,
            };
        }
        let kept: Vec<usize> = (0..all.len())
            .filter(|i| {
                let start = cycle_start[*i];
                if overlapping {
                    start < to_now && cycle_reach[*i] > from
                } else {
                    (from..to_now).contains(&start)
                }
            })
            .collect();
        let Some(first) = kept.first().map(|i| all[*i].0) else {
            return Ok(spans);
        };
        spans.tier = if first >= self.now.saturating_sub(self.retention[0]) {
            0
        } else {
            1
        };
        let len = TIERS[spans.tier];
        spans.heat = self.heat_buckets(spans.tier, self.heat_series(), first - len, timeline.to)?;
        spans.heat_ext = self.heat_buckets(spans.tier, HEAT_POWER_EXT, first - len, timeline.to)?;
        let ending = if spans.heat_ext.is_empty() {
            &spans.heat
        } else {
            &spans.heat_ext
        };
        for i in kept {
            let (start, stop) = all[i];
            let next = all.get(i + 1).map(|(s, _)| *s);
            let end = stop.and_then(|stop| {
                if joined[i] {
                    return next;
                }
                let limit = next.map_or(stop + gap, |n| n.min(stop + gap));
                let fallen = (!defrost_stop(&spans.defrosts, stop, None))
                    .then(|| {
                        ending
                            .iter()
                            .find(|(t, kw)| *t >= stop && *kw <= RUN_ON_END_KW)
                            .map(|(t, _)| *t)
                    })
                    .flatten();
                match fallen {
                    Some(t) if t < limit => Some(t),
                    _ if limit <= self.now => Some(limit),
                    _ => None,
                }
            });
            spans.runs.push(Piece {
                start,
                stop,
                end,
                joined: joined[i],
            });
        }
        Ok(spans)
    }

    /// The defrosts in `from..to`: (from, to)
    fn defrosts(&self, from: i64, to: i64) -> rusqlite::Result<Vec<(i64, i64)>> {
        let (Some(id), Some(defrost)) = (
            self.series_id(MODE.0, MODE.1)?,
            self.enum_value(MODE.1, "Defrost"),
        ) else {
            return Ok(Vec::new());
        };
        Ok(runs_of(&self.timeline(id, from, to)?)
            .into_iter()
            .filter(|(_, _, state, _)| *state == Some(defrost))
            .map(|(a, b, _, _)| (a, b))
            .collect())
    }

    /// The share of `t..t + len` the runs (start through run-on) cover
    fn in_runs(runs: &[Piece], now: i64, t: i64, len: i64) -> f64 {
        let covered: i64 = runs
            .iter()
            .map(|r| (t + len).min(r.end.unwrap_or(now)) - t.max(r.start))
            .filter(|overlap| *overlap > 0)
            .sum();
        (covered as f64 / len as f64).min(1.0)
    }

    /// The metered electricity in `from..to` and the heat, by mode. Heat
    /// outside the compressor's runs (start through run-on) counts 0 unless
    /// the backup heater heats: there the heat pump's sensors show mostly
    /// their offset. The external pair's loss there is in
    /// [`Summary::standby_loss`].
    fn electricity(&self, from: i64, to: i64) -> rusqlite::Result<Option<Electricity>> {
        if self.meters.is_empty() {
            return Ok(None);
        }
        let to_now = to.min(self.now);
        let parts: Vec<Part> = Part::ALL
            .into_iter()
            .filter(|part| self.meters.iter().any(|m| m.measures.contains(part)))
            .collect();
        let missing = Part::ALL
            .into_iter()
            .filter(|part| !parts.contains(part))
            .collect();

        // the counters' steps, in kWh
        let mut steps = Vec::new();
        let mut all_known = true;
        for config in self.meters.iter() {
            let rows = match self.series_id(&meter::series_device(&config.id), "energy")? {
                Some(id) => self.counter_rows(id, from, to_now)?,
                None => Vec::new(),
            };
            all_known &= !rows.is_empty();
            steps.extend(
                meter_steps(&rows)
                    .into_iter()
                    .map(|(a, b, wh)| (a, b, wh as f64 / 1000.0)),
            );
        }

        let tier = self.tier(from, to);
        let len = TIERS[tier];
        let runs = self.spans(from - LOOKBACK, to, false)?.runs;
        let backup_heater: Vec<i64> = match self.series_id(BACKUP_HEATER.0, BACKUP_HEATER.1)? {
            Some(id) => self
                .buckets(tier, id, from, to)?
                .iter()
                .filter(|b| b.acc.max > 0)
                .map(|b| b.t)
                .collect(),
            None => Vec::new(),
        };
        // the heat, as kWh per bucket, standby as 0
        let heat_of = |series| -> rusqlite::Result<Vec<(i64, i64, f64)>> {
            Ok(self
                .heat_buckets(tier, series, from, to)?
                .into_iter()
                .map(|(t, kw)| {
                    let share = if backup_heater.contains(&t) {
                        1.0
                    } else {
                        Self::in_runs(&runs, self.now, t, len)
                    };
                    (t, t + len, kw * len as f64 / 3600.0 * share)
                })
                .collect())
        };
        let heat = heat_of(self.heat_series())?;
        let heat_ext = heat_of(HEAT_POWER_EXT)?;

        // the modes over everything the steps cover, and what came before
        let earliest = steps.iter().map(|s| s.0).min().unwrap_or(from).min(from);
        let modes = match self.series_id(MODE.0, MODE.1)? {
            Some(id) => runs_of(&self.timeline(id, earliest - LOOKBACK, to_now)?),
            None => Vec::new(),
        };
        let code = |code| self.enum_value(MODE.1, code);
        let [heating, hot_water, cooling, defrost] =
            ["Heating", "HotWater", "Cooling", "Defrost"].map(code);
        let mode_of = |state: Option<i64>| -> Option<usize> {
            let state = state?;
            [heating, hot_water, cooling]
                .iter()
                .position(|v| *v == Some(state))
        };
        let bucket = |state: Option<i64>, before: Option<i64>| match state {
            None => ModeBucket::Unknown,
            Some(s) if Some(s) == defrost => ModeBucket::Defrost(mode_of(before)),
            s => match mode_of(s) {
                Some(0) => ModeBucket::Heating,
                Some(1) => ModeBucket::HotWater,
                Some(2) => ModeBucket::Cooling,
                _ => ModeBucket::Standby,
            },
        };

        let mut electricity = ModeSums::default();
        for (a, b, kwh) in &steps {
            spread(&modes, *a, *b, *kwh, |s, before, share| {
                electricity.add(bucket(s, before), share)
            });
        }
        let total = all_known.then(|| steps.iter().map(|s| s.2).sum::<f64>());
        let figures = |heat: &[(i64, i64, f64)]| -> HeatFigures {
            let mut sums = ModeSums::default();
            for (a, b, kwh) in heat {
                spread(&modes, *a, *b, *kwh, |s, before, share| {
                    sums.add(bucket(s, before), share)
                });
            }
            let heat_total = (!heat.is_empty()).then(|| heat.iter().map(|h| h.2).sum::<f64>());
            let [h, w, c] =
                [0, 1, 2].map(|i| cop(sums.with_defrosts[i], electricity.with_defrosts[i]));
            HeatFigures {
                heat: heat_total.map(round3),
                heat_by_mode: sums.rounded(),
                cop: match (heat_total, total) {
                    (Some(heat), Some(total)) => cop(heat, total),
                    _ => None,
                },
                cop_by_mode: CopByMode {
                    heating: h,
                    hot_water: w,
                    cooling: c,
                },
            }
        };
        Ok(Some(Electricity {
            parts,
            missing,
            total: total.map(round3),
            by_mode: electricity.rounded(),
            heat: figures(&heat),
            ext: (!heat_ext.is_empty()).then(|| figures(&heat_ext)),
        }))
    }

    /// See [`History::cycles`]
    fn cycles(&self, from: i64, to: i64) -> rusqlite::Result<Vec<Cycle>> {
        let spans = self.spans(from, to, true)?;
        let Some(first) = spans.runs.first().map(|r| r.start) else {
            return Ok(Vec::new());
        };
        let len = TIERS[spans.tier];
        let span_to = self.now.min(to.min(self.now) + RUN_ON_MAX as i64);
        // (t, W) of each meter
        let mut power: Vec<Vec<(i64, f64)>> = Vec::new();
        for config in self.meters {
            power.push(
                match self.series_id(&meter::series_device(&config.id), "power")? {
                    Some(id) => self
                        .buckets(spans.tier, id, first - len, span_to)?
                        .iter()
                        .map(|b| (b.t, b.acc.avg()))
                        .collect(),
                    None => Vec::new(),
                },
            );
        }
        let modes = match self.series_id(MODE.0, MODE.1)? {
            Some(id) => runs_of(&self.timeline(id, first, span_to)?),
            None => Vec::new(),
        };
        let code_of = |value: i64| -> Option<String> {
            let param = self.catalog.param_by_name(MODE.1)?;
            match value_of(param, value)? {
                Value::Enum8(_, code) | Value::Enum16(_, code) => code.map(|c| c.to_string()),
                _ => None,
            }
        };
        let defrost = self.enum_value(MODE.1, "Defrost");
        // the mode it ran in the longest in start..until, defrosts left out
        let mode_of = |start: i64, until: i64| {
            let mut by_mode: BTreeMap<i64, i64> = BTreeMap::new();
            for (a, b, state, _) in &modes {
                let overlap = (*b).min(until) - (*a).max(start);
                if let Some(state) = state
                    && Some(*state) != defrost
                    && overlap > 0
                {
                    *by_mode.entry(*state).or_default() += overlap;
                }
            }
            by_mode
                .iter()
                .max_by_key(|(_, seconds)| **seconds)
                .and_then(|(value, _)| code_of(*value))
                .filter(|code| ["Heating", "HotWater", "Cooling"].contains(&code.as_str()))
        };
        let run_cop = |heat: Option<f64>, electricity: Option<f64>| match (heat, electricity) {
            (Some(h), Some(e)) if e > 0.0 => Some((h / e * 100.0).round() / 100.0),
            _ => None,
        };
        // (heat, heat_ext, electricity) in start..until, unrounded
        let figures = |start: i64, until: i64| {
            let integrate = |samples: &[(i64, f64)]| -> Option<f64> {
                let (mut sum, mut covered) = (0.0, 0);
                for (t, value) in samples {
                    let overlap = (t + len).min(until) - (*t).max(start);
                    if overlap > 0 {
                        sum += value * overlap as f64;
                        covered += overlap;
                    }
                }
                (until > start && covered as f64 >= RUN_COVERAGE * (until - start) as f64)
                    .then(|| sum / 3600.0)
            };
            let electricity = power
                .iter()
                .map(|p| integrate(p).map(|wh| wh / 1000.0))
                .sum::<Option<f64>>()
                .filter(|_| !power.is_empty());
            (
                integrate(&spans.heat),
                integrate(&spans.heat_ext),
                electricity,
            )
        };
        let run = |start: i64,
                   stop: Option<i64>,
                   end: Option<i64>,
                   mode: Option<String>,
                   defrosts: u32,
                   (heat, heat_ext, electricity): Figures| {
            Run {
                start,
                stop,
                end,
                mode,
                defrosts,
                heat: heat.map(round3),
                heat_ext: heat_ext.map(round3),
                electricity: electricity.map(round3),
                cop: run_cop(heat, electricity),
                cop_ext: run_cop(heat_ext, electricity),
            }
        };

        let defrost_code = defrost.and_then(code_of);
        let mut out = Vec::new();
        let mut cycle: Vec<Piece> = Vec::new();
        for piece in &spans.runs {
            cycle.push(*piece);
            if piece.joined {
                continue;
            }
            let (head, last) = (cycle[0], cycle[cycle.len() - 1]);
            let until = last.end.unwrap_or(self.now);
            // ended before the window, run-on included
            if until <= from {
                cycle.clear();
                continue;
            }
            // the stops and starts between its runs
            let gaps: Vec<(i64, i64)> = cycle
                .windows(2)
                .filter_map(|w| Some((w[0].stop?, w[1].start)))
                .collect();
            // each defrost: from its start (or the stop just before it)
            // until the compressor heats again – after the pause it may end
            // with, or at the cycle's end
            let mut parts: Vec<(i64, i64)> = Vec::new();
            for (a, b) in &spans.defrosts {
                if *b <= head.start || *a >= until {
                    continue;
                }
                let mine: Vec<&(i64, i64)> = gaps
                    .iter()
                    .filter(|(stop, next)| defrost_stop(&[(*a, *b)], *stop, Some(*next)))
                    .collect();
                let from = mine.first().map_or(*a, |(stop, _)| (*stop).min(*a));
                let ends_cycle = last
                    .stop
                    .is_some_and(|stop| defrost_stop(&[(*a, *b)], stop, None));
                let to = if ends_cycle {
                    until
                } else {
                    mine.last().map_or(*b, |(_, next)| *next).max(*b)
                };
                let (from, to) = (from.max(head.start), to.min(until));
                match parts.last_mut() {
                    Some(part) if from <= part.1 => part.1 = part.1.max(to),
                    _ => parts.push((from, to)),
                }
            }
            // the runs between the defrosts
            let mut runs = Vec::new();
            let mut at = head.start;
            let last_stop = last.stop.unwrap_or(until);
            for (from, to) in parts.iter().copied().chain([(until, until)]) {
                if from > at {
                    let (stop, end) = if from == until {
                        (last.stop, last.end)
                    } else {
                        (Some(from), Some(from))
                    };
                    runs.push(run(
                        at,
                        stop,
                        end,
                        mode_of(at, stop.unwrap_or(until)),
                        0,
                        figures(at, from),
                    ));
                }
                if to > from {
                    let (stop, end) = if to == until {
                        (Some(to.min(last_stop)), last.end)
                    } else {
                        (Some(to), Some(to))
                    };
                    runs.push(run(
                        from,
                        stop,
                        end,
                        defrost_code.clone(),
                        1,
                        figures(from, to),
                    ));
                }
                at = to;
            }
            let total = run(
                head.start,
                last.stop,
                last.end,
                mode_of(head.start, last.stop.unwrap_or(until)),
                runs.iter().map(|r| r.defrosts).sum(),
                figures(head.start, until),
            );
            out.push(Cycle { total, runs });
            cycle.clear();
        }
        Ok(out)
    }

    /// See [`History::standby`]
    fn standby(&self, from: i64, to: i64) -> rusqlite::Result<Vec<StandbyPeriod>> {
        let Some(id) = self.series_id(COMPRESSOR.0, COMPRESSOR.1)? else {
            return Ok(Vec::new());
        };
        let to_now = to.min(self.now);
        // off, the run-on over: after a stop, or a start of thermagate
        // (when it stopped isn't known), RUN_ON_MAX later
        let off: Vec<(i64, i64)> = runs_of(&self.compressor_timeline(id, from - 3600, to_now)?)
            .into_iter()
            .filter(|(_, _, state, _)| *state == Some(0))
            .map(|(a, b, _, _)| ((a + RUN_ON_MAX as i64).max(from), b.min(to_now)))
            .filter(|(a, b)| b > a)
            .collect();
        let Some(first) = off.first().map(|(a, _)| *a) else {
            return Ok(Vec::new());
        };
        let tier = if first >= self.now.saturating_sub(self.retention[0]) {
            0
        } else {
            1
        };
        let len = TIERS[tier];
        let minutes = |(device, param): (&str, &str)| -> rusqlite::Result<BTreeMap<i64, f64>> {
            let scale = if device == derived::DEVICE {
                derived::by_name(param).map_or(0, |d| d.scale)
            } else {
                self.param(param).map_or(0, scale)
            };
            let factor = 10f64.powi(scale as i32);
            Ok(match self.series_id(device, param)? {
                Some(id) => self
                    .buckets(tier, id, first, to_now)?
                    .iter()
                    .map(|b| (b.t, b.acc.avg() / factor))
                    .collect(),
                None => BTreeMap::new(),
            })
        };
        let flow = minutes(VOLUME_FLOW)?;
        let feed = minutes(FEED_PHX)?;
        let return_ = minutes(RETURN)?;
        let backup_heater = minutes(BACKUP_HEATER)?;
        let delta_ext = minutes(DELTA_T_EXT)?;
        let heat_ext = minutes(HEAT_POWER_EXT)?;

        let mut periods = Vec::new();
        for (a, b) in off {
            // the steady stretches: the pump runs, the backup heater doesn't
            let mut stretch: Vec<i64> = Vec::new();
            let mut flush = |stretch: &mut Vec<i64>| {
                if let (Some(&start), Some(&last)) = (stretch.first(), stretch.last())
                    && last + len - start >= STANDBY_MIN
                {
                    let mean = |values: &BTreeMap<i64, f64>| -> Option<f64> {
                        let found: Vec<f64> = stretch
                            .iter()
                            .filter_map(|t| values.get(t))
                            .copied()
                            .collect();
                        (found.len() as f64 >= RUN_COVERAGE * stretch.len() as f64)
                            .then(|| found.iter().sum::<f64>() / found.len() as f64)
                    };
                    let delta: BTreeMap<i64, f64> = stretch
                        .iter()
                        .filter_map(|t| Some((*t, feed.get(t)? - return_.get(t)?)))
                        .collect();
                    periods.push(StandbyPeriod {
                        from: start,
                        to: last + len,
                        flow: mean(&flow).map_or(0.0, |f| f.round()),
                        delta_t: mean(&delta).map(|d| (d * 100.0).round() / 100.0),
                        delta_t_ext: mean(&delta_ext).map(|d| (d * 100.0).round() / 100.0),
                        loss_ext: mean(&heat_ext).map(|kw| round3(-kw)),
                    });
                }
                stretch.clear();
            };
            for (t, liters) in flow.range(a..b - len + 1) {
                let steady = *liters >= STANDBY_MIN_FLOW
                    && backup_heater.get(t).is_none_or(|buh| *buh <= 0.0)
                    && stretch.last().is_none_or(|last| t - last <= len);
                if !steady {
                    flush(&mut stretch);
                }
                if *liters >= STANDBY_MIN_FLOW && backup_heater.get(t).is_none_or(|buh| *buh <= 0.0)
                {
                    stretch.push(*t);
                }
            }
            flush(&mut stretch);
        }
        Ok(periods)
    }

    /// The value of the enum code `code` of `param`
    fn enum_value(&self, param: &str, code: &str) -> Option<i64> {
        match &self.catalog.param_by_name(param)?.r#type {
            ParamType::Enum8(e) => e
                .variants
                .iter()
                .find(|v| v.code.as_str() == code)
                .map(|v| i64::from(v.value)),
            ParamType::Enum16(e) => e
                .variants
                .iter()
                .find(|v| v.code.as_str() == code)
                .map(|v| i64::from(v.value)),
            _ => None,
        }
    }

    fn param(&self, name: &str) -> Option<&Param> {
        self.catalog.param_by_name(name)
    }

    fn summary(&self, from: i64, to: i64) -> rusqlite::Result<Summary> {
        let to_now = to.min(self.now);
        let tier = self.tier(from, to);
        let len = TIERS[tier];

        let compressor = match self.series_id(COMPRESSOR.0, COMPRESSOR.1)? {
            Some(id) => {
                // from further back, for a run that began before `from`
                let extended = self.compressor_timeline(id, from - LOOKBACK, to)?;
                let since = extended.on(|v| v != 0).since;
                let run = clip(&extended, from).on(|v| v != 0);
                Some(Compressor {
                    runtime: run.seconds,
                    starts: run.starts,
                    average_run: (run.starts > 0).then(|| run.seconds / i64::from(run.starts)),
                    running_since: since,
                })
            }
            None => None,
        };

        let (mut defrosts, mut hot_water_cycles) = (None, None);
        if let Some(id) = self.series_id(MODE.0, MODE.1)? {
            let timeline = self.timeline(id, from, to)?;
            let entries = |code: &str| {
                self.enum_value(MODE.1, code)
                    .map(|value| timeline.on(|v| v == value).starts)
            };
            defrosts = entries("Defrost");
            hot_water_cycles = entries("HotWater");
        }

        let mut counters = BTreeMap::new();
        for name in COUNTERS {
            if let Some(id) = self.series_id("hg1", name)?
                && let Some(delta) = counter_delta(&self.counter_values(id, from, to_now)?)
            {
                counters.insert(*name, delta);
            }
        }
        let cop = match (counters.get(HEAT), counters.get(ELECTRICAL)) {
            (Some(heat), Some(electrical)) if *electrical > 0 => {
                Some(*heat as f64 / *electrical as f64)
            }
            _ => None,
        };

        let buckets = |(device, param): (&str, &str)| -> rusqlite::Result<Option<Vec<Bucket>>> {
            match self.series_id(device, param)? {
                Some(id) => self.buckets(tier, id, from, to).map(Some),
                None => Ok(None),
            }
        };
        let param_scale = |name: &str| self.param(name).map_or(0, scale);
        let derived_scale = |name: &str| derived::by_name(name).map_or(0, |d| d.scale);

        Ok(Summary {
            from,
            to,
            compressor,
            defrosts,
            hot_water_cycles,
            counters,
            cop,
            backup_heater: buckets(BACKUP_HEATER)?
                .and_then(|b| energy(&b, len, param_scale(BACKUP_HEATER.1))),
            heat_estimate: buckets(HEAT_POWER)?
                .and_then(|b| energy(&b, len, derived_scale(HEAT_POWER.1))),
            outside_temp: buckets(OUTSIDE)?.and_then(|b| min_avg_max(&b, param_scale(OUTSIDE.1))),
            delta_t: buckets(DELTA_T)?.and_then(|b| min_avg_max(&b, derived_scale(DELTA_T.1))),
            electricity: self.electricity(from, to)?,
            standby_loss: self.standby_loss(from, to)?,
        })
    }

    /// See [`Summary::standby_loss`]: the external pair's heat outside the
    /// compressor's runs and the backup heater's heating, negated
    fn standby_loss(&self, from: i64, to: i64) -> rusqlite::Result<Option<f64>> {
        let tier = self.tier(from, to);
        let len = TIERS[tier];
        let heat = self.heat_buckets(tier, HEAT_POWER_EXT, from, to)?;
        if heat.is_empty() {
            return Ok(None);
        }
        let runs = self.spans(from - LOOKBACK, to, false)?.runs;
        let backup_heater: Vec<i64> = match self.series_id(BACKUP_HEATER.0, BACKUP_HEATER.1)? {
            Some(id) => self
                .buckets(tier, id, from, to)?
                .iter()
                .filter(|b| b.acc.max > 0)
                .map(|b| b.t)
                .collect(),
            None => Vec::new(),
        };
        let lost: f64 = heat
            .iter()
            .filter(|(t, _)| !backup_heater.contains(t))
            .map(|(t, kw)| {
                -kw * len as f64 / 3600.0 * (1.0 - Self::in_runs(&runs, self.now, *t, len))
            })
            .sum();
        Ok(Some(round3(lost)))
    }
}

/// The part of a timeline from `from` on
fn clip(timeline: &Timeline, from: i64) -> Timeline {
    let mut clipped = Timeline {
        from: from.max(timeline.from),
        to: timeline.to,
        initial: timeline.initial,
        changes: Vec::new(),
    };
    for (t, state) in &timeline.changes {
        if *t <= from {
            clipped.initial = *state;
        } else {
            clipped.changes.push((*t, *state));
        }
    }
    clipped
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::{buffer::Pending, db::Db};

    const T0: i64 = 1_800_000_000 - 1_800_000_000 % 86400;

    #[test]
    fn summary_from_database_and_ram() {
        let mut db = Db::open_in_memory().unwrap();
        let catalog = Catalog::load().unwrap();
        let compressor = db.series_id("outdoor", "status_compressor").unwrap();
        let mode = db.series_id("hg1", "mode").unwrap();
        let heat = db.series_id("hg1", HEAT).unwrap();
        let electrical = db.series_id("hg1", ELECTRICAL).unwrap();
        let outside = db.series_id("hg1", "outside_temp").unwrap();

        // the day before: the compressor starts at 23:00
        let pending = Pending {
            states: vec![
                (T0 - 7200, compressor, Some(0)),
                (T0 - 3600, compressor, Some(1)),
                (T0 - 3600, mode, Some(1)),
                (T0 + 1800, mode, Some(3)),
                (T0 + 2100, mode, Some(1)),
            ],
            counters: vec![(T0 - 60, heat, 1000), (T0 - 60, electrical, 300)],
            samples: [
                vec![Bucket {
                    t: T0,
                    series: outside,
                    acc: Acc {
                        n: 2,
                        min: 50,
                        max: 70,
                        sum: 120,
                    },
                }],
                vec![],
                vec![],
            ],
            ..Default::default()
        };
        db.flush(&pending, T0).unwrap();

        // still in RAM: the compressor stops at 02:00, counters rise
        let mut buffer = Buffer::default();
        buffer.set_last_states([(compressor, Some(1))].into());
        buffer.state(compressor, T0 + 7200, Some(0));
        buffer.counter(heat, T0 + 7000, 1018);
        buffer.counter(electrical, T0 + 7000, 305);

        let ctx = Ctx {
            conn: db.conn(),
            buffer: &buffer,
            catalog: &catalog,
            retention: [14 * 86400, 365 * 86400, i64::MAX],
            meters: &[],
            now: T0 + 86400,
        };
        let s = ctx.summary(T0, T0 + 86400).unwrap();
        let c = s.compressor.unwrap();
        assert_eq!((c.runtime, c.starts, c.running_since), (7200, 0, None));
        assert_eq!(s.defrosts, Some(1));
        assert_eq!(s.hot_water_cycles, Some(0));
        assert_eq!(s.counters[HEAT], 18);
        assert_eq!(s.counters[ELECTRICAL], 5);
        assert_eq!(s.cop, Some(3.6));
        assert_eq!(s.outside_temp.unwrap().avg, 6.0);
        assert_eq!(s.backup_heater, None);
    }

    #[test]
    fn electricity_by_mode() {
        let mut db = Db::open_in_memory().unwrap();
        let catalog = Catalog::load().unwrap();
        let mode = db.series_id("hg1", "mode").unwrap();
        let counter = db.series_id("meter_outdoor", "energy").unwrap();
        let heat = db.series_id(derived::DEVICE, "heat_power_phx").unwrap();
        let heat_ext = db.series_id(derived::DEVICE, "heat_power_ext").unwrap();
        let compressor = db.series_id("outdoor", "status_compressor").unwrap();
        let (heating, defrost, hot_water, no_request) = (Some(1), Some(3), Some(4), Some(0));
        let bucket = |t, raw| Bucket {
            t,
            series: heat,
            acc: Acc::new(raw),
        };
        let pending = Pending {
            states: vec![
                (T0 - 60, mode, heating),
                // one run, through the defrost and the hot water
                (T0 - 60, compressor, Some(0)),
                (T0, compressor, Some(1)),
                (T0 + 2400, compressor, Some(0)),
                (T0 + 600, mode, defrost),
                (T0 + 900, mode, heating),
                (T0 + 1800, mode, hot_water),
                (T0 + 2400, mode, no_request),
                // thermagate stopped
                (T0 + 3000, mode, None),
            ],
            counters: [
                (0, 0),
                (600, 300),
                (900, 400),
                (1800, 700),
                (2400, 1000),
                (3000, 1020),
            ]
            .map(|(t, wh)| (T0 + t, counter, wh))
            .into(),
            samples: [
                vec![
                    bucket(T0, 6000),
                    bucket(T0 + 600, -1200),
                    bucket(T0 + 1800, 3000),
                    // standby, long after the run-on: mostly the sensors' offset
                    bucket(T0 + 5000, -3000),
                    // the external pair: in the run, and the loss in standby
                    Bucket {
                        series: heat_ext,
                        ..bucket(T0, 6000)
                    },
                    Bucket {
                        series: heat_ext,
                        ..bucket(T0 + 5000, -3000)
                    },
                ],
                vec![],
                vec![],
            ],
            ..Default::default()
        };
        db.flush(&pending, T0).unwrap();
        // still in RAM: 20 Wh across the time thermagate didn't run
        let mut buffer = Buffer::default();
        buffer.counter(counter, T0 + 3600, 1040);

        let meters = [toml::from_str(
            r#"
            id = "outdoor"
            measures = ["outdoor_unit"]
            energy = { topic = "meter/energy", unit = "Wh" }
            "#,
        )
        .unwrap()];
        let ctx = Ctx {
            conn: db.conn(),
            buffer: &buffer,
            catalog: &catalog,
            retention: [14 * 86400, 365 * 86400, i64::MAX],
            meters: &meters,
            now: T0 + 86400,
        };
        let summary = ctx.summary(T0, T0 + 86400).unwrap();
        // 3 kW for a minute outside the run
        assert_eq!(summary.standby_loss, Some(0.05));
        let e = summary.electricity.unwrap();
        assert_eq!(e.parts, [Part::OutdoorUnit]);
        assert_eq!(e.missing, [Part::IndoorUnit, Part::BackupHeater]);
        assert_eq!(e.total, Some(1.04));
        assert_eq!(
            e.by_mode,
            ByMode {
                heating: 0.6,
                hot_water: 0.3,
                cooling: 0.0,
                defrost: 0.1,
                standby: 0.02,
                unknown: 0.02,
            }
        );
        assert_eq!(e.heat.heat, Some(0.13));
        assert_eq!(e.heat.heat_by_mode.defrost, -0.02);
        assert_eq!(e.heat.heat_by_mode.standby, 0.0);
        assert_eq!(e.heat.cop, Some(0.13));
        let ext = e.ext.unwrap();
        assert_eq!((ext.heat, ext.heat_by_mode.standby), (Some(0.1), 0.0));
        // the defrost counts toward the heating it interrupted
        assert_eq!(
            e.heat.cop_by_mode,
            CopByMode {
                heating: Some(0.11),
                hot_water: None,
                cooling: None,
            }
        );
        // without meters there is no block
        let ctx = Ctx { meters: &[], ..ctx };
        assert!(ctx.summary(T0, T0 + 86400).unwrap().electricity.is_none());
    }

    #[test]
    fn compressor_runs_with_cop() {
        let mut db = Db::open_in_memory().unwrap();
        let catalog = Catalog::load().unwrap();
        let compressor = db.series_id("outdoor", "status_compressor").unwrap();
        let mode = db.series_id("hg1", "mode").unwrap();
        let heat = db.series_id(derived::DEVICE, "heat_power_phx").unwrap();
        let power = db.series_id("meter_outdoor", "power").unwrap();
        let heat_ext = db.series_id(derived::DEVICE, "heat_power_ext").unwrap();
        let (heating, defrost) = (Some(1), Some(3));
        let factor = 10f64.powi(derived::by_name("heat_power_phx").unwrap().scale as i32);
        let minute = |series, t: i64, value: f64| Bucket {
            t,
            series,
            acc: Acc::new(value.round() as i64),
        };
        let mut samples = Vec::new();
        for m in 0..12 {
            let t = T0 + m * 60;
            // 3 kW while it runs, 1 kW in the run-on
            samples.push(minute(heat, t, if m < 10 { 3.0 } else { 1.0 } * factor));
            samples.push(minute(power, t, if m < 10 { 1000.0 } else { 30.0 }));
            // the external pair: 4 kW, then 1 kW
            samples.push(minute(heat_ext, t, if m < 10 { 4.0 } else { 1.0 } * factor));
        }
        samples.push(minute(heat, T0 + 720, 0.0));
        samples.push(minute(heat_ext, T0 + 720, 0.0));
        let pending = Pending {
            states: vec![
                (T0 - 60, compressor, Some(0)),
                (T0 - 60, mode, heating),
                (T0, compressor, Some(1)),
                (T0 + 300, mode, defrost),
                (T0 + 360, mode, heating),
                (T0 + 600, compressor, Some(0)),
                // a second one, still running
                (T0 + 3600, compressor, Some(1)),
            ],
            samples: [samples, vec![], vec![]],
            ..Default::default()
        };
        db.flush(&pending, T0).unwrap();
        let buffer = Buffer::default();
        let meters = [toml::from_str(
            r#"
            id = "outdoor"
            measures = ["outdoor_unit"]
            power = { topic = "meter/power", unit = "W" }
            "#,
        )
        .unwrap()];
        let ctx = Ctx {
            conn: db.conn(),
            buffer: &buffer,
            catalog: &catalog,
            retention: [14 * 86400, 365 * 86400, i64::MAX],
            meters: &meters,
            now: T0 + 3700,
        };
        let cycles = ctx.cycles(T0 - 3600, T0 + 3700).unwrap();
        assert_eq!(cycles.len(), 2);
        // a defrost without a stop: a part of its own all the same
        let shape: Vec<_> = cycles[0]
            .runs
            .iter()
            .map(|r| {
                (
                    r.start - T0,
                    r.stop.map(|t| t - T0),
                    r.end.map(|t| t - T0),
                    r.mode.as_deref(),
                    r.defrosts,
                )
            })
            .collect();
        assert_eq!(
            shape,
            [
                (0, Some(300), Some(300), Some("Heating"), 0),
                (300, Some(360), Some(360), Some("Defrost"), 1),
                (360, Some(600), Some(720), Some("Heating"), 0),
            ]
        );
        assert_eq!(
            cycles[0].total,
            Run {
                start: T0,
                stop: Some(T0 + 600),
                // the heat fell to 0
                end: Some(T0 + 720),
                mode: Some("Heating".into()),
                defrosts: 1,
                heat: Some(0.533),
                heat_ext: Some(0.7),
                electricity: Some(0.168),
                cop: Some(3.18),
                cop_ext: Some(4.17),
            }
        );
        let running = &cycles[1].total;
        assert_eq!(running.start, T0 + 3600);
        assert_eq!((running.stop, running.end, running.cop), (None, None, None));
    }

    #[test]
    fn cycles_through_defrost_stops() {
        let mut db = Db::open_in_memory().unwrap();
        let catalog = Catalog::load().unwrap();
        let compressor = db.series_id("outdoor", "status_compressor").unwrap();
        let mode = db.series_id("hg1", "mode").unwrap();
        let heat = db.series_id(derived::DEVICE, "heat_power_phx").unwrap();
        let power = db.series_id("meter_outdoor", "power").unwrap();
        let (heating, defrost) = (Some(1), Some(3));
        let factor = 10f64.powi(derived::by_name("heat_power_phx").unwrap().scale as i32);
        let minute = |series, t: i64, value: f64| Bucket {
            t,
            series,
            acc: Acc::new(value.round() as i64),
        };
        let mut samples = Vec::new();
        for m in 0..45 {
            let t = T0 + m * 60;
            // heating, the defrost, the pause after it, heating again, done
            let kw = match m {
                0..10 => 3.0,
                10..15 => -6.0,
                15..20 => -1.0,
                20..30 => 2.0,
                _ => 0.0,
            };
            samples.push(minute(heat, t, kw * factor));
            samples.push(minute(
                power,
                t,
                if (15..20).contains(&m) { 30.0 } else { 1000.0 },
            ));
        }
        let pending = Pending {
            states: vec![
                (T0 - 60, compressor, Some(0)),
                (T0 - 60, mode, heating),
                (T0, compressor, Some(1)),
                // it stops, then defrosts
                (T0 + 600, compressor, Some(0)),
                (T0 + 605, mode, defrost),
                (T0 + 610, compressor, Some(1)),
                // stops at the end of the defrost, pauses
                (T0 + 850, compressor, Some(0)),
                (T0 + 855, mode, heating),
                (T0 + 1200, compressor, Some(1)),
                (T0 + 1800, compressor, Some(0)),
                // soon again, without a defrost: a cycle of its own
                (T0 + 2000, compressor, Some(1)),
                (T0 + 2300, compressor, Some(0)),
            ],
            samples: [samples, vec![], vec![]],
            ..Default::default()
        };
        db.flush(&pending, T0).unwrap();
        let buffer = Buffer::default();
        let meters = [toml::from_str(
            r#"
            id = "outdoor"
            measures = ["outdoor_unit"]
            power = { topic = "meter/power", unit = "W" }
            "#,
        )
        .unwrap()];
        let ctx = Ctx {
            conn: db.conn(),
            buffer: &buffer,
            catalog: &catalog,
            retention: [14 * 86400, 365 * 86400, i64::MAX],
            meters: &meters,
            now: T0 + 3600,
        };
        let cycles = ctx.cycles(T0 - 3600, T0 + 3600).unwrap();
        assert_eq!(cycles.len(), 2);
        let runs = &cycles[0].runs;
        let shape: Vec<_> = runs
            .iter()
            .map(|r| {
                (
                    r.start - T0,
                    r.stop.map(|t| t - T0),
                    r.end.map(|t| t - T0),
                    r.mode.as_deref(),
                    r.defrosts,
                )
            })
            .collect();
        assert_eq!(
            shape,
            [
                // the defrost from the stop before it through the pause
                (0, Some(600), Some(600), Some("Heating"), 0),
                (600, Some(1200), Some(1200), Some("Defrost"), 1),
                // the heat fell to 0
                (1200, Some(1800), Some(1800), Some("Heating"), 0),
            ]
        );
        let total = &cycles[0].total;
        assert_eq!(
            (
                total.start - T0,
                total.stop.map(|t| t - T0),
                total.end.map(|t| t - T0)
            ),
            (0, Some(1800), Some(1800))
        );
        assert_eq!(
            (total.mode.as_deref(), total.defrosts),
            (Some("Heating"), 1)
        );
        // a window from within the first cycle: it is kept, the start before
        let late = ctx.cycles(T0 + 1000, T0 + 3600).unwrap();
        assert_eq!(
            late.iter().map(|c| c.total.start - T0).collect::<Vec<_>>(),
            [0, 2000]
        );
        // a window after the first cycle's end: not kept
        let after = ctx.cycles(T0 + 1900, T0 + 3600).unwrap();
        assert_eq!(
            after.iter().map(|c| c.total.start - T0).collect::<Vec<_>>(),
            [2000]
        );
        // the defrost's heat counts against the cycle
        let parts: f64 = runs.iter().map(|r| r.heat.unwrap()).sum();
        assert!((total.heat.unwrap() - parts).abs() < 0.002, "{total:?}");
        assert!(runs[1].heat.unwrap() < 0.0);
        assert!(total.cop.unwrap() < runs[0].cop.unwrap());
        assert_eq!(cycles[1].runs.len(), 1);
        assert_eq!(cycles[1].total.start, T0 + 2000);
    }

    #[test]
    fn standby_periods() {
        let mut db = Db::open_in_memory().unwrap();
        let catalog = Catalog::load().unwrap();
        let compressor = db.series_id("outdoor", "status_compressor").unwrap();
        let raw = |series: i64, param: &str, value: f64, t: i64| {
            let factor = if param == "delta_t_ext" {
                100.0
            } else if param == "heat_power_ext" {
                1000.0
            } else {
                10f64.powi(scale(catalog.param_by_name(param).unwrap()) as i32)
            };
            Bucket {
                t,
                series,
                acc: Acc::new((value * factor).round() as i64),
            }
        };
        let [flow, feed, return_, buh] = [
            "volume_flow",
            "feed_temp_phx",
            "return_flow_temp",
            "buh_current_output",
        ]
        .map(|p| db.series_id("hg1", p).unwrap());
        let ext = db.series_id(derived::DEVICE, "delta_t_ext").unwrap();
        let ext_heat = db.series_id(derived::DEVICE, "heat_power_ext").unwrap();
        let mut samples = Vec::new();
        // stopped at T0: the run-on lasts until T0 + 900 at the latest
        for m in 0..60 {
            let t = T0 + m * 60;
            let pump = if m == 40 { 0.0 } else { 1960.0 };
            samples.push(raw(flow, "volume_flow", pump, t));
            samples.push(raw(feed, "feed_temp_phx", 30.3, t));
            samples.push(raw(return_, "return_flow_temp", 31.5, t));
            samples.push(raw(ext, "delta_t_ext", -0.1, t));
            samples.push(raw(ext_heat, "heat_power_ext", -0.228, t));
            samples.push(raw(
                buh,
                "buh_current_output",
                if m >= 55 { 3.0 } else { 0.0 },
                t,
            ));
        }
        let pending = Pending {
            states: vec![(T0 - 1800, compressor, Some(1)), (T0, compressor, Some(0))],
            samples: [samples, vec![], vec![]],
            ..Default::default()
        };
        db.flush(&pending, T0).unwrap();
        let buffer = Buffer::default();
        let ctx = Ctx {
            conn: db.conn(),
            buffer: &buffer,
            catalog: &catalog,
            retention: [14 * 86400, 365 * 86400, i64::MAX],
            meters: &[],
            now: T0 + 3600,
        };
        let periods = ctx.standby(T0 - 3600, T0 + 3600).unwrap();
        // 15..40 min, then 41..55 min: the pump stopped at 40, the backup
        // heater heats from 55
        assert_eq!(
            periods,
            vec![
                StandbyPeriod {
                    from: T0 + 900,
                    to: T0 + 2400,
                    flow: 1960.0,
                    delta_t: Some(-1.2),
                    delta_t_ext: Some(-0.1),
                    loss_ext: Some(0.228),
                },
                StandbyPeriod {
                    from: T0 + 2460,
                    to: T0 + 3300,
                    flow: 1960.0,
                    delta_t: Some(-1.2),
                    delta_t_ext: Some(-0.1),
                    loss_ext: Some(0.228),
                },
            ]
        );
    }

    #[test]
    fn tiers() {
        let db = Db::open_in_memory().unwrap();
        let catalog = Catalog::load().unwrap();
        let buffer = Buffer::default();
        let ctx = Ctx {
            conn: db.conn(),
            buffer: &buffer,
            catalog: &catalog,
            retention: [14 * 86400, 365 * 86400, i64::MAX],
            meters: &[],
            now: T0,
        };
        assert_eq!(ctx.tier(T0 - 86400, T0), 0);
        assert_eq!(ctx.tier(T0 - 7 * 86400, T0), 1);
        assert_eq!(ctx.tier(T0 - 30 * 86400, T0), 2);
        // 1 m buckets are gone after 14 days
        assert_eq!(ctx.tier(T0 - 20 * 86400, T0 - 20 * 86400 + 3600), 1);
    }
}
