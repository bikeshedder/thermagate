//! The write side of the database: setup, migrations and the statements of
//! the writer thread.

use std::{collections::HashMap, path::Path};

use rusqlite::{Connection, OptionalExtension, params};

use super::{
    Source,
    buffer::{Pending, State},
};

/// The schema, one script per version
const MIGRATIONS: &[&str] = &[include_str!("sql/001_init.sql")];

/// The sample tables, by tier
pub const SAMPLE_TABLES: [&str; 3] = ["samples_1m", "samples_5m", "samples_1h"];

/// Sets the pragmas every connection needs. Kept gentle on SD cards: WAL
/// without a sync per commit (the database stays consistent after a power
/// cut, the last commits may be lost), a WAL file that is reused rather than
/// truncated, no auto-vacuum.
pub fn configure(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA journal_size_limit = 8388608;
         PRAGMA temp_store = MEMORY;
         PRAGMA cache_size = -4096;
         PRAGMA busy_timeout = 5000;",
    )
}

pub struct Db {
    conn: Connection,
}

impl Db {
    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        Self::setup(Connection::open(path)?)
    }

    #[cfg(test)]
    pub fn open_in_memory() -> rusqlite::Result<Self> {
        Self::setup(Connection::open_in_memory()?)
    }

    fn setup(conn: Connection) -> rusqlite::Result<Self> {
        // only takes effect before the first table exists
        conn.execute_batch("PRAGMA page_size = 4096; PRAGMA auto_vacuum = NONE;")?;
        configure(&conn)?;
        let mut db = Self { conn };
        db.migrate()?;
        Ok(db)
    }

    fn migrate(&mut self) -> rusqlite::Result<()> {
        let version: i64 = self
            .conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))?;
        for (index, script) in MIGRATIONS.iter().enumerate().skip(version as usize) {
            let tx = self.conn.transaction()?;
            tx.execute_batch(script)?;
            tx.pragma_update(None, "user_version", index as i64 + 1)?;
            tx.commit()?;
        }
        Ok(())
    }

    #[cfg(test)]
    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    /// The ID of a series, created if new
    pub fn series_id(&self, device: &str, param: &str) -> rusqlite::Result<i64> {
        self.conn.execute(
            "INSERT OR IGNORE INTO series (device, param) VALUES (?1, ?2)",
            params![device, param],
        )?;
        self.conn.query_row(
            "SELECT id FROM series WHERE device = ?1 AND param = ?2",
            params![device, param],
            |row| row.get(0),
        )
    }

    /// Writes what waits in one transaction. A bucket that is in the
    /// database already (written partially at a shutdown) is merged.
    pub fn flush(&mut self, pending: &Pending, now: i64) -> rusqlite::Result<()> {
        let tx = self.conn.transaction()?;
        for (table, buckets) in SAMPLE_TABLES.iter().zip(&pending.samples) {
            let mut insert = tx.prepare_cached(&format!(
                "INSERT INTO {table} (t, series, n, min, max, sum) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT (t, series) DO UPDATE SET
                     n = {table}.n + excluded.n,
                     min = min({table}.min, excluded.min),
                     max = max({table}.max, excluded.max),
                     sum = {table}.sum + excluded.sum"
            ))?;
            for b in buckets {
                insert.execute(params![
                    b.t, b.series, b.acc.n, b.acc.min, b.acc.max, b.acc.sum
                ])?;
            }
        }
        {
            let mut insert = tx.prepare_cached(
                "INSERT OR REPLACE INTO states (t, series, raw) VALUES (?1, ?2, ?3)",
            )?;
            for (t, series, raw) in &pending.states {
                insert.execute(params![t, series, raw])?;
            }
            let mut insert = tx.prepare_cached(
                "INSERT OR REPLACE INTO counters (t, series, raw) VALUES (?1, ?2, ?3)",
            )?;
            for (t, series, raw) in &pending.counters {
                insert.execute(params![t, series, raw])?;
            }
            let mut insert = tx.prepare_cached(
                "INSERT INTO device_months (family, month, kwh) VALUES (?1, ?2, ?3)
                 ON CONFLICT (family, month) DO UPDATE SET kwh = excluded.kwh
                 WHERE kwh != excluded.kwh",
            )?;
            for (family, month, kwh) in &pending.months {
                insert.execute(params![family, month, kwh])?;
            }
            // a change written since is newer and stays
            let mut insert = tx.prepare_cached(
                "INSERT INTO settings_current (device, param_id, raw, t) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (device, param_id) DO UPDATE SET raw = excluded.raw, t = excluded.t
                 WHERE excluded.t > settings_current.t",
            )?;
            for (t, device, param, raw) in &pending.settings {
                insert.execute(params![device, param, raw, t])?;
            }
            tx.execute(
                "INSERT OR REPLACE INTO meta (key, value) VALUES ('last_flush', ?1)",
                [now],
            )?;
        }
        tx.commit()
    }

    /// When the last flush was, if any
    pub fn last_flush(&self) -> rusqlite::Result<Option<i64>> {
        self.conn
            .query_row(
                "SELECT value FROM meta WHERE key = 'last_flush'",
                [],
                |row| row.get(0),
            )
            .optional()
    }

    /// Marks every known state as unknown from `t` on: thermagate stopped
    /// watching, so a compressor that was on doesn't run on in the stats.
    pub fn close_states(&self, t: i64) -> rusqlite::Result<usize> {
        self.conn.execute(
            "INSERT OR IGNORE INTO states (t, series, raw)
             SELECT ?1, series, NULL FROM (
                 SELECT series, raw, max(t) AS last FROM states GROUP BY series
             ) WHERE raw IS NOT NULL AND last < ?1",
            [t],
        )
    }

    /// The last state of each series
    pub fn last_states(&self) -> rusqlite::Result<HashMap<i64, State>> {
        let mut stmt = self
            .conn
            .prepare("SELECT series, raw, max(t) FROM states GROUP BY series")?;
        stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect()
    }

    /// The last value of each counter
    pub fn last_counters(&self) -> rusqlite::Result<HashMap<i64, i64>> {
        let mut stmt = self
            .conn
            .prepare("SELECT series, raw, max(t) FROM counters GROUP BY series")?;
        stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect()
    }

    /// Deletes the 1 m buckets before `before_1m` and the 5 m buckets before
    /// `before_5m`. The hourly ones stay.
    pub fn retention(&self, before_1m: i64, before_5m: i64) -> rusqlite::Result<usize> {
        Ok(self
            .conn
            .execute("DELETE FROM samples_1m WHERE t < ?1", [before_1m])?
            + self
                .conn
                .execute("DELETE FROM samples_5m WHERE t < ?1", [before_5m])?)
    }

    /// The last known value of each setting: (device, param ID) → data
    pub fn settings(&self) -> rusqlite::Result<HashMap<(String, u16), u16>> {
        let mut stmt = self
            .conn
            .prepare("SELECT device, param_id, raw FROM settings_current")?;
        stmt.query_map([], |row| Ok(((row.get(0)?, row.get(1)?), row.get(2)?)))?
            .collect()
    }

    /// A setting changed from `old` to `new`: logged and kept as its
    /// current value, at once (changes are rare, and worth keeping).
    pub fn setting(
        &mut self,
        t: i64,
        device: &str,
        param: u16,
        old: u16,
        new: u16,
        source: Source,
    ) -> rusqlite::Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT OR REPLACE INTO settings_current (device, param_id, raw, t)
             VALUES (?1, ?2, ?3, ?4)",
            params![device, param, new, t],
        )?;
        tx.execute(
            "INSERT INTO settings_log (t, device, param_id, old_raw, new_raw, source)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![t, device, param, old, new, source as i64],
        )?;
        tx.commit()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::buffer::{Acc, Bucket};

    fn bucket(t: i64, n: i64, min: i64, max: i64, sum: i64) -> Bucket {
        Bucket {
            t,
            series: 1,
            acc: Acc { n, min, max, sum },
        }
    }

    #[test]
    fn migrates_once() {
        let db = Db::open_in_memory().unwrap();
        let version: i64 = db
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version, MIGRATIONS.len() as i64);
        let mut db = db;
        db.migrate().unwrap();
    }

    #[test]
    fn merges_partial_buckets() {
        let mut db = Db::open_in_memory().unwrap();
        let mut pending = Pending::default();
        pending.samples[0].push(bucket(60, 2, 10, 20, 30));
        db.flush(&pending, 100).unwrap();
        pending.samples[0] = vec![bucket(60, 1, 5, 5, 5)];
        db.flush(&pending, 200).unwrap();
        let row: (i64, i64, i64, i64) = db
            .conn
            .query_row("SELECT n, min, max, sum FROM samples_1m", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })
            .unwrap();
        assert_eq!(row, (3, 5, 20, 35));
        assert_eq!(db.last_flush().unwrap(), Some(200));
    }

    #[test]
    fn states_retention_settings() {
        let mut db = Db::open_in_memory().unwrap();
        let a = db.series_id("hg1", "mode").unwrap();
        let b = db.series_id("outdoor", "status_compressor").unwrap();
        assert_eq!(db.series_id("hg1", "mode").unwrap(), a);
        let pending = Pending {
            states: vec![(10, a, Some(1)), (20, a, Some(4)), (10, b, Some(0))],
            counters: vec![(10, 9, 100), (20, 9, 101)],
            samples: [
                vec![bucket(60, 1, 1, 1, 1), bucket(600, 1, 1, 1, 1)],
                vec![],
                vec![],
            ],
            ..Default::default()
        };
        db.flush(&pending, 30).unwrap();
        assert_eq!(db.last_states().unwrap()[&a], Some(4));
        assert_eq!(db.last_counters().unwrap()[&9], 101);

        assert_eq!(db.close_states(30).unwrap(), 2);
        assert_eq!(db.last_states().unwrap()[&a], None);
        assert_eq!(db.close_states(40).unwrap(), 0);

        assert_eq!(db.retention(600, 0).unwrap(), 1);

        // first seen at 1 (flushed later), changed at 2 (written at once)
        db.setting(2, "hc1", 0x28, 400, 410, Source::Web).unwrap();
        let pending = Pending {
            settings: vec![(1, "hc1".into(), 0x28, 400), (1, "hc1".into(), 0x29, 300)],
            ..Default::default()
        };
        db.flush(&pending, 3).unwrap();
        let settings = db.settings().unwrap();
        assert_eq!(settings[&("hc1".to_owned(), 0x28)], 410);
        assert_eq!(settings[&("hc1".to_owned(), 0x29)], 300);
        let logged: i64 = db
            .conn
            .query_row("SELECT count(*) FROM settings_log", [], |r| r.get(0))
            .unwrap();
        assert_eq!(logged, 1);
    }
}
