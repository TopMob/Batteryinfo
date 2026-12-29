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
impl Filter {
    pub fn fetch(self, db: &History, current: &Reading) -> rusqlite::Result<Details> {
        self.cached(db, current, &mut HealthCache::default())
    }
    fn cached(
        self,
        db: &History,
        current: &Reading,
        cache: &mut HealthCache,
    ) -> rusqlite::Result<Details> {
        let mut d = Details::default();
        match self.page {
            Page::Sessions => {
                let from = [1, 7, 30]
                    .get(self.period)
                    .map(|&days| current.time - Duration::days(days));
                let mut acc = Sessions::default();
                db.visit::<rusqlite::Error>(from, Some(current.time), |r| {
                    acc.push(&r, 0);
                    Ok(())
                })?;
                let mut list = acc.finish();
                for s in &list {
                    let t = &mut d.totals[s.charging as usize];
                    let ms = (s.end - s.start).num_milliseconds();
                    t.0 += ms;
                    t.1 = t.1.max(ms);
                }
                list.retain(|s| self.mode == 0 || self.mode == 1 + s.charging as usize);
                d.count = list.len();
                let offset = self.index.min(d.count.saturating_sub(1) / SIZE) * SIZE;
                d.sessions = list.into_iter().skip(offset).take(SIZE).collect();
            }
            Page::Health => d.health = cache.update(db, current)?,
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
            let mut cache = HealthCache::default();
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
}
