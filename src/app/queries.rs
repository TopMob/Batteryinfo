use crate::{
    analytics::{Session, Sessions, health::Health},
    domain::Reading,
    storage::History,
};
use chrono::{Duration, NaiveDate};
use std::sync::mpsc::{self, Receiver, Sender};
pub const SIZE: usize = 30;
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Overview,
    Sessions,
    Health,
    Log,
    Settings,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Filter {
    pub page: Page,
    pub period: usize,
    pub mode: usize,
    pub index: usize,
    pub day: Option<NaiveDate>,
}
impl Default for Filter {
    fn default() -> Self {
        Self {
            page: Page::Overview,
            period: 1,
            mode: 0,
            index: 0,
            day: None,
        }
    }
}
#[derive(Default)]
pub struct Details {
    pub sessions: Vec<Session>,
    pub spent_mwh: Option<i64>,
    pub mean_mw: Option<f64>,
    pub estimated: bool,
    pub totals: [(i64, i64); 2],
    pub health: Health,
    pub log: Vec<Reading>,
    pub count: usize,
}
// One cache per query worker. Clear replaces the worker before SQLite reuses ids.
#[derive(Default)]
struct HealthCache {
    pack: Option<Reading>,
    last_id: i64,
    health: Health,
}
impl HealthCache {
    fn update(&mut self, db: &History, current: &Reading) -> rusqlite::Result<Health> {
        if self.pack.as_ref().is_none_or(|r| !r.same_pack(current)) {
            self.pack = Some(current.clone());
            self.last_id = i64::MIN;
            self.health = Health::default();
        }
        let mut next = self.health.clone();
        self.last_id = db.after_id(self.last_id, |r| next.observe(&r, current))?;
        self.health = next;
        Ok(self.health.clone())
    }
}
#[derive(Default)]
struct QueryCache {
    health: HealthCache,
    windows: [SessionWindow; 4],
}
#[derive(Default)]
struct SessionWindow {
    cursor: Option<(i64, chrono::DateTime<chrono::FixedOffset>)>,
    sessions: Sessions,
}
impl SessionWindow {
    fn load(
        &mut self,
        db: &History,
        current: &Reading,
        filter: Filter,
        d: &mut Details,
    ) -> rusqlite::Result<()> {
        let from = [1, 7, 30]
            .get(filter.period)
            .map(|&days| current.time - Duration::days(days));
        // Taking the cursor also invalidates partial results on a read error.
        let (id, first) =
            db.session_window(from, current.time, self.cursor.take(), |row| match row {
                Some(r) => self.sessions.push(&r, 0),
                None => self.sessions = Sessions::default(),
            })?;
        if let Some(r) = &first {
            self.sessions.trim(r);
        } else if from.is_some() {
            self.sessions = Sessions::default();
        }
        self.cursor = Some((id, current.time));
        let include = |s: &Session| filter.mode == 0 || filter.mode == 1 + s.charging as usize;
        let mut energy = crate::analytics::energy::Consumption::default();
        for mut s in self.sessions.newest() {
            let t = &mut d.totals[s.charging as usize];
            let ms = (s.end - s.start).num_milliseconds();
            t.0 += ms;
            t.1 = t.1.max(ms);
            if !s.charging && ms > 0 {
                // Only the oldest session can cross the rolling window boundary.
                // Reintegrate that range only if the capacity counter is unusable.
                if first
                    .as_ref()
                    .is_some_and(|p| p.time == s.start && p.rate_mw.is_some())
                    && s.integral.unavailable()
                    && s.net_mwh().is_none_or(|v| v == 0.)
                {
                    let mut previous = None;
                    s.integral = Default::default();
                    db.visit::<rusqlite::Error>(Some(s.start), Some(s.end), |row| {
                        if let Some(ref p) = previous
                            && row.linked(p)
                        {
                            s.integral.add(p, &row, false);
                        }
                        previous = Some(row);
                        Ok(())
                    })?;
                }
                energy.observe(&s);
            }
            d.count += usize::from(include(&s));
        }
        if let Some((mwh, mw)) = energy.totals() {
            d.spent_mwh = Some(mwh.round() as i64);
            d.mean_mw = Some(mw);
            d.estimated = energy.estimated;
        }
        let offset = filter.index.min(d.count.saturating_sub(1) / SIZE) * SIZE;
        d.sessions = self
            .sessions
            .newest()
            .filter(include)
            .skip(offset)
            .take(SIZE)
            .collect();
        Ok(())
    }
}
impl Filter {
    pub fn fetch(self, db: &History, current: &Reading) -> rusqlite::Result<Details> {
        self.cached(db, current, &mut QueryCache::default())
    }
    fn cached(
        self,
        db: &History,
        current: &Reading,
        cache: &mut QueryCache,
    ) -> rusqlite::Result<Details> {
        let mut d = Details::default();
        match self.page {
            Page::Sessions => cache.windows[self.period.min(3)].load(db, current, self, &mut d)?,
            Page::Health => d.health = cache.health.update(db, current)?,
            Page::Log => (d.count, d.log) = db.page(self.day, self.index, SIZE)?,
            _ => {}
        }
        Ok(d)
    }
}
pub type Reply = (u64, Result<Details, String>);
pub struct Queries {
    pub send: Sender<(u64, Filter, Reading)>,
    pub results: Receiver<Reply>,
}
impl Queries {
    pub fn new(wake: impl Fn() + Send + 'static) -> Self {
        let (send, requests) = mpsc::channel::<(u64, Filter, Reading)>();
        let (tx, results) = mpsc::channel();
        std::thread::spawn(move || {
            let mut cache = QueryCache::default();
            while let Ok(first) = requests.recv() {
                let (id, filter, latest) = requests.try_iter().last().unwrap_or(first);
                let result = History::reader()
                    .and_then(|db| filter.cached(&db, &latest, &mut cache))
                    .map_err(|e| e.to_string());
                if tx.send((id, result)).is_err() {
                    break;
                }
                wake()
            }
        });
        Self { send, results }
    }
}
pub fn demo_db(rows: &[Reading]) -> History {
    let db = History::open(std::path::Path::new(":memory:")).unwrap();
    for row in rows {
        db.add(row).unwrap();
    }
    db
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wpf_demo() {
        let d = crate::app::Dashboard::demo();
        let db = demo_db(&d.rows);
        let mut f = Filter {
            page: Page::Sessions,
            ..Default::default()
        };
        let result = f.fetch(&db, &d.latest).unwrap();
        assert_eq!(result.count, 5);
        assert_eq!(
            result.totals,
            [(154 * 60000, 110 * 60000), (67 * 60000, 33 * 60000)]
        );
        f.mode = 2;
        assert_eq!(f.fetch(&db, &d.latest).unwrap().count, 3);
        f.page = Page::Log;
        f.index = 7;
        let last = f.fetch(&db, &d.latest).unwrap();
        assert_eq!((last.count, last.log.len()), (226, 16));
        f.day = Some(d.latest.time.date_naive().pred_opt().unwrap());
        assert_eq!(f.fetch(&db, &d.latest).unwrap().count, 0);
    }

    #[test]
    fn cache_tracks_new_rows_clock_changes_and_pack_switches() {
        let mut r = Reading {
            percent: Some(71),
            full_mwh: Some(50000),
            ..Default::default()
        };
        r.time += Duration::hours(3);
        let db = demo_db(&[r.clone()]);
        let mut cache = HealthCache::default();
        let first = cache.update(&db, &r).unwrap();
        assert_eq!(cache.update(&db, &r).unwrap(), first);
        r.time -= Duration::hours(1);
        r.percent = Some(0);
        r.full_mwh = Some(45000);
        db.add(&r).unwrap();
        let next = cache.update(&db, &r).unwrap();
        assert_eq!(first.days, next.days);
        assert_eq!(next.records.0[0][0].unwrap().value, 0);
        r.device = Some("B".into());
        assert_eq!(cache.update(&db, &r).unwrap(), Health::default());
        db.add(&r).unwrap();
        assert_eq!(cache.update(&db, &r).unwrap().days.len(), 1);
        db.clear().unwrap();
        db.add(&r).unwrap();
        assert_eq!(
            HealthCache::default().update(&db, &r).unwrap().days.len(),
            1
        );
    }

    #[test]
    fn session_windows_match_replay_after_paging_clock_changes_and_expiry() {
        let db = demo_db(&[]);
        let mut cache = QueryCache::default();
        let mut r = Reading::default();
        for i in 0..=1600 {
            r.time += Duration::minutes(match i {
                1540 => -10,
                1550 => 0,
                _ => 1,
            });
            r.state = match i % 15 {
                0..=7 => crate::domain::State::Discharging,
                8..=12 => crate::domain::State::Charging,
                _ => crate::domain::State::Full,
            };
            r.percent = Some(i % 90);
            r.break_before = i % 41 == 0;
            db.add(&r).unwrap();
            if i >= 1438 && (i < 1460 || i % 10 == 0) {
                for period in [0, 3] {
                    let filter = Filter {
                        page: Page::Sessions,
                        period,
                        mode: i as usize % 3,
                        index: if i % 2 == 0 { 0 } else { 99 },
                        ..Default::default()
                    };
                    let actual = filter.cached(&db, &r, &mut cache).unwrap();
                    let reference = filter.fetch(&db, &r).unwrap();
                    assert_eq!(actual.sessions, reference.sessions, "{i}");
                    assert_eq!(
                        (actual.count, actual.totals),
                        (reference.count, reference.totals)
                    );
                }
            }
        }
    }
    #[test]
    fn energy_requires_known_endpoints_and_excludes_sleep() {
        let mut r = Reading {
            state: crate::domain::State::Discharging,
            remaining_mwh: Some(40000),
            ..Default::default()
        };
        let db = demo_db(&[r.clone()]);
        let f = Filter {
            page: Page::Sessions,
            ..Default::default()
        };
        assert_eq!(f.fetch(&db, &r).unwrap().spent_mwh, None);
        for (dt, energy) in [(1, Some(39800)), (120, Some(37000)), (1, Some(36700))] {
            r.time += Duration::minutes(dt);
            r.remaining_mwh = energy;
            db.add(&r).unwrap();
        }
        assert_eq!(f.fetch(&db, &r).unwrap().spent_mwh, Some(500));
        r.time += Duration::minutes(1);
        r.remaining_mwh = None;
        db.add(&r).unwrap();
        assert_eq!(f.fetch(&db, &r).unwrap().spent_mwh, None);
    }

    #[test]
    fn clipped_energy_reintegrates_only_visible_minutes() {
        let mut r = Reading {
            state: crate::domain::State::Discharging,
            rate_mw: Some(-12000),
            ..Default::default()
        };
        let db = demo_db(&[]);
        let mut cache = QueryCache::default();
        let f = Filter {
            page: Page::Sessions,
            period: 0,
            ..Default::default()
        };
        for i in 0..=1442 {
            db.add(&r).unwrap();
            if i >= 1440 {
                let d = f.cached(&db, &r, &mut cache).unwrap();
                assert!(d.estimated);
                assert_eq!(d.spent_mwh, Some(288000));
                assert_eq!(d.mean_mw, Some(12000.));
                assert_eq!(d.spent_mwh, f.fetch(&db, &r).unwrap().spent_mwh);
            }
            r.time += Duration::minutes(1);
        }
    }
}
