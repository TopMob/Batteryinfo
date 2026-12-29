pub mod queries;
use crate::{
    analytics::{self, Session},
    domain::{Reading, State},
    monitoring::Update,
};
use chrono::{DateTime, Duration, FixedOffset};

#[derive(Default)]
pub struct Dashboard {
    pub demo: bool,
    pub latest: Reading,
    pub rows: Vec<Reading>,
    pub sessions: Vec<Session>,
    recent: analytics::Recent,
    pub wear: analytics::health::Wear,
    pub history_error: Option<String>,
    pub eta: Option<f64>,
    pub quality: analytics::adaptive::Quality,
    pub error: Option<String>,
    pub ready: bool,
}
impl Dashboard {
    fn rebuild(&mut self) {
        self.recent = analytics::Recent::default();
        self.wear = Default::default();
        for r in &self.rows {
            self.recent.push(r);
            self.wear.record(r);
        }
        self.wear.refresh();
        self.sessions.clear();
        if let Some(first) = self.rows.first() {
            self.recent.overview(first, &mut self.sessions);
        }
    }
    pub fn apply(&mut self, update: Update) {
        match update {
            Update::History(rows) => {
                self.rows = rows;
                self.history_error = None;
                self.rebuild();
            }
            Update::Poll {
                reading,
                saved,
                eta,
            } => {
                if saved {
                    self.error = None;
                    let start = reading.time - Duration::days(7);
                    let rollback = self.rows.last().is_some_and(|p| p.time > reading.time);
                    if rollback {
                        self.rows
                            .retain(|p| p.time >= start && p.time <= reading.time);
                        self.rebuild();
                    } else {
                        let expired = self.rows.partition_point(|p| p.time < start);
                        self.rows.drain(..expired);
                        if self.rows.is_empty() {
                            self.recent = Default::default();
                        }
                    }
                    self.recent.push(&reading);
                    self.wear.record(&reading);
                    self.wear.refresh();
                    self.rows.push(reading.clone());
                    self.recent.overview(&self.rows[0], &mut self.sessions);
                }
                self.quality = eta.quality;
                self.eta = if matches!(
                    self.quality,
                    analytics::adaptive::Quality::Stalled | analytics::adaptive::Quality::Starting
                ) {
                    None
                } else {
                    eta.seconds.or_else(|| self.recent.estimate(&reading, None))
                };
                self.latest = reading;
                self.ready = true;
            }
            Update::Cleared(Ok(())) => *self = Self::default(),
            Update::Cleared(Err(_)) => {}
            Update::HistoryFailed(msg) => self.history_error = Some(msg),
            Update::Failed(msg) => self.error = Some(msg),
        }
    }
    pub fn now(&self) -> DateTime<FixedOffset> {
        if self.demo {
            self.latest.time + Duration::milliseconds(600)
        } else {
            self.latest.time
        }
    }
    pub fn demo() -> Self {
        let now = DateTime::parse_from_rfc3339("2026-12-28T09:15:18+03:00").unwrap();
        let rows: Vec<_> = (0..240)
            .filter(|i| !(116..130).contains(i))
            .map(|i| {
                let p = match i {
                    0..=110 => 95 - i / 2,
                    111..=160 => 40 + i - 110,
                    161..=205 => 90 - (i - 160),
                    _ => 45 + i - 205,
                };
                let charge = i > 205 || (111..=160).contains(&i);
                Reading {
                    time: now - Duration::minutes(i64::from(239 - i)),
                    state: if charge {
                        State::Charging
                    } else {
                        State::Discharging
                    },
                    percent: Some(p),
                    remaining_mwh: Some(516 * p),
                    full_mwh: Some(51600),
                    design_mwh: Some(55000),
                    rate_mw: Some(if charge { 17400 } else { -12400 }),
                    voltage_mv: Some(11730),
                    device: Some("Test Battery".into()),
                    manufacturer: Some("Example".into()),
                    chemistry: Some("LION".into()),
                    cycles: Some(56),
                    temperature_c: Some(31.8),
                    online: Some(charge),
                    ..Default::default()
                }
            })
            .collect();
        let mut latest = rows.last().unwrap().clone();
        latest.rate_mw = Some(11800);
        let eta = analytics::adaptive::Predictor::default()
            .update(&latest, false)
            .seconds;
        let mut data = Self {
            demo: true,
            ready: true,
            rows,
            eta,
            latest,
            ..Default::default()
        };
        data.rebuild();
        data
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preview_does_not_change_history() {
        let mut d = Dashboard::demo();
        assert_eq!(d.rows.len(), 226);
        assert_eq!(
            (d.sessions[0].from, d.sessions[1].from),
            (Some(46), Some(89))
        );
        let mut r = d.latest.clone();
        r.percent = Some(80);
        d.apply(Update::Poll {
            reading: r,
            saved: false,
            eta: Default::default(),
        });
        assert_eq!(d.rows.last().unwrap().percent, Some(79));
        assert_eq!(d.latest.percent, Some(80));
    }

    #[test]
    fn rolling_sessions_match_full_history() {
        let mut d = Dashboard::default();
        let mut r = Reading::default();
        for i in 0..10400 {
            r.time += Duration::minutes(if i == 10300 { -10 } else { 1 });
            r.percent = Some(i % 101);
            r.remaining_mwh = Some(i % 101 * 400);
            r.break_before = i % 113 == 0;
            r.state = match i % 29 {
                0..=10 => State::Charging,
                11..=25 => State::Discharging,
                _ => State::Full,
            };
            d.apply(Update::Poll {
                reading: r.clone(),
                saved: true,
                eta: Default::default(),
            });
            if !(100..10079).contains(&i) {
                let all = analytics::sessions(&d.rows);
                assert_eq!(d.sessions, &all[..all.len().min(2)], "row {i}");
            }
        }
        let rows = d.rows.clone();
        d.apply(Update::History(rows));
        assert_eq!(d.sessions, &analytics::sessions(&d.rows)[..2]);
    }
    #[test]
    fn week_boundary_truncates_long_active_session() {
        let mut d = Dashboard::default();
        let mut r = Reading {
            state: State::Charging,
            ..Default::default()
        };
        for i in 0..10085 {
            r.time += Duration::minutes(1);
            r.percent = Some(i % 100);
            d.apply(Update::Poll {
                reading: r.clone(),
                saved: true,
                eta: Default::default(),
            });
        }
        assert_eq!(d.sessions, analytics::sessions(&d.rows));
    }
}
