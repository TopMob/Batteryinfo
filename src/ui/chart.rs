use super::*;
pub(super) const SPAN: [i32; 4] = [60, 360, 1440, 10080];
use crate::domain::Reading;
use chrono::Duration;
fn samples(data: &Dashboard, span: i32) -> Vec<&Reading> {
    let now = data.now();
    let from = now - Duration::minutes(i64::from(span));
    let first = data.rows.partition_point(|r| r.time < from);
    data.rows[first..]
        .iter()
        .filter(|r| r.time <= now && matches!(r.percent, Some(0..=100)))
        .collect()
}
impl View {
    pub(super) fn chart(&self, g: &Canvas, l: &Layout) -> Result<()> {
        let x = l.left;
        let y = l.top + 262.;
        let w = l.body_right() - x;
        card(g, Rect(x, y, w, 269.));
        g.text(
            Rect(x + 23., y + 19., 200., 33.),
            "Уровень заряда",
            18,
            true,
            INK,
            Left,
        )?;
        g.fill(
            Rect(l.body_right() - 233., y + 19., 210., 33.),
            8.,
            0x12111F,
        );
        for (i, s) in ["1 ч", "6 ч", "24 ч", "7 дней"].iter().enumerate() {
            let b = l.segment(i);
            if i == self.range {
                g.fill(b, 6., 0x38295D);
                g.border(b, 6., if self.focus { BLUE } else { 0x51377E });
            } else if self.mouse.is_some_and(|p| b.has(p)) {
                g.fill(b, 6., LINE)
            }
            g.text(
                b,
                s,
                13,
                true,
                if i == self.range { 0xD4BEFF } else { SUB },
                Middle,
            )?;
        }
        let span = SPAN[self.range];
        let rows = samples(&self.data, span);
        let now = self.data.now();
        let a = x + 70.;
        let b = l.body_right() - 42.;
        let top = y + 78.;
        let bottom = top + 116.;
        for i in 0..=4 {
            let h = top + i as f32 * 29.;
            g.text(
                Rect(x + 7., h - 12., 51., 24.),
                &format!("{}%", 100 - i * 25),
                12,
                false,
                SUB,
                Right,
            )?;
            let mut pos = a;
            while pos < b {
                g.fill(Rect(pos, h, 3., 1.), 0., 0x37344D);
                pos += 6.;
            }
        }
        let ticks = if w - 46. > 825. { 6 } else { 4 };
        for i in 0..=ticks {
            let age = span * (ticks - i) / ticks;
            let time = now - Duration::minutes(i64::from(age));
            let name = if span > 1440 {
                format::date(time)
            } else {
                time.format("%H:%M").to_string()
            };
            let cx = a + (b - a) * i as f32 / ticks as f32;
            g.text(
                Rect(cx - 28., bottom + 4., 56., 26.),
                &name,
                12,
                false,
                SUB,
                Middle,
            )?;
        }
        let point = |s: &Reading| {
            let age = (now - s.time).num_milliseconds() as f32 / 60000.;
            (
                b - (b - a) * age / span as f32,
                bottom - 1.16 * s.percent.unwrap_or_default() as f32,
            )
        };
        let tint = |s: &Reading| match s.state {
            State::Charging => GREEN,
            State::PluggedIn | State::Full => 0x80B9FF,
            _ => BLUE,
        };
        let mut start = 0;
        while start < rows.len() {
            let mut end = start;
            while end + 1 < rows.len()
                && rows[end + 1].linked(rows[end])
                && tint(rows[end]) == tint(rows[start])
            {
                end += 1
            }
            if end > start {
                let pts: Vec<_> = rows[start..=end].iter().copied().map(point).collect();
                g.area(&pts, bottom, tint(rows[start]))?;
            } else {
                g.dot(point(rows[start]), 2.5, tint(rows[start]));
            }
            start = if end + 1 < rows.len() && rows[end + 1].linked(rows[end]) {
                end
            } else {
                end + 1
            };
        }
        let mark = |s: &Reading| {
            g.dot(point(s), 6., CARD);
            g.dot(point(s), 4., tint(s));
        };
        if let Some(row) = rows.last() {
            mark(row)
        } else {
            g.text(
                Rect(a, top + 38., b - a, 40.),
                "За этот период нет измерений",
                14,
                false,
                SUB,
                Middle,
            )?;
        }
        for (offset, label, color) in [
            (23., "Зарядка", GREEN),
            (119., "Разрядка", BLUE),
            (223., "От сети", 0x80B9FF),
        ] {
            g.fill(Rect(x + offset, y + 241., 17., 3.), 1.5, color);
            g.text(
                Rect(x + offset + 24., y + 229., 83., 27.),
                label,
                13,
                false,
                SUB,
                Left,
            )?;
        }
        g.text(
            Rect(l.body_right() - 172., y + 229., 149., 27.),
            &format!("Замеров  {}", rows.len()),
            13,
            false,
            SUB,
            Right,
        )?;
        if let Some((mx, my)) = self.mouse
            && !rows.is_empty()
            && my >= 134.
            && Rect(a - 16., top - 10., b - a + 32., 146.).has((mx, my))
        {
            let distance = |s: &Reading| (point(s).0 - mx).abs();
            let r = rows
                .iter()
                .copied()
                .min_by(|&u, &v| distance(u).total_cmp(&distance(v)))
                .unwrap();
            if distance(r) <= 16.0_f32.max(1.5 * (b - a) / span as f32) {
                let (px, py) = point(r);
                g.line((px, top), (px, bottom), 1., 0xAABAD5);
                mark(r);
                let label = format!(
                    "{} {}    {}   {}   {}",
                    format::date(r.time),
                    r.time.format("%H:%M:%S"),
                    format::pct(r.percent),
                    r.state.name(),
                    format::value(r.rate_mw, "Вт")
                );
                let tip = Rect(
                    (px - 153.).clamp(x + 12., l.body_right() - 318.),
                    if py > top + 48. { py - 47. } else { py + 13. },
                    306.,
                    34.,
                );
                g.fill(tip, 7., 0x38314F);
                g.text(tip, &label, 13, false, WHITE, Middle)?;
            }
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn matches_wpf() {
        let demo = Dashboard::demo();
        let hour = samples(&demo, 60);
        assert_eq!(hour.len(), 60);
        assert_eq!(hour[0].percent, Some(70));
        assert_eq!(hour[59].percent, Some(79));
        let all = samples(&demo, 360);
        assert_eq!(all.len(), 226);
        assert_eq!(all.windows(2).filter(|p| !p[1].linked(p[0])).count(), 1);
        assert!(samples(&Dashboard::default(), 60).is_empty());
    }
    #[test]
    fn scroll_and_hover() {
        let short = Layout::new(875., 555.);
        let thumb = short.thumb(140.).unwrap();
        assert!((short.drag_to(thumb.1) - 140.).abs() < 0.01);
        assert_eq!(short.drag_to(600.), short.limit());
        let large = Layout::new(1080., 790.);
        let mut v = View::default();
        assert!(v.pointer(&large, (300., 410.)));
        assert!(!v.pointer(&large, (300., 440.)));
        assert!(v.pointer(&large, (400., 440.)));
        assert!(v.pointer(&large, (400., 200.)));
        assert!(!v.pointer(&large, (500., 230.)));
    }
    #[test]
    fn hit_test_after_scroll() {
        let l = Layout::new(875., 555.);
        for i in 0..4 {
            let b = l.segment(i);
            assert_eq!(
                l.hit((b.0 + 4., b.1 + 10. - 120.), 120., Page::Overview),
                Some(Action::Range(i))
            );
        }
    }
}
