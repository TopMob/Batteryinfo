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
}
