//! Time is in seconds, power in mW, energy in mWh. No wall clock reads.
use super::health::Moment;
use crate::domain::{Reading, State};
use std::collections::VecDeque;

#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub enum Quality {
    #[default]
    Low,
    Medium,
    High,
    Stalled,
    Starting,
}
#[derive(Default, Clone, Copy)]
pub struct Estimate {
    pub seconds: Option<f64>,
    pub quality: Quality,
}
fn valid(t: f64) -> Option<f64> {
    (1.0..=604800.).contains(&t).then_some(t)
}
fn median(values: &mut [f64]) -> f64 {
    values.sort_unstable_by(f64::total_cmp);
    (values[values.len() / 2] + values[(values.len() - 1) / 2]) * 0.5
}
// Relative battery-side power in the taper region. This is a forecast
// prior, never a command to a charger. Integrate 1 / power analytically.
fn phase(x: f64) -> f64 {
    ((1.05 - x) / 0.30).clamp(0.18, 1.)
}
fn integral(x: f64) -> f64 {
    let y = x.clamp(0.75, 0.996);
    x.min(0.75) + 0.30 * (0.30 / (1.05 - y)).ln() + (x - y).max(0.) / 0.18
}
#[derive(Clone, Copy, Debug)]
pub(super) struct Projection {
    pub power: f64,
    pub full: f64,
    pub start: f64,
    pub charge: bool,
}
impl Projection {
    pub fn to(self, end: f64) -> f64 {
        let energy = if self.charge {
            self.full
                * phase(self.start / self.full)
                * (integral(end / self.full) - integral(self.start / self.full))
        } else {
            self.start - end
        };
        energy * 3600. / self.power
    }
    fn remaining(self) -> f64 {
        self.to(if self.charge { self.full } else { 0. })
    }
}

#[derive(Default)]
struct Day {
    count: u32,
    power: f64,
    log_bias: f64,
    error: f64,
}
#[derive(Default)]
struct History {
    days: VecDeque<(i64, Day)>,
}
#[derive(Default, Clone, Copy)]
struct Stats {
    power: f64,
    bias: f64,
    error: f64,
    n: f64,
}
impl History {
    fn add(&mut self, day: i64, power: f64, bias: f64, error: f64) {
        if self.days.back().is_none_or(|(t, _)| *t != day) {
            self.days.push_back((day, Day::default()));
            while self.days.front().is_some_and(|(t, _)| day - *t >= 90) {
                self.days.pop_front();
            }
        }
        let d = &mut self.days.back_mut().unwrap().1;
        d.count += 1;
        d.power += power;
        d.log_bias += bias;
        d.error += error;
    }
    fn stats(&self, day: i64) -> Stats {
        let mut s = Stats::default();
        for (t, d) in &self.days {
            let age = day - t;
            if !(0..90).contains(&age) {
                continue;
            }
            let w = 2f64.powf(-(age as f64) / 21.);
            s.n += w * f64::from(d.count);
            s.power += w * d.power;
            s.bias += w * d.log_bias;
            s.error += w * d.error;
        }
        if s.n > 0. {
            s.power /= s.n;
            s.error /= s.n;
        }
        s.bias = (s.bias / (s.n + 6.)).exp().clamp(0.8, 1.25);
        s
    }
}
#[derive(Default)]
pub struct Profile {
    pack: Option<Reading>,
    modes: [History; 2],
}
fn identifiable(r: &Reading) -> bool {
    r.device.is_some() || r.manufacturer.is_some() || r.design_mwh.is_some()
}
#[derive(Default)]
struct Load {
    samples: VecDeque<(Moment, f64)>,
    fast: f64,
    slow: f64,
    since: Option<Moment>,
    deviation: f64,
}
impl Load {
    fn observe(&mut self, time: Moment, p: f64, charging: bool) -> f64 {
        let Some(&(last, previous)) = self.samples.back() else {
            self.since = Some(time);
            self.fast = p;
            self.slow = p;
            self.samples.push_back((time, p));
            return p;
        };
        let dt = (time - last).num_milliseconds() as f64 / 1000.;
        if dt > 90. {
            *self = Self::default();
            return self.observe(time, p, charging);
        }
        let mut data = [0.; 9];
        let n = self.samples.len();
        for (v, (_, x)) in data.iter_mut().zip(&self.samples) {
            *v = *x;
        }
        let center = median(&mut data[..n]);
        for v in &mut data[..n] {
            *v = (*v - center).abs();
        }
        let mad = median(&mut data[..n]);
        let limit = (4.5 * mad).max(0.45 * center);
        let persistent =
            (p - center) * (previous - center) > 0. && (previous - center).abs() > limit;
        let clean = if (p - center).abs() > limit && !persistent {
            center
        } else {
            p
        };
        if n == 9 {
            self.samples.pop_front();
        }
        self.samples.push_back((time, p));
        let dt = dt.max(0.);
        let alpha = |tau: f64| 1. - (-dt / tau).exp();
        self.fast += alpha(if charging { 40. } else { 80. }) * (clean - self.fast);
        let robust = if n >= 2 {
            let older = self.samples[self.samples.len() - 3].1;
            clean.clamp(older.min(previous), older.max(previous))
        } else {
            clean
        };
        self.slow += alpha(240.) * (robust - self.slow);
        self.deviation += alpha(180.) * ((p / self.slow - 1.).abs().min(2.) - self.deviation);
        let shift = (self.fast / self.slow - 1.).abs();
        let mix = if charging {
            1.
        } else {
            (shift * 1.25).min(0.85)
        };
        self.slow + mix * (self.fast - self.slow)
    }
}
#[derive(Default)]
struct Run {
    last: Option<Reading>,
    load: Load,
    anchor: Option<(Moment, Projection, f64)>,
    changed: Option<Moment>,
    settling_until: Option<Moment>,
    energy: VecDeque<(Moment, f64)>,
}
#[derive(Default)]
pub struct Predictor {
    profile: Profile,
    run: Run,
    pub(super) projection: Option<Projection>,
}
impl Predictor {
    pub fn profile(self) -> Profile {
        self.profile
    }
    pub fn seed(&mut self, prior: Profile) {
        if self
            .profile
            .pack
            .as_ref()
            .is_none_or(|r| prior.pack.as_ref().is_some_and(|p| p.same_pack(r)))
            && self.profile.modes.iter().all(|m| m.days.is_empty())
        {
            self.profile = prior;
            self.run.anchor = None;
        }
    }
    pub fn interrupt(&mut self) {
        self.run = Run::default();
        self.projection = None;
    }
    pub fn update(&mut self, r: &Reading, saved: bool) -> Estimate {
        self.projection = None;
        let charge = r.state == State::Charging;
        if !charge && !r.state.draining() {
            self.interrupt();
            return Estimate::default();
        }
        if self
            .profile
            .pack
            .as_ref()
            .is_none_or(|p| !p.same_pack(r) || r.time < p.time)
            || self.run.last.as_ref().is_some_and(|p| r.time < p.time)
        {
            self.profile = Profile {
                pack: Some(r.clone()),
                ..Default::default()
            };
        }
        let switched = self
            .run
            .last
            .as_ref()
            .is_some_and(|p| p.state != State::Charging);
        if self.run.last.as_ref().is_none_or(|p| {
            !r.linked(p)
                || p.online != r.online
                || charge != (p.state == State::Charging)
                || p.full_mwh != r.full_mwh
        }) {
            self.interrupt();
        }
        let run = &mut self.run;
        if charge && run.last.is_none() && (r.event || switched) && r.percent != Some(100) {
            // Charger negotiation may still be underway. The sampling plan
            // already schedules a follow-up after the power transition.
            run.settling_until = Some(r.time + chrono::Duration::seconds(5));
            run.changed = Some(r.time);
        }
        if run.settling_until.is_some_and(|t| r.time < t) && r.percent != Some(100) {
            run.last = Some(r.clone());
            return Estimate {
                quality: Quality::Starting,
                seconds: None,
            };
        }
        if run
            .last
            .as_ref()
            .is_none_or(|p| p.remaining_mwh != r.remaining_mwh)
        {
            run.changed = Some(r.time);
        }
        run.last = Some(r.clone());
        let fallback = Estimate {
            seconds: if charge {
                None
            } else {
                r.seconds.and_then(|v| valid(v.into()))
            },
            quality: Quality::Low,
        };
        let Some(start) = r.remaining_mwh.filter(|v| *v >= 0).map(f64::from) else {
            run.anchor = None;
            return fallback;
        };
        let full = r.full_mwh.filter(|v| *v > 0).map(f64::from).unwrap_or(0.);
        if (charge && (full <= start || r.percent == Some(100)))
            || (!charge && start == 0.)
            || (full > 0. && start > full * 1.05)
        {
            run.anchor = None;
            return Estimate::default();
        }
        if charge
            && run
                .changed
                .is_some_and(|t| (r.time - t).num_seconds() >= 300)
        {
            run.anchor = None;
            return Estimate {
                quality: Quality::Stalled,
                seconds: None,
            };
        }
        let day = r.time.timestamp().div_euclid(86400);
        let history = &mut self.profile.modes[charge as usize];
        let stats = history.stats(day);
        let factor = if charge { phase(start / full) } else { 1. };
        let raw = r
            .rate_mw
            .map(|v| if charge { f64::from(v) } else { -f64::from(v) })
            .filter(|v| *v > 0. && *v <= 1_000_000. && (full == 0. || *v <= full * 8.));
        // The energy counter measures work between samples and is less
        // sensitive to aliasing than isolated power snapshots.
        while run
            .energy
            .front()
            .is_some_and(|(t, _)| (r.time - *t).num_seconds() > 600)
        {
            run.energy.pop_front();
        }
        if run
            .energy
            .back()
            .is_none_or(|(t, _)| (r.time - *t).num_seconds() >= 15)
        {
            run.energy.push_back((r.time, start));
        }
        let slope = run.energy.front().and_then(|&(t, initial)| {
            let dt = (r.time - t).num_seconds();
            let delta = if charge {
                start - initial
            } else {
                initial - start
            };
            let mw = delta * 3600. / dt.max(1) as f64;
            (dt >= 180 && delta > 0. && mw <= full.max(1.) * 4.).then_some(mw)
        });
        let measured = raw
            .map(|p| run.load.observe(r.time, p / factor, charge) * factor)
            .or(slope);
        let age = run.load.since.map_or(0, |t| (r.time - t).num_seconds());
        let base = match measured {
            Some(now) => {
                let weight = if charge { 0. } else { 0.25 };
                let w = (stats.n / (stats.n + 4.))
                    * (weight + (0.5 - weight) * (-(age as f64) / 300.).exp());
                now + w * ((stats.power * factor).clamp(0.5 * now, 2. * now) - now)
            }
            None if fallback.seconds.is_some() => return fallback,
            None if stats.n >= 1. => stats.power * factor,
            None => return fallback,
        };
        let projection = Projection {
            charge,
            start,
            full,
            power: base * stats.bias,
        };
        // Only confirmed, non-overlapping intervals may change calibration.
        if saved && identifiable(r) && measured.is_some() {
            if let Some((at, old, correction)) = run.anchor {
                let elapsed = (r.time - at).num_seconds() as f64;
                if elapsed >= 600. {
                    let predicted = old.to(start);
                    let ratio = predicted / elapsed;
                    if elapsed <= 690.
                        && (0.25..=4.).contains(&ratio)
                        && (start - old.start).abs() >= full.max(1.) * 0.005
                    {
                        let observed =
                            old.power * ratio / if charge { phase(old.start / full) } else { 1. };
                        history.add(
                            day,
                            observed,
                            (ratio * correction).ln().clamp(-0.5, 0.5),
                            (ratio - 1.).abs(),
                        );
                    }
                    run.anchor = None;
                }
            }
            run.anchor.get_or_insert((r.time, projection, stats.bias));
        }
        self.projection = Some(projection);
        let quality = if raw.is_none()
            || age < 180
            || run.load.deviation > 0.45
            || stats.error > 0.45
        {
            Quality::Low
        } else if stats.n >= 12. && stats.error <= 0.15 && run.load.deviation < 0.18 && age >= 600 {
            Quality::High
        } else {
            Quality::Medium
        };
        Estimate {
            seconds: valid(projection.remaining()),
            quality,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;
    fn sample() -> Reading {
        Reading {
            state: State::Discharging,
            device: Some("one".into()),
            rate_mw: Some(-10000),
            full_mwh: Some(50000),
            remaining_mwh: Some(40000),
            percent: Some(80),
            ..Default::default()
        }
    }
    #[test]
    fn taper_is_continuous_and_slows_the_final_stage() {
        for x in [0.75, 0.996] {
            assert!((integral(x + 1e-8) - integral(x - 1e-8)).abs() < 1e-6);
        }
        let p = Projection {
            charge: true,
            start: 30000.,
            full: 50000.,
            power: 25000.,
        };
        assert!(p.remaining() > 3600. * 20000. / 25000.);
        assert!((p.to(35000.) - 720.).abs() < 1e-6);
    }
    #[test]
    fn startup_plateau_and_missing_sensors() {
        let mut f = Predictor::default();
        let mut r = sample();
        r.state = State::Charging;
        r.rate_mw = Some(20000);
        r.event = true;
        assert_eq!(f.update(&r, true).quality, Quality::Starting);
        r.event = false;
        r.time += Duration::seconds(1);
        assert_eq!(f.update(&r, false).quality, Quality::Starting);
        for _ in 0..6 {
            r.time += Duration::minutes(1);
            f.update(&r, true);
        }
        r.rate_mw = None;
        assert_eq!(f.update(&r, true).quality, Quality::Stalled);
        r.state = State::Discharging;
        r.seconds = Some(963);
        r.remaining_mwh = None;
        assert_eq!(f.update(&r, true).seconds, Some(963.));
        r.seconds = None;
        assert!(f.update(&r, true).seconds.is_none());
    }
    #[test]
    fn sustained_change_and_single_outlier() {
        let mut f = Predictor::default();
        let mut r = sample();
        for _ in 0..10 {
            r.time += Duration::seconds(15);
            f.update(&r, false);
        }
        r.time += Duration::seconds(15);
        r.rate_mw = Some(-100000);
        assert_eq!(f.update(&r, false).seconds, Some(14400.));
        r.rate_mw = Some(-30000);
        for _ in 0..12 {
            r.time += Duration::seconds(15);
            f.update(&r, false);
        }
        assert!(f.projection.unwrap().power > 18000.);
        r.time += Duration::seconds(91);
        r.rate_mw = Some(-6000);
        assert_eq!(f.update(&r, true).seconds, Some(24000.));
    }
    #[test]
    fn calibration_learns_only_saved_completed_intervals_and_resets() {
        let mut f = Predictor::default();
        let mut r = sample();
        for i in 0..=30 {
            r.time += Duration::minutes(1);
            r.remaining_mwh = Some(40000 - 200 * i);
            f.update(&r, true);
        }
        let stats = f.profile.modes[0].stats(0);
        assert_eq!(stats.n, 3.);
        assert!(stats.bias > 1.);
        assert!((stats.power - 12000.).abs() < 1e-6);
        for _ in 0..12 {
            r.time += Duration::minutes(1);
            f.update(&r, false);
        }
        assert_eq!(f.profile.modes[0].stats(0).n, 3.);
        let mut next = Predictor::default();
        next.seed(f.profile());
        assert_eq!(next.profile.modes[0].stats(0).n, 3.);
        r.device = Some("two".into());
        next.update(&r, true);
        assert_eq!(next.profile.modes[0].stats(0).n, 0.);
    }
    #[test]
    fn age_weight_expiry_and_limits() {
        let mut h = History::default();
        for _ in 0..100 {
            h.add(0, 10000., 0.5, 0.1);
        }
        assert_eq!(h.stats(21).n, 50.);
        assert_eq!(h.stats(0).bias, 1.25);
        assert_eq!(h.stats(90).n, 0.);
        assert_eq!(h.stats(-1).bias, 1.);
    }

    #[test]
    fn steady_load_earns_confidence_and_break_resets_it() {
        let mut f = Predictor::default();
        let mut r = sample();
        r.rate_mw = Some(-12000);
        let mut last = Estimate::default();
        for i in 0..=130 {
            r.time += Duration::minutes(1);
            r.remaining_mwh = Some(40000 - 200 * i);
            last = f.update(&r, true);
        }
        assert_eq!(last.quality, Quality::High);
        r.break_before = true;
        r.time += Duration::minutes(1);
        assert_eq!(f.update(&r, true).quality, Quality::Low);
    }
}
