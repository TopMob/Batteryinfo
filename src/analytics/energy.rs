use super::{Reading, Session};
// Twice the trapezoidal integral, in mW ms. Keep precision until display.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Integral {
    sum: Option<i128>,
}
impl Default for Integral {
    fn default() -> Self {
        Self { sum: Some(0) }
    }
}
impl Integral {
    pub fn unavailable(&self) -> bool {
        self.sum.is_none()
    }
    pub fn clipped() -> Self {
        Self { sum: None }
    }
    pub fn add(&mut self, a: &Reading, b: &Reading, charging: bool) {
        let ms = (b.time - a.time).num_milliseconds();
        if ms <= 0 {
            return;
        }
        let rate = |r: &Reading| {
            let p = i128::from(r.rate_mw?) * if charging { 1 } else { -1 };
            let cap = r
                .full_mwh
                .filter(|v| *v > 0)
                .map_or(1_000_000, |v| i128::from(v) * 8);
            (p >= 0 && p <= cap).then_some(p)
        };
        self.sum = self.sum.and_then(|total| {
            let x = rate(a)?;
            // A switch reading already describes the next power source.
            let y = if a.state.draining() == b.state.draining()
                && (a.state == super::State::Charging) == (b.state == super::State::Charging)
            {
                rate(b)?
            } else {
                x
            };
            Some(total + (x + y) * i128::from(ms))
        });
    }
}
impl Session {
    pub fn net_mwh(&self) -> Option<f64> {
        let (a, b) = (self.start_mwh?, self.end_mwh?);
        if a < 0 || b < 0 {
            return None;
        }
        let delta = f64::from(if self.charging { b - a } else { a - b });
        let hours = (self.end - self.start).num_milliseconds() as f64 / 3_600_000.;
        if delta < 0. || hours <= 0. {
            return None;
        }
        if let Some(full) = self.full.filter(|v| *v > 0)
            && (delta > f64::from(full) * (0.02 + 8. * hours)
                || f64::from(a.max(b)) > f64::from(full) * 1.05)
        {
            return None;
        }
        Some(delta)
    }
}
#[derive(Default)]
pub struct Consumption {
    mwh: f64,
    ms: i64,
    missing: bool,
    pub estimated: bool,
}
impl Consumption {
    pub fn observe(&mut self, s: &Session) {
        let ms = (s.end - s.start).num_milliseconds();
        if ms <= 0 {
            return;
        }
        let integrated = s.integral.sum.map(|sum| sum as f64 / 7_200_000.);
        let value = match (s.net_mwh(), integrated) {
            (Some(0.), Some(e)) if ms >= 180_000 && e >= 1. => {
                self.estimated = true;
                e
            }
            (Some(v), _) => v,
            (None, Some(e)) => {
                self.estimated = true;
                e
            }
            _ => {
                self.missing = true;
                return;
            }
        };
        self.ms += ms;
        self.mwh += value;
    }
    pub fn totals(&self) -> Option<(f64, f64)> {
        (self.ms > 0 && !self.missing).then(|| (self.mwh, self.mwh * 3_600_000. / self.ms as f64))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{analytics::sessions, domain::State};
    #[test]
    fn unequal_intervals_and_gaps() {
        let mut r = Reading {
            state: State::Discharging,
            ..Default::default()
        };
        let mut rows = Vec::new();
        for (dt, p) in [
            (0, -6000),
            (30, -12000),
            (90, -18000),
            (300, -9000),
            (60, -9000),
        ] {
            r.time += chrono::Duration::seconds(dt);
            r.rate_mw = Some(p);
            rows.push(r.clone());
        }
        let mut sum = Consumption::default();
        for s in sessions(&rows) {
            sum.observe(&s);
        }
        assert_eq!(sum.totals(), Some((600., 12000.)));
        assert!(sum.estimated);
        rows[1].rate_mw = None;
        let mut missing = Consumption::default();
        for s in sessions(&rows) {
            missing.observe(&s);
        }
        assert!(missing.totals().is_none());
    }
    #[test]
    fn plateau_and_calibration_jump_use_integral_once() {
        let mut a = Reading {
            state: State::Discharging,
            full_mwh: Some(50000),
            remaining_mwh: Some(50000),
            rate_mw: Some(-12000),
            ..Default::default()
        };
        let mut rows = vec![a.clone()];
        for _ in 0..3 {
            a.time += chrono::Duration::minutes(1);
            rows.push(a.clone());
        }
        for end in [50000, 5000] {
            rows[3].remaining_mwh = Some(end);
            let mut c = Consumption::default();
            c.observe(&sessions(&rows)[0]);
            assert_eq!(c.totals(), Some((600., 12000.)));
            assert!(c.estimated);
        }
    }
}
