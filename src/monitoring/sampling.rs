use crate::domain::{Reading, State};

#[derive(Default)]
pub struct Plan {
    previous: Option<Reading>,
    write: u64,
    read: u64,
    stable: u64,
    signal: Option<u64>,
}
impl Plan {
    pub fn start(now: u64) -> Self {
        Self {
            write: now,
            read: now,
            ..Default::default()
        }
    }
    pub fn due(&self) -> u64 {
        self.read
            .min(self.write)
            .min(self.signal.unwrap_or(u64::MAX))
    }
    pub fn signal(&mut self, now: u64) {
        if self.previous.is_some() {
            self.signal.get_or_insert(now + 350);
        }
    }
    pub fn observe(&mut self, now: u64, r: &mut Reading) -> bool {
        let changed = self.previous.as_ref().is_some_and(|p| significant(p, r));
        let verify = self.signal.is_some_and(|n| n <= now)
            || self
                .previous
                .as_ref()
                .is_some_and(|p| r.state != p.state || p.online != r.online);
        if self
            .previous
            .as_ref()
            .is_none_or(|p| changed || p.percent != r.percent)
        {
            self.stable = now;
        }
        let scheduled = now >= self.write;
        if scheduled {
            self.write += ((now - self.write) / 60000 + 1) * 60000;
        } else if changed && self.write - now <= 3000 {
            self.write += 60000;
        }
        let save = scheduled || changed;
        r.break_before = save && self.previous.is_none();
        r.event = changed;
        let delay = match r.state {
            State::Full | State::PluggedIn | State::NoBattery => 60,
            _ if r.critical || r.state.draining() && matches!(r.percent, Some(..=10)) => 10,
            _ if now - self.stable >= 60000 => 30,
            State::Charging if matches!(r.percent, Some(95..)) => 10,
            _ => 15,
        };
        self.read = now + if verify { 5000 } else { delay * 1000 };
        if self.read.abs_diff(self.write) < 2000 {
            self.read = self.write
        }
        if verify || changed {
            self.signal = None
        }
        self.previous = Some(r.clone());
        save
    }
}
fn significant(a: &Reading, b: &Reading) -> bool {
    if a.state != b.state || a.online != b.online || a.critical != b.critical || !a.same_pack(b) {
        return true;
    }
    let (Some(x), Some(y)) = (a.percent, b.percent) else {
        return false;
    };
    if b.state.draining() {
        x > 10 && y <= 10 || x > 5 && y <= 5
    } else {
        b.state == State::Charging && x < 100 && y == 100
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn deadlines() {
        let mut p = Plan::start(0);
        let mut r = Reading {
            state: State::Full,
            percent: Some(100),
            ..Default::default()
        };
        assert!(p.observe(0, &mut r) && r.break_before);
        assert_eq!(p.due(), 60000);
        for i in 0..50 {
            p.signal(57500 + i);
        }
        assert_eq!(p.due(), 57850);
        r.state = State::Discharging;
        assert!(p.observe(p.due(), &mut r) && r.event);
        assert_eq!(p.due(), 62850);
        assert!(!p.observe(62850, &mut r));
        assert_eq!(p.write, 120000);
        r.percent = Some(10);
        assert!(p.observe(77850, &mut r));
        assert_eq!(p.due(), 87850);
        r.percent = Some(5);
        assert!(p.observe(87850, &mut r));
        assert!(p.observe(590000, &mut r));
        assert_eq!(p.due(), 600000);
    }
    #[test]
    fn full_day() {
        for (mode, pct, count) in [
            (State::Full, 100, 1440),
            (State::Discharging, 68, 2882),
            (State::Discharging, 7, 8640),
        ] {
            let mut p = Plan::default();
            let mut r = Reading {
                state: mode,
                percent: Some(pct),
                ..Default::default()
            };
            let (mut reads, mut writes) = (0, 0);
            while p.due() < 86400000 {
                let t = p.due();
                writes += p.observe(t, &mut r) as i32;
                reads += 1;
                assert!(p.due() > t);
            }
            assert_eq!((reads, writes), (count, 1440));
        }
    }
}
