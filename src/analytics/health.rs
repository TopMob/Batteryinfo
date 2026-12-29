use crate::domain::{Reading, State};
use chrono::{DateTime, FixedOffset, NaiveDate};
use std::collections::BTreeMap;

pub type Moment = DateTime<FixedOffset>;
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub value: i32,
    pub time: Moment,
}
#[derive(Default, Clone, Debug, PartialEq)]
pub struct Records(pub [[Option<Point>; 2]; 3]);
impl Records {
    pub fn add(&mut self, r: &Reading) {
        if r.state == State::NoBattery {
            return;
        }
        let values = [
            r.percent.filter(|p| (0..=100).contains(p)),
            r.remaining_mwh.filter(|v| *v >= 0),
            r.full_mwh.filter(|v| *v > 0),
        ];
        for (pair, value) in self.0.iter_mut().zip(values) {
            let Some(value) = value else { continue };
            for (i, p) in pair.iter_mut().enumerate() {
                if p.is_none_or(|old| {
                    if value == old.value {
                        r.time < old.time
                    } else if i == 0 {
                        value < old.value
                    } else {
                        value > old.value
                    }
                }) {
                    *p = Some(Point {
                        value,
                        time: r.time,
                    });
                }
            }
        }
    }
}
#[derive(Default, Clone, Debug, PartialEq)]
pub struct Health {
    pub records: Records,
    pub days: BTreeMap<NaiveDate, Point>,
}
impl Health {
    pub fn observe(&mut self, r: &Reading, current: &Reading) {
        if !current.same_pack(r) || r.state == State::NoBattery {
            return;
        }
        self.records.add(r);
        if let Some(value @ 1..) = r.full_mwh
            && self
                .days
                .get(&r.time.date_naive())
                .is_none_or(|old| r.time >= old.time)
        {
            self.days.insert(
                r.time.date_naive(),
                Point {
                    value,
                    time: r.time,
                },
            );
        }
    }
}
// One vote per observed hour, so a burst of events cannot bias wear.
#[derive(Default)]
pub struct Wear {
    pack: Option<Reading>,
    hours: BTreeMap<i64, i32>,
    value: Option<f64>,
}
impl Wear {
    pub fn record(&mut self, r: &Reading) {
        if r.state == State::NoBattery {
            return;
        }
        if self.pack.as_ref().is_none_or(|p| !p.same_pack(r)) {
            self.hours.clear();
            self.value = None;
            self.pack = Some(r.clone());
        }
        let hour = r.time.timestamp().div_euclid(3600);
        while self
            .hours
            .first_key_value()
            .is_some_and(|(&h, _)| h <= hour - 168)
        {
            self.hours.pop_first();
        }
        if let (Some(full @ 1..), Some(design @ 1..)) = (r.full_mwh, r.design_mwh)
            && f64::from(full) <= 1.5 * f64::from(design)
        {
            self.hours.insert(hour, full);
        }
    }
    pub fn refresh(&mut self) {
        self.value = None;
        if self.hours.len() < 3 {
            return;
        }
        let Some(design @ 1..) = self.pack.as_ref().and_then(|r| r.design_mwh) else {
            return;
        };
        let mut points: Vec<_> = self.hours.values().copied().collect();
        points.sort_unstable();
        let n = points.len();
        self.value = Some(
            50. * (f64::from(points[n / 2]) + f64::from(points[(n - 1) / 2])) / f64::from(design),
        );
    }
    pub fn estimate(&self, r: &Reading) -> Option<f64> {
        if r.state == State::NoBattery || r.health().is_none() || !self.pack.as_ref()?.same_pack(r)
        {
            return None;
        }
        self.value
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn first_record_last_daily_and_separate_packs() {
        let a = Reading {
            percent: Some(0),
            remaining_mwh: Some(2),
            full_mwh: Some(51000),
            ..Default::default()
        };
        let mut b = a.clone();
        b.time += chrono::Duration::minutes(1);
        b.remaining_mwh = Some(0);
        b.full_mwh = Some(50000);
        let mut h = Health::default();
        h.observe(&a, &a);
        h.observe(&b, &a);
        b.device = Some("other".into());
        b.percent = Some(99);
        h.observe(&b, &a);
        assert_eq!(h.days.values().next().unwrap().value, 50000);
        assert_eq!(h.records.0[0][1].unwrap().time, a.time);
        assert_eq!(h.records.0[1][0].unwrap().time, b.time);
    }

    #[test]
    fn median_wear_preserves_original_and_ignores_event_bursts() {
        let mut wear = Wear::default();
        let mut r = Reading {
            full_mwh: Some(45000),
            design_mwh: Some(50000),
            ..Default::default()
        };
        for _ in 0..3 {
            r.time += chrono::Duration::hours(1);
            wear.record(&r);
        }
        r.time += chrono::Duration::hours(1);
        r.full_mwh = Some(30000);
        for _ in 0..50 {
            wear.record(&r);
        }
        wear.refresh();
        assert_eq!(wear.estimate(&r), Some(90.));
        assert_eq!(r.health(), Some(60.));
        r.time += chrono::Duration::days(8);
        wear.record(&r);
        wear.refresh();
        assert_eq!(wear.estimate(&r), None);
    }
}
