use crate::domain::{Reading, State};
use chrono::{DateTime, Datelike, FixedOffset, Utc};
use rusqlite::{Connection, OptionalExtension, Result, params};
use std::path::Path;
const UNIX_EPOCH_TICKS: i64 = 621355968000000000;
fn ticks(t: DateTime<FixedOffset>) -> i64 {
    UNIX_EPOCH_TICKS + t.timestamp() * 10_000_000 + i64::from(t.timestamp_subsec_nanos() / 100)
}
fn timestamp(ticks: i64, offset: i32) -> Option<DateTime<FixedOffset>> {
    let t = ticks.checked_sub(UNIX_EPOCH_TICKS)?;
    let utc = DateTime::<Utc>::from_timestamp(
        t.div_euclid(10_000_000),
        t.rem_euclid(10_000_000) as u32 * 100,
    )?;
    Some(utc.with_timezone(&FixedOffset::east_opt(offset.checked_mul(60)?)?))
}
pub struct History(Connection);
impl History {
    pub fn open(path: &Path) -> Result<Self> {
        Self::initialize(Connection::open(path)?)
    }
    fn initialize(mut db: Connection) -> Result<Self> {
        db.busy_timeout(std::time::Duration::from_secs(3))?;
        let version: i64 = db.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        if version > 1 {
            return Err(rusqlite::Error::InvalidQuery);
        }
        db.execute_batch("PRAGMA journal_mode=WAL;")?;
        let tx = db.transaction()?;
        if version == 0 {
            tx.execute_batch(
                "CREATE TABLE IF NOT EXISTS readings (
 id INTEGER PRIMARY KEY,
 utc_ticks INTEGER NOT NULL, offset_minutes INTEGER NOT NULL,
 local_day INTEGER NOT NULL, state TEXT NOT NULL, percent INTEGER,
 remaining_mwh INTEGER, full_mwh INTEGER, design_mwh INTEGER,
 rate_mw INTEGER, voltage_mv INTEGER, cycles INTEGER, temperature_c REAL,
 online INTEGER, device TEXT, manufacturer TEXT, chemistry TEXT,
 remaining_seconds INTEGER, critical INTEGER NOT NULL, break_before INTEGER NOT NULL,
 is_event INTEGER NOT NULL DEFAULT 0);
 CREATE INDEX IF NOT EXISTS by_time ON readings(utc_ticks);
 PRAGMA user_version=1;",
            )?;
        }
        let exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('readings') WHERE name='is_event')",
            [],
            |row| row.get(0),
        )?;
        if !exists {
            tx.execute_batch(
                "ALTER TABLE readings ADD COLUMN is_event INTEGER NOT NULL DEFAULT 0",
            )?;
        }
        tx.commit()?;
        // A missing performance index must never prevent recording.
        let _ = db.execute_batch(
            "CREATE INDEX IF NOT EXISTS log_day ON readings(local_day,utc_ticks DESC,id DESC)",
        );
        Ok(Self(db))
    }
    pub fn add(&self, r: &Reading) -> Result<()> {
        let t = r.time;
        let day = t.year() * 10000 + t.month() as i32 * 100 + t.day() as i32;
        self.0.execute(
            "INSERT INTO readings(utc_ticks,offset_minutes,local_day,state,percent,
 remaining_mwh,full_mwh,design_mwh,rate_mw,voltage_mv,cycles,temperature_c,online,
 device,manufacturer,chemistry,remaining_seconds,critical,break_before,is_event)
 VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
            params![
                ticks(t),
                t.offset().local_minus_utc() / 60,
                day,
                r.state.db(),
                r.percent,
                r.remaining_mwh,
                r.full_mwh,
                r.design_mwh,
                r.rate_mw,
                r.voltage_mv,
                r.cycles,
                r.temperature_c,
                r.online,
                r.device,
                r.manufacturer,
                r.chemistry,
                r.seconds,
                r.critical,
                r.break_before,
                r.event
            ],
        )?;
        Ok(())
    }
    pub fn week(&self, now: DateTime<FixedOffset>) -> Result<Vec<Reading>> {
        let mut rows = Vec::new();
        self.visit::<rusqlite::Error>(Some(now - chrono::Duration::days(7)), Some(now), |row| {
            rows.push(row);
            Ok(())
        })?;
        Ok(rows)
    }
    pub fn clear(&self) -> Result<()> {
        self.0.execute("DELETE FROM readings", [])?;
        Ok(())
    }
    pub fn reader() -> Result<Self> {
        let path = database().ok_or(rusqlite::Error::InvalidPath(Default::default()))?;
        Ok(Self(Connection::open_with_flags(
            path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )?))
    }
    pub fn visit<E: From<rusqlite::Error>>(
        &self,
        from: Option<DateTime<FixedOffset>>,
        through: Option<DateTime<FixedOffset>>,
        mut f: impl FnMut(Reading) -> std::result::Result<(), E>,
    ) -> std::result::Result<(), E> {
        let mut stmt = self.0.prepare(&format!(
            "{SELECT} FROM readings WHERE utc_ticks BETWEEN ? AND ? ORDER BY utc_ticks,id"
        ))?;
        let rows = stmt.query_map(
            [
                from.map_or(i64::MIN, ticks),
                through.map_or(i64::MAX, ticks),
            ],
            decode,
        )?;
        for row in rows {
            f(row?)?;
        }
        Ok(())
    }
    pub fn counts(
        &self,
        from: Option<DateTime<FixedOffset>>,
        through: Option<DateTime<FixedOffset>>,
    ) -> Result<Vec<(State, i64)>> {
        self.0.prepare("SELECT state, COUNT(*) FROM readings WHERE utc_ticks BETWEEN ? AND ? GROUP BY state")?
        .query_map([from.map_or(i64::MIN,ticks),through.map_or(i64::MAX,ticks)],|row|Ok((State::parse(&row.get::<_,String>(0)?),row.get(1)?)))?.collect()
    }
    // The watermark and rows must come from the same SQLite snapshot.
    pub fn session_window(
        &self,
        from: Option<DateTime<FixedOffset>>,
        through: DateTime<FixedOffset>,
        cursor: Option<(i64, DateTime<FixedOffset>)>,
        mut accept: impl FnMut(Option<Reading>),
    ) -> Result<(i64, Option<Reading>)> {
        let tx = self.0.unchecked_transaction()?;
        let end = ticks(through);
        let id: i64 = tx.query_row("SELECT COALESCE(MAX(id),0) FROM readings", [], |row| {
            row.get(0)
        })?;
        let lower = from.map_or(i64::MIN, ticks);
        let mut start = lower;
        let mut previous = i64::MIN;
        if let Some((last, at)) = cursor
            && last <= id
            && at <= through
            && ticks(at) >= lower
            && !tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM readings NOT INDEXED WHERE rowid>? AND utc_ticks<?)",
                params![last, ticks(at)],
                |r| r.get::<_, bool>(0),
            )?
        {
            start = ticks(at);
            previous = last;
        } else {
            accept(None);
        }
        {
            let sql = format!(
                "{SELECT} FROM readings WHERE utc_ticks BETWEEN ?1 AND ?2
                AND (utc_ticks>?1 OR id>?3) ORDER BY utc_ticks,id"
            );
            let mut statement = tx.prepare(&sql)?;
            for row in statement.query_map(params![start, end, previous], decode)? {
                accept(Some(row?));
            }
        }
        let first = if from.is_some() {
            let sql = format!(
                "{SELECT} FROM readings WHERE utc_ticks BETWEEN ? AND ?
                ORDER BY utc_ticks,id LIMIT 1"
            );
            tx.query_row(&sql, params![lower, end], decode).optional()?
        } else {
            None
        };
        tx.commit()?;
        Ok((id, first))
    }
    pub fn after_id(&self, id: i64, mut visit: impl FnMut(Reading)) -> Result<i64> {
        let sql = format!("{SELECT}, id FROM readings WHERE id > ? ORDER BY id");
        let mut stmt = self.0.prepare(&sql)?;
        let mut rows = stmt.query([id])?;
        let mut last = id;
        while let Some(row) = rows.next()? {
            last = row.get(19)?;
            visit(decode(row)?);
        }
        Ok(last)
    }
    pub fn page(
        &self,
        day: Option<chrono::NaiveDate>,
        index: usize,
        size: usize,
    ) -> Result<(usize, Vec<Reading>)> {
        let tx = self.0.unchecked_transaction()?;
        let day = day.map(|d| d.year() * 10000 + d.month() as i32 * 100 + d.day() as i32);
        let clause = if day.is_some() {
            " WHERE local_day=?1"
        } else {
            ""
        };
        let count = tx.query_row(
            &format!("SELECT COUNT(*) FROM readings{clause}"),
            rusqlite::params_from_iter(day),
            |r| r.get::<_, i64>(0),
        )? as usize;
        let offset = index.min(count.saturating_sub(1) / size) * size;
        let sql = format!(
            "{SELECT} FROM readings{clause} ORDER BY utc_ticks DESC,id DESC LIMIT ? OFFSET ?"
        );
        let args = day
            .map(i64::from)
            .into_iter()
            .chain([size as i64, offset as i64]);
        let rows = tx
            .prepare(&sql)?
            .query_map(rusqlite::params_from_iter(args), decode)?
            .collect::<Result<_>>()?;
        tx.commit()?;
        Ok((count, rows))
    }
}
pub fn database() -> Option<std::path::PathBuf> {
    Some(
        std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
            .join("VoltBattery")
            .join("history.sqlite3"),
    )
}
const SELECT: &str = "SELECT utc_ticks,offset_minutes,state,percent,remaining_mwh,
 full_mwh,design_mwh,rate_mw,voltage_mv,cycles,temperature_c,online,device,manufacturer,
 chemistry,remaining_seconds,critical,break_before,is_event";
fn decode(r: &rusqlite::Row<'_>) -> Result<Reading> {
    Ok(Reading {
        time: timestamp(r.get(0)?, r.get(1)?).ok_or(rusqlite::Error::InvalidQuery)?,
        state: State::parse(&r.get::<_, String>(2)?),
        percent: r.get(3)?,
        remaining_mwh: r.get(4)?,
        full_mwh: r.get(5)?,
        design_mwh: r.get(6)?,
        rate_mw: r.get(7)?,
        voltage_mv: r.get(8)?,
        cycles: r.get(9)?,
        temperature_c: r.get(10)?,
        online: r.get(11)?,
        device: r.get(12)?,
        manufacturer: r.get(13)?,
        chemistry: r.get(14)?,
        seconds: r.get(15)?,
        critical: r.get(16)?,
        break_before: r.get(17)?,
        event: r.get(18)?,
    })
}

#[cfg(test)]
impl History {
    pub(crate) fn test_sql(&self, sql: &str) {
        self.0.execute_batch(sql).unwrap();
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roundtrip() {
        let db = History::open(Path::new(":memory:")).unwrap();
        let r = Reading {
            time: DateTime::parse_from_rfc3339("2026-12-28T23:59:41.1234567+05:45").unwrap(),
            device: Some("Тест ⚡".into()),
            rate_mw: Some(-10123),
            state: State::Discharging,
            critical: true,
            break_before: true,
            event: true,
            online: Some(false),
            ..Default::default()
        };
        db.add(&r).unwrap();
        let mut next = r.clone();
        next.percent = Some(0);
        db.add(&next).unwrap();
        let rows = db.week(r.time).unwrap();
        assert_eq!(rows[0].time.offset(), r.time.offset());
        assert_eq!(rows, [r.clone(), next]);
        assert!(
            db.week(r.time + chrono::Duration::days(8))
                .unwrap()
                .is_empty()
        );
    }
    #[test]
    fn csharp_fixture() {
        let db = History(Connection::open_in_memory().unwrap());
        db.0.execute_batch(include_str!("volt11.sql")).unwrap();
        let now = DateTime::parse_from_rfc3339("2026-12-29T00:00:00+03:00").unwrap();
        let rows = db.week(now).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].device.as_deref(), Some("Совместимость"));
        assert_eq!(rows[0].time.timestamp_subsec_nanos(), 12300);
        db.add(&Reading {
            time: now,
            state: State::Charging,
            rate_mw: Some(7654),
            event: true,
            ..rows[0].clone()
        })
        .unwrap();

        let (count, page) = db.page(None, 0, 30).unwrap();
        assert_eq!(count, 2);
        assert!(page[0].event);
        assert_eq!(db.page(Some(now.date_naive()), 0, 30).unwrap().0, 1);
        db.clear().unwrap();
        assert_eq!(db.page(None, 0, 30).unwrap().0, 0);
    }

    #[test]
    fn indexed_day_includes_missing_capacity_and_stable_order() {
        let db = History::open(Path::new(":memory:")).unwrap();
        let mut r = Reading::default();
        for n in 0..65 {
            r.percent = Some(n);
            db.add(&r).unwrap();
        }
        let day = r.time.date_naive();
        r.time += chrono::Duration::days(1);
        db.add(&r).unwrap();
        let (n, rows) = db.page(Some(day), 1, 30).unwrap();
        assert_eq!((n, rows[0].percent), (65, Some(34)));
        assert_eq!(db.page(Some(day), 99, 30).unwrap().1.len(), 5);
        let plan:String=db.0.query_row("EXPLAIN QUERY PLAN SELECT * FROM readings WHERE local_day=? ORDER BY utc_ticks DESC,id DESC LIMIT 30",[19700101],|r|r.get(3)).unwrap();
        assert!(plan.contains("log_day"), "{plan}");
    }

    #[test]
    fn migrate_legacy_missing_event_preserves_data() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(include_str!("volt11.sql")).unwrap();
        conn.execute_batch("ALTER TABLE readings DROP COLUMN is_event")
            .unwrap();
        let db = History::initialize(conn).unwrap();
        let (count, rows) = db.page(None, 0, 30).unwrap();
        assert_eq!(count, 1);
        assert!(!rows[0].event);
        assert_eq!(rows[0].percent, Some(74));
        let mut r = rows[0].clone();
        r.event = true;
        r.full_mwh = None;
        db.add(&r).unwrap();
        let (count, rows) = db.page(Some(r.time.date_naive()), 0, 30).unwrap();
        assert_eq!(count, 2);
        assert_eq!(rows[0], r);
    }
}
