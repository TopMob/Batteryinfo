use crate::domain::{Reading, State};
use chrono::{DateTime, FixedOffset};

#[derive(Default)]
pub struct Forecast {
    last: Option<Reading>,
    watts: bool,
    older: Option<f64>,
    previous: f64,
    average: f64,
    weight: f64,
}
impl Forecast {
    pub fn update(&mut self, r: &Reading) -> Option<f64> {
        let valid = |s: f64| (s > 0. && s <= 604800.).then_some(s);
        let windows = r.seconds.and_then(|s| valid(s as f64));
        if !r.state.draining() {
            self.last = None;
            if r.state != State::Charging {
                return None;
            }
            let rate = r.rate_mw.filter(|n| *n > 0)?;
            return valid((r.full_mwh? as f64 - r.remaining_mwh? as f64) * 3600. / rate as f64);
        }
        let power = matches!((r.remaining_mwh, r.rate_mw), (Some(1..), Some(..=-1)));
        let value = if power {
            -(r.rate_mw? as f64)
        } else if let Some(s) = windows {
            s
        } else {
            self.last = None;
            return None;
        };
        let dt = self
            .last
            .as_ref()
            .filter(|last| r.linked(last) && r.online == last.online && self.watts == power)
            .map(|last| (r.time - last.time).num_microseconds().unwrap_or_default() as f64 / 1e6)
            .unwrap_or_default();
        if dt <= 0. {
            self.older = None;
            self.average = value;
            self.weight = 1. - (-15.0_f64 / 240.).exp();
        } else {
            let filtered = self
                .older
                .map(|a| value.clamp(a.min(self.previous), a.max(self.previous)))
                .unwrap_or((self.previous + value) / 2.);
            let decay = (-dt / 240.).exp();
            self.weight = self.weight * decay + 1. - decay;
            self.average += (filtered - self.average) * (1. - decay) / self.weight;
            self.older = Some(self.previous);
        }
        self.previous = value;
        self.watts = power;
        self.last = Some(r.clone());
        if power {
            valid(3600. * r.remaining_mwh? as f64 / self.average).or(windows)
        } else {
            valid(self.average)
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Session {
    pub charging: bool,
    pub start: DateTime<FixedOffset>,
    pub end: DateTime<FixedOffset>,
    pub from: Option<i32>,
    pub to: Option<i32>,
    pub start_mwh: Option<i32>,
    pub end_mwh: Option<i32>,
    pub battery: usize,
    pub active: bool,
    pub interrupted: bool,
}
pub mod health;
#[cfg(test)]
pub fn sessions(rows: &[Reading]) -> Vec<Session> {
    let mut acc = Sessions::default();
    for row in rows {
        acc.push(row, 0);
    }
    acc.finish()
}
#[derive(Default)]
pub struct Sessions {
    out: Vec<Session>,
    start: Option<Reading>,
    last: Option<Reading>,
    battery: usize,
}
impl Sessions {
    pub fn push(&mut self, r: &Reading, battery: usize) {
        let start = &mut self.start;
        let last = self.last.as_ref();
        let out = &mut self.out;
        if let (Some(a), Some(b)) = (start.as_ref(), last) {
            let interrupted = !r.linked(b) || matches!(r.state, State::Unknown | State::NoBattery);
            let charging = a.state == State::Charging;
            if interrupted
                || !(if charging {
                    r.state == State::Charging
                } else {
                    r.state.draining()
                })
            {
                let change = r
                    .remaining_mwh
                    .zip(b.remaining_mwh)
                    .or(r.percent.zip(b.percent));
                let end = if !interrupted
                    && change.is_some_and(|(x, y)| if charging { x >= y } else { x <= y })
                {
                    r
                } else {
                    b
                };
                out.push(Session {
                    charging,
                    start: a.time,
                    end: end.time,
                    from: a.percent,
                    to: end.percent,
                    battery: self.battery,
                    start_mwh: a.remaining_mwh,
                    end_mwh: end.remaining_mwh,
                    active: false,
                    interrupted,
                });
                *start = None;
            }
        }
        if (r.state.draining() || r.state == State::Charging) && start.is_none() {
            self.battery = battery;
            *start = Some(r.clone());
        }

        self.last = Some(r.clone());
    }
    fn active(&self) -> Option<Session> {
        let a = self.start.as_ref()?;
        let b = self.last.as_ref()?;
        Some(Session {
            charging: a.state == State::Charging,
            start: a.time,
            end: b.time,
            from: a.percent,
            to: b.percent,
            start_mwh: a.remaining_mwh,
            end_mwh: b.remaining_mwh,
            battery: self.battery,
            active: true,
            interrupted: false,
        })
    }
    pub fn finish(self) -> Vec<Session> {
        let active = self.active();
        let mut out = self.out;
        out.extend(active);
        out.reverse();
        out
    }
}
// Overview shows only the two newest sessions. The closing measurement
// can belong to the next session, so retain the last actual member separately.
#[derive(Default)]
pub struct Recent {
    acc: Sessions,
    closed: std::collections::VecDeque<(Session, DateTime<FixedOffset>)>,
}
impl Recent {
    pub fn push(&mut self, r: &Reading) {
        let last = self.acc.last.as_ref().map(|p| p.time);
        self.acc.push(r, 0);
        if let (Some(s), Some(t)) = (self.acc.out.pop(), last) {
            self.closed.push_front((s, t));
            self.closed.truncate(2);
        }
    }
    pub fn overview(&mut self, first: &Reading, output: &mut Vec<Session>) {
        self.closed.retain(|(_, t)| *t >= first.time);
        if self.acc.start.as_ref().is_some_and(|s| s.time < first.time) {
            self.acc.start = Some(first.clone());
        }
        output.clear();
        output.extend(
            self.acc
                .active()
                .into_iter()
                .chain(self.closed.iter().map(|(s, _)| *s))
                .take(2),
        );
        for s in output {
            if s.start < first.time {
                s.start = first.time;
                s.from = first.percent;
                s.start_mwh = first.remaining_mwh;
            }
        }
    }
}
pub fn trend(r: &Reading, s: &Session) -> Option<f64> {
    let current = r.percent?;
    let change = if s.charging {
        current - s.from?
    } else {
        s.from? - current
    };
    let elapsed = (r.time - s.start).num_seconds();
    if !s.active || change < 2 || elapsed < 180 || s.charging != (r.state == State::Charging) {
        return None;
    }
    let left = if s.charging { 100 - current } else { current };
    let seconds = elapsed as f64 * left as f64 / change as f64;
    (seconds > 0. && seconds <= 604800.).then_some(seconds)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn spike_then_pause() {
        let mut f = Forecast::default();
        let mut r = Reading {
            remaining_mwh: Some(40000),
            rate_mw: Some(-10000),
            state: State::Discharging,
            seconds: Some(500),
            ..Default::default()
        };
        assert_eq!(f.update(&r), Some(14400.));
        r.time += chrono::Duration::seconds(15);
        f.update(&r);
        r.rate_mw = Some(-40000);
        r.time += chrono::Duration::seconds(15);
        assert_eq!(f.update(&r), Some(14400.));
        r.time += chrono::Duration::seconds(91);
        assert_eq!(f.update(&r), Some(3600.));
    }
    #[test]
    fn boundaries() {
        let a = Reading {
            state: State::Discharging,
            percent: Some(90),
            ..Default::default()
        };
        let b = Reading {
            state: State::Charging,
            percent: Some(89),
            time: a.time + chrono::Duration::minutes(1),
            ..Default::default()
        };
        let c = Reading {
            time: b.time + chrono::Duration::seconds(91),
            ..b.clone()
        };
        let s = sessions(&[a, b, c]);
        assert_eq!(s.len(), 3);
        assert!(s[1].interrupted);
        assert_eq!(s[2].to, Some(89));
        assert!(s[0].active);
    }
}
