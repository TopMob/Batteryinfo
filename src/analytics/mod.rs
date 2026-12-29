use crate::domain::{Reading, State};
use chrono::{DateTime, FixedOffset};

pub mod adaptive;
// Frozen baseline for walk-forward comparisons against de8d4fb.
#[cfg(test)]
#[derive(Default)]
pub struct Forecast {
    last: Option<Reading>,
    watts: bool,
    older: Option<f64>,
    previous: f64,
    average: f64,
    weight: f64,
}
#[cfg(test)]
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
    full: Option<i32>,
    pub(super) integral: energy::Integral,
    pub battery: usize,
    pub active: bool,
    pub interrupted: bool,
}
pub mod energy;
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
    integral: energy::Integral,
}
impl Sessions {
    pub fn push(&mut self, r: &Reading, battery: usize) {
        self.advance(r, battery);
    }
    fn advance(&mut self, r: &Reading, battery: usize) -> Option<Reading> {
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
                if end.time > b.time {
                    self.integral.add(b, end, charging);
                }
                out.push(Session {
                    charging,
                    start: a.time,
                    end: end.time,
                    from: a.percent,
                    to: end.percent,
                    battery: self.battery,
                    start_mwh: a.remaining_mwh,
                    end_mwh: end.remaining_mwh,
                    full: a.full_mwh,
                    integral: self.integral,
                    active: false,
                    interrupted,
                });
                *start = None;
            } else {
                self.integral.add(b, r, charging);
            }
        }
        if (r.state.draining() || r.state == State::Charging) && start.is_none() {
            self.integral = Default::default();
            self.battery = battery;
            *start = Some(r.clone());
        }

        self.last.replace(r.clone())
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
            full: a.full_mwh,
            integral: self.integral,
            battery: self.battery,
            active: true,
            interrupted: false,
        })
    }
    pub fn newest(&self) -> impl Iterator<Item = Session> + '_ {
        self.active()
            .into_iter()
            .chain(self.out.iter().rev().copied())
    }
    // A session may end on the first reading of the opposite mode.
    pub fn trim(&mut self, first: &Reading) {
        let charging = first.state == State::Charging;
        let running = charging || first.state.draining();
        let expired = self.out.partition_point(|s| s.end < first.time);
        self.out.drain(..expired);
        if self
            .out
            .first()
            .is_some_and(|s| s.start < first.time && (!running || s.charging != charging))
        {
            self.out.remove(0);
        }
        if let Some(s) = self.out.first_mut()
            && s.start < first.time
        {
            s.start = first.time;
            s.from = first.percent;
            s.start_mwh = first.remaining_mwh;
            s.full = first.full_mwh;
            s.integral = if s.start == s.end {
                Default::default()
            } else {
                energy::Integral::clipped()
            };
        }
        if self.start.as_ref().is_some_and(|r| r.time < first.time) {
            self.start = Some(first.clone());
            self.integral = if self.last.as_ref().is_some_and(|p| p.time == first.time) {
                Default::default()
            } else {
                energy::Integral::clipped()
            };
        }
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
    history: [std::collections::VecDeque<(Session, Reading)>; 2],
    closed: std::collections::VecDeque<(Session, DateTime<FixedOffset>)>,
}
impl Recent {
    pub fn push(&mut self, r: &Reading) {
        let prior = self.acc.advance(r, 0);
        if let (Some(s), Some(pack)) = (self.acc.out.pop(), prior) {
            let t = pack.time;
            if pace(&s).is_some() {
                let history = &mut self.history[s.charging as usize];
                history.push_front((s, pack));
                history.truncate(12);
            }
            self.closed.push_front((s, t));
            self.closed.truncate(2);
        }
    }
    pub fn estimate(&self, r: &Reading, live: Option<f64>) -> Option<f64> {
        let charging = r.state == State::Charging;
        if !charging && !r.state.draining() {
            return None;
        }
        let active = self.acc.active().filter(|s| {
            s.charging == charging
                && self
                    .acc
                    .last
                    .as_ref()
                    .is_some_and(|p| r.same_pack(p) && (r.time == p.time || r.linked(p)))
        });
        let instant = live.or_else(|| trend(r, &active?));
        let Some(p @ 0..=100) = r.percent else {
            return instant;
        };
        let left = if charging { 100 - p } else { p };
        if left == 0 {
            return None;
        }
        if r.device.is_none() && r.manufacturer.is_none() && r.design_mwh.is_none() {
            return instant;
        }
        let mut rates = [0.; 12];
        let mut n = 0;
        for (s, pack) in &self.history[charging as usize] {
            if s.start < r.time - chrono::Duration::days(7) || s.end > r.time || !r.same_pack(pack)
            {
                continue;
            }
            // Avoid using fast bulk charging to predict the slow final few percent.
            if charging && p >= 90 && s.to.is_none_or(|end| end < 95) {
                continue;
            }
            if let Some(rate) = pace(s) {
                rates[n] = rate;
                n += 1;
            }
        }
        if n == 0 {
            return instant;
        }
        rates[..n].sort_unstable_by(f64::total_cmp);
        let typical = (rates[n / 2] + rates[(n - 1) / 2]) * 0.5 * f64::from(left);
        if !(1.0..=604800.).contains(&typical) {
            return instant;
        }
        let Some(now) = instant else {
            return Some(typical);
        };
        // Blend rates, not durations. Live measurements take over after five minutes.
        let age = active.map_or(0, |s| (r.time - s.start).num_seconds().clamp(0, 300));
        if age == 300 {
            return instant;
        }
        let weight = (1. - age as f64 / 300.) * if n == 1 { 0.25 } else { 0.5 };
        let prior = typical.clamp(now * 0.5, now * 2.);
        Some(1. / ((1. - weight) / now + weight / prior))
    }
    pub fn overview(&mut self, first: &Reading, output: &mut Vec<Session>) {
        self.closed.retain(|(_, t)| *t >= first.time);
        if self.acc.start.as_ref().is_some_and(|s| s.time < first.time) {
            self.acc.start = Some(first.clone());
            self.acc.integral = if self.acc.last.as_ref().is_some_and(|p| p.time == first.time) {
                Default::default()
            } else {
                energy::Integral::clipped()
            };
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
                s.full = first.full_mwh;
                s.integral = if s.start == s.end {
                    Default::default()
                } else {
                    energy::Integral::clipped()
                };
            }
        }
    }
}
// Seconds per percentage point from a contiguous, completed interval.
fn pace(s: &Session) -> Option<f64> {
    let (a @ 0..=100, b @ 0..=100) = (s.from?, s.to?) else {
        return None;
    };
    let delta = if s.charging { b - a } else { a - b };
    let seconds = (s.end - s.start).num_seconds();
    (delta >= 3 && seconds >= 600).then(|| seconds as f64 / f64::from(delta))
}
fn trend(r: &Reading, s: &Session) -> Option<f64> {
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

    #[test]
    fn history_uses_only_completed_same_pack_intervals_and_fades() {
        let mut acc = Recent::default();
        let mut r = Reading {
            device: Some("A".into()),
            state: State::Discharging,
            ..Default::default()
        };
        for i in 0..=20 {
            r.time += chrono::Duration::minutes(1);
            r.percent = Some(90 - i / 2);
            acc.push(&r);
        }
        r.time += chrono::Duration::minutes(1);
        r.break_before = true;
        acc.push(&r);
        assert_eq!(acc.estimate(&r, None), Some(9600.));
        let blended = acc.estimate(&r, Some(5000.)).unwrap();
        assert!(blended > 5000. && blended < 9600.);
        r.break_before = false;
        for _ in 0..5 {
            r.time += chrono::Duration::minutes(1);
            acc.push(&r);
        }
        assert_eq!(acc.estimate(&r, Some(5000.)), Some(5000.));
        r.device = Some("B".into());
        assert_eq!(acc.estimate(&r, None), None);
        r.device = Some("A".into());
        r.state = State::Charging;
        assert_eq!(acc.estimate(&r, None), None);
        r.state = State::Discharging;
        r.time += chrono::Duration::days(8);
        assert_eq!(acc.estimate(&r, None), None);
    }
    #[test]
    fn charging_history_ignores_short_intervals_and_full_battery() {
        let mut acc = Recent::default();
        let mut r = Reading {
            device: Some("A".into()),
            state: State::Charging,
            ..Default::default()
        };
        for i in 0..=20 {
            r.time += chrono::Duration::minutes(1);
            r.percent = Some(80 + i);
            acc.push(&r);
        }
        r.time += chrono::Duration::hours(2);
        r.percent = Some(96);
        acc.push(&r);
        assert_eq!(acc.estimate(&r, None), Some(240.));
        r.percent = Some(100);
        assert_eq!(acc.estimate(&r, Some(1.)), None);
        r.percent = None;
        assert_eq!(acc.estimate(&r, None), None);
    }
}

#[cfg(test)]
mod replay;
