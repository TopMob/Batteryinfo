use super::*;
impl View {
    pub(super) fn health(&self, g: &Canvas, l: &Layout) -> Result<()> {
        self.metrics(g, l)?;
        let x = l.left;
        let y = l.top + 262.;
        let w = l.body_right() - x;
        let r = &self.data.latest;
        let left = x + 23.;
        let right = l.body_right() - 23.;
        let header = |top, h, title: &str, sub: &str| -> Result<()> {
            card(g, Rect(x, top, w, h));
            g.text(Rect(left, top + 15., 420., 32.), title, 18, true, INK, Left)?;
            g.text(
                Rect(right - 305., top + 15., 305., 32.),
                sub,
                13,
                false,
                SUB,
                Right,
            )
        };
        header(y, 254., "За время наблюдений", "Только сохранённые замеры")?;
        let col = |i: usize| left + [0., 1.17, 2.17][i] * (w - 46.) / 3.17;
        for (i, s) in ["Показатель", "Минимум", "Максимум"].iter().enumerate()
        {
            g.text(Rect(col(i), y + 53., 190., 26.), s, 13, false, SUB, Left)?;
        }
        let h = &self.details.health;
        for (i, title) in ["Уровень заряда", "Запас энергии", "Полная ёмкость"]
            .iter()
            .enumerate()
        {
            let top = y + 84. + i as f32 * 53.;
            g.fill(Rect(left, top, w - 46., 1.), 0., LINE);
            g.text(Rect(left, top, 195., 53.), title, 14, false, INK, Left)?;
            for (j, p) in h.records.0[i].iter().enumerate() {
                let value = p.map(|p| p.value);
                let name = if i == 0 {
                    format::pct(value)
                } else {
                    format::value(value, "Вт ч")
                };
                let date = p.map_or(
                    if self.pending {
                        "Загрузка…"
                    } else {
                        "Нет данных"
                    }
                    .into(),
                    |p| format!("{} {}", format::date(p.time), p.time.format("%Y  %T")),
                );
                g.text(
                    Rect(col(j + 1), top + 6., 185., 24.),
                    &name,
                    16,
                    true,
                    INK,
                    Left,
                )?;
                g.text(
                    Rect(col(j + 1), top + 27., 185., 20.),
                    &date,
                    12,
                    false,
                    SUB,
                    Left,
                )?;
            }
        }
        let y = y + 270.;
        header(
            y,
            250.,
            "Полная ёмкость в Вт ч",
            "Последний замер за каждый день",
        )?;
        let now = self.data.now();
        let top = y + 69.;
        let bottom = top + 116.;
        let a = left + 47.;
        let b = right - 19.;
        let mut min = h.days.values().map(|p| p.value / 1000).min().unwrap_or(0);
        let max = h
            .days
            .values()
            .map(|p| (p.value as f64 / 1000.).ceil() as i32)
            .max()
            .unwrap_or(4);
        min = (min - (4 - (max - min)).max(0) / 2).max(0);
        let step = ((max - min + 3) / 4).max(1);
        for i in 0..=4 {
            let py = bottom - i as f32 * 29.;
            g.text(
                Rect(x + 7., py - 12., 51., 24.),
                &(min + step * i).to_string(),
                12,
                false,
                SUB,
                Right,
            )?;
            let mut px = a;
            while px < b {
                g.fill(Rect(px, py, 3., 1.), 0., 0x37344D);
                px += 6.;
            }
        }
        let span = h
            .days
            .values()
            .next()
            .map_or(0, |p| (now - p.time).num_seconds())
            .max(604800);
        for i in 0..=6 {
            let date = now - chrono::Duration::seconds(span * (6 - i) / 6);
            g.text(
                Rect(a + (b - a) * i as f32 / 6. - 32., bottom + 4., 64., 24.),
                &format::date(date),
                12,
                false,
                SUB,
                Middle,
            )?;
        }
        let mut last = None;
        let mut hover = None;
        for p in h.days.values() {
            let px = b - (b - a) * (now - p.time).num_seconds() as f32 / span as f32;
            let py = bottom - 29. * (p.value as f32 / 1000. - min as f32) / step as f32;
            if let Some((point, time)) = last
                && (p.time - time) < chrono::Duration::hours(48)
            {
                g.line(point, (px, py), 2., BLUE);
            }
            g.dot((px, py), 4., BLUE);
            last = Some(((px, py), p.time));
            if self.mouse.is_some_and(|(mx, my)| {
                my >= 134. && (mx - px).abs() < 10. && (top - 8. ..bottom + 8.).contains(&my)
            }) {
                hover = Some((px, p));
            }
        }
        if let Some((px, p)) = hover {
            let tip = Rect((px - 115.).clamp(left, right - 230.), top + 10., 230., 34.);
            g.fill(tip, 6., 0x38314F);
            g.text(
                tip,
                &format!(
                    "{}   {}",
                    p.time.format("%d.%m.%Y %T"),
                    format::value(Some(p.value), "Вт ч")
                ),
                13,
                false,
                WHITE,
                Middle,
            )?;
        } else if h.days.is_empty() {
            g.text(
                Rect(a, top + 36., b - a, 40.),
                "Нет данных о ёмкости",
                14,
                false,
                SUB,
                Middle,
            )?;
        }
        g.text(Rect(left,y+211.,w-46.,25.),"Показания контроллера меняются при калибровке. Оценивайте износ по динамике за несколько недель.",13,false,SUB,Left)?;
        let y = y + 266.;
        header(
            y,
            132.,
            "Сведения о батарее",
            match r.chemistry.as_deref() {
                Some("LION") => "Li-ion",
                other => other.unwrap_or("—"),
            },
        )?;
        for (i,t) in [format!("Модель  {}     Производитель  {}",r.device.as_deref().unwrap_or("—"),r.manufacturer.as_deref().unwrap_or("—")),"Прочерк означает, что устройство не передало значение. Одинаковые батареи учитываются вместе.".into()].iter().enumerate(){
            g.text(Rect(left,y+53.+i as f32*28.,w-46.,26.),t,13,false,SUB,Left)?;
        }
        Ok(())
    }
}
