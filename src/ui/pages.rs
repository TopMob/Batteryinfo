use super::*;
pub(super) struct Button(pub Rect, pub String, pub Action, pub bool, pub bool);
impl Button {
    pub fn new(b: Rect, name: &str, a: Action) -> Self {
        Self(b, name.into(), a, false, true)
    }
    pub fn render(&self, g: &Canvas, mouse: Option<Point>) -> Result<()> {
        let Self(b, text, action, selected, enabled) = self;
        let danger = *action == Action::Clear;
        let hot = *enabled && mouse.is_some_and(|p| b.has(p));
        let primary = *action == Action::Save && *enabled;
        let segment = matches!(
            action,
            Action::Mode(_)
                | Action::Period(_)
                | Action::Span(_)
                | Action::Format(_)
                | Action::Pick(_)
        );
        g.fill(
            *b,
            6.,
            if primary {
                0x7746E8
            } else if *selected {
                0x38295D
            } else if hot {
                LINE
            } else if segment {
                0x12111F
            } else {
                CARD
            },
        );
        if !segment || *selected {
            g.border(
                *b,
                6.,
                if danger {
                    0x6A394D
                } else if *selected {
                    0x51377E
                } else {
                    0x443F5D
                },
            );
        }
        let color = if !enabled {
            0x706A85
        } else if danger {
            0xFF96A9
        } else if *selected {
            0xD4BEFF
        } else if segment {
            SUB
        } else {
            INK
        };
        g.text(*b, text, if segment { 13 } else { 14 }, true, color, Middle)
    }
}
impl View {
    pub fn layout(&self, w: f32, h: f32) -> Layout {
        let mut l = Layout::new(w, h);
        l.content = self.content();
        l
    }
    pub(super) fn content(&self) -> f32 {
        match self.filter.page {
            Page::Overview => 780.,
            Page::Settings => 638.,
            Page::Health => 1020.,
            Page::Sessions => {
                410. + self.details.sessions.len().max(1) as f32 * 53.
                    + if self.details.count > SIZE { 52. } else { 0. }
            }
            Page::Log => {
                282. + self.details.log.len().max(1) as f32 * 36.
                    + if self.details.count > SIZE { 52. } else { 0. }
            }
        }
    }
    pub fn hit(&self, l: &Layout, p: Point) -> Option<Action> {
        if let Some(dialog) = &self.dialog {
            return dialog
                .buttons(l)
                .into_iter()
                .find(|b| b.4 && b.0.has(p))
                .map(|b| b.2);
        }
        let scroll = self.scroll.min(l.limit());
        if let Some(a) = l.hit(p, scroll, self.filter.page) {
            return Some(a);
        }
        if p.1 < 134. {
            return None;
        }
        self.buttons(l, 134. - scroll)
            .into_iter()
            .find(|b| b.4 && b.0.has(p))
            .map(|b| b.2)
    }
    fn buttons(&self, l: &Layout, y: f32) -> Vec<Button> {
        let left = l.left + 23.;
        let right = l.body_right() - 23.;
        let mut out = vec![];
        let f = self.filter;
        let pages = self.details.count.div_ceil(SIZE).max(1);
        let pager = |out: &mut Vec<Button>, top| {
            out.push(Button(
                Rect(right - 153., top, 72., 36.),
                "Назад".into(),
                Action::Index(f.index.saturating_sub(1)),
                false,
                f.index > 0,
            ));
            out.push(Button(
                Rect(right - 73., top, 73., 36.),
                "Далее".into(),
                Action::Index(f.index + 1),
                false,
                f.index + 1 < pages,
            ));
        };
        match f.page {
            Page::Sessions => {
                let mut x = left;
                for (i, (title, w)) in [("Все", 50.), ("Разрядка", 81.), ("Зарядка", 80.)]
                    .into_iter()
                    .enumerate()
                {
                    out.push(Button(
                        Rect(x, y + 181., w, 32.),
                        title.into(),
                        Action::Mode(i),
                        i == f.mode,
                        true,
                    ));
                    x += w;
                }
                x = right - 292.;
                for (i, (title, w)) in [
                    ("24 ч", 54.),
                    ("7 дней", 65.),
                    ("30 дней", 75.),
                    ("Всё время", 98.),
                ]
                .into_iter()
                .enumerate()
                {
                    out.push(Button(
                        Rect(x, y + 181., w, 32.),
                        title.into(),
                        Action::Period(i),
                        i == f.period,
                        true,
                    ));
                    x += w;
                }
            }
            Page::Log => {
                out.push(Button::new(
                    Rect(left, y + 20., 151., 36.),
                    &f.day.map_or("Выбрать дату   ▾".into(), |d| {
                        d.format("%d.%m.%Y   ▾").to_string()
                    }),
                    Action::Calendar,
                ));
                out.push(Button::new(
                    Rect(left + 159., y + 20., 92., 36.),
                    "Все даты",
                    Action::Day(None),
                ));
                pager(&mut out, y + 20.);
            }
            Page::Settings => {
                out.push(Button(
                    Rect(left, y + 52., 342., 32.),
                    "Запускать Volt в трее при входе в Windows".into(),
                    Action::Startup,
                    self.startup,
                    !self.data.demo,
                ));
                out.push(Button(
                    Rect(right - 136., y + 205., 136., 36.),
                    "Открыть папку".into(),
                    Action::Folder,
                    false,
                    !self.data.demo,
                ));
                out.push(Button(
                    Rect(right - 162., y + 324., 162., 42.),
                    "Очистить историю".into(),
                    Action::Clear,
                    false,
                    !self.data.demo && !self.saving,
                ));
                out.push(Button::new(
                    Rect(right - 160., y + 419., 160., 36.),
                    "Завершить работу",
                    Action::Quit,
                ));
            }
            _ => return out,
        }
        if pages > 1 && matches!(f.page, Page::Log | Page::Sessions) {
            pager(&mut out, y + self.content() - 134. - 80.);
        }
        out
    }
    pub(super) fn draw_page(&self, g: &Canvas, l: &Layout) -> Result<()> {
        let x = l.left;
        let w = l.body_right() - x;
        let y = l.top + 80.;
        let left = x + 23.;
        let right = l.body_right() - 23.;
        let label =
            |px, py, t: &str| g.text(Rect(px, py, right - px, 24.), t, 13, false, SUB, Left);
        let heading = |py, t: &str| g.text(Rect(left, py, w - 46., 32.), t, 18, true, INK, Left);
        let rule = |py| g.fill(Rect(left, py, w - 46., 1.), 0., LINE);
        let bottom = y + self.content() - 158.;
        let pages = self.details.count.div_ceil(SIZE).max(1);
        let page = format!("Страница {} из {pages}", self.filter.index + 1);
        match self.filter.page {
            Page::Sessions => {
                for (i, (title, key, color)) in [
                    ("Время от батареи", "drain", BLUE),
                    ("Время зарядки", "bolt", GREEN),
                ]
                .into_iter()
                .enumerate()
                {
                    let px = x + i as f32 * (w + 16.) / 2.;
                    card(g, Rect(px, y, (w - 16.) / 2., 113.));
                    let (total, longest) = self.details.totals[i];
                    let time = |ms| format::duration(ms as f64 / 1000.);
                    symbol(g, key, px + 23., y + 56., 46., color)?;
                    label(px + 85., y + 16., title)?;
                    g.text(
                        Rect(px + 85., y + 35., w / 2. - 100., 37.),
                        &if total > 0 { time(total) } else { "—".into() },
                        26,
                        true,
                        INK,
                        Left,
                    )?;
                    label(
                        px + 85.,
                        y + 74.,
                        &if longest > 0 {
                            format!("Самый долгий сеанс  {}", time(longest))
                        } else {
                            "Недостаточно замеров".into()
                        },
                    )?;
                }
                label(
                    x,
                    y + 124.,
                    "Суммы включают только измеренные интервалы. Сон, перезапуск и паузы дольше 90 секунд прерывают сеанс.",
                )?;
                card(g, Rect(x, y + 159., w, bottom - y - 159.));
                rule(y + 230.);
                for (i, s) in self.details.sessions.iter().enumerate() {
                    let mid = y + 257. + 53. * i as f32;
                    self.session_row(g, l, s, mid)?;
                    rule(mid + 26.);
                }
                if self.details.sessions.is_empty() {
                    label(
                        left,
                        y + 245.,
                        if self.pending {
                            "Загрузка данных…"
                        } else {
                            "За выбранный период таких сеансов нет."
                        },
                    )?;
                }
            }
            Page::Log => {
                card(g, Rect(x, y, w, bottom - y));
                label(left + 275., y + 26., &page)?;
                let row = |py: f32, values: [&str; 7], title: bool, event: bool| -> Result<()> {
                    let unit = (w - 46.) / 7.33;
                    if event {
                        g.fill(Rect(left, py + 3., w - 46., 30.), 4., 0x35294F);
                    }
                    let mut px = left;
                    for (i, (text, width)) in values
                        .into_iter()
                        .zip([1.65, 1.15, 0.69, 1., 1., 1., 0.84])
                        .enumerate()
                    {
                        g.text(
                            Rect(px, py, unit * width, 36.),
                            text,
                            if unit < 110. { 12 } else { 13 },
                            !title && (i == 2 || event && i == 1),
                            if title {
                                SUB
                            } else if i == 2 {
                                BLUE
                            } else {
                                INK
                            },
                            Left,
                        )?;
                        px += unit * width;
                    }
                    rule(py + 36.);
                    Ok(())
                };
                row(
                    y + 68.,
                    [
                        "Дата и время",
                        "Режим",
                        "Заряд",
                        "Запас",
                        "Полная",
                        "Мощность",
                        "Вольты",
                    ],
                    true,
                    false,
                )?;
                let mut tip = None;
                for (i, r) in self.details.log.iter().enumerate() {
                    let top = y + 104. + i as f32 * 36.;
                    if top + 36. < 134. || top > l.height {
                        continue;
                    }
                    if self
                        .mouse
                        .is_some_and(|p| p.1 >= 134. && Rect(left, top, w - 46., 36.).has(p))
                    {
                        g.fill(Rect(left, top, w - 46., 36.), 4., 0x26223B);
                        tip = Some((top, r));
                    }
                    row(
                        top,
                        [
                            &format!(
                                "{} {}  {}",
                                format::date(r.time),
                                r.time.format("%y"),
                                r.time.format("%H:%M:%S")
                            ),
                            r.state.name(),
                            &format::pct(r.percent),
                            &format::value(r.remaining_mwh, "Вт ч"),
                            &format::value(r.full_mwh, "Вт ч"),
                            &format::value(r.rate_mw, "Вт"),
                            &format::value(r.voltage_mv, "В"),
                        ],
                        false,
                        r.event,
                    )?;
                }
                if self.details.log.is_empty() {
                    label(
                        left,
                        y + 120.,
                        if self.pending {
                            "Загрузка данных…"
                        } else {
                            "За выбранный день нет записей. Выберите другую дату или покажите всю историю."
                        },
                    )?;
                }
                if let Some((top, r)) = tip {
                    let tip = Rect(
                        left,
                        if top + 80. > l.height {
                            top - 44.
                        } else {
                            top + 36.
                        },
                        w - 46.,
                        41.,
                    );
                    g.fill(tip, 7., 0x38314F);
                    g.text(
                        tip,
                        &format!(
                            "{}    {}    С завода  {}    Циклы  {}{}{}",
                            r.time.format("%d.%m.%Y %T %:z"),
                            r.device.as_deref().unwrap_or("—"),
                            format::value(r.design_mwh, "Вт ч"),
                            r.cycles.map_or("—".into(), |v| v.to_string()),
                            if r.event { "    Событие" } else { "" },
                            if r.break_before {
                                "    Начало записи"
                            } else {
                                ""
                            }
                        ),
                        13,
                        false,
                        WHITE,
                        Middle,
                    )?;
                }
            }
            Page::Settings => {
                for (dy, h) in [(0., 170.), (186., 198.), (400., 74.)] {
                    card(g, Rect(x, y + dy, w, h));
                }
                heading(y + 16., "Фоновая работа")?;
                label(
                    left,
                    y + 84.,
                    "При сворачивании и закрытии окна запись продолжается. Чтобы открыть окно, нажмите значок Volt в трее.",
                )?;
                label(
                    left,
                    y + 107.,
                    "Опрос каждые 10–60 секунд в зависимости от режима и уровня заряда. Во время сна сбор данных приостанавливается.",
                )?;
                label(
                    left,
                    y + 130.,
                    "Запись раз в минуту и при важных изменениях. В журнале события выделены цветом.",
                )?;
                heading(y + 207., "Хранение данных")?;
                label(
                    left,
                    y + 247.,
                    "Все замеры остаются на этом компьютере. Для передачи данных выберите «Экспорт отчёта» или нажмите Ctrl+E.",
                )?;
                label(
                    left,
                    y + 270.,
                    if self.data.demo {
                        "Демонстрация. История и настройки недоступны"
                    } else {
                        &self.db_label
                    },
                )?;
                rule(y + 306.);
                g.text(
                    Rect(left, y + 320., 300., 25.),
                    "Удалить все замеры",
                    15,
                    true,
                    INK,
                    Left,
                )?;
                label(
                    left,
                    y + 345.,
                    "Сеансы и рекорды тоже будут удалены. Сохранённые отчёты останутся.",
                )?;
                heading(y + 421., "Остановить запись и выйти")?;
            }
            Page::Health => return self.health(g, l),
            Page::Overview => {}
        }
        if pages > 1 && matches!(self.filter.page, Page::Sessions | Page::Log) {
            label(left, bottom - 50., &page)?;
        }
        for b in self.buttons(l, y) {
            if b.2 == Action::Startup {
                let box_rect = Rect(left, y + 59., 18., 18.);
                g.fill(box_rect, 4., if self.startup { 0x7746E8 } else { 0x12111F });
                g.border(box_rect, 4., SUB);
                if self.startup {
                    g.text(box_rect, "✓", 14, true, WHITE, Middle)?;
                }
                g.text(
                    Rect(left + 26., y + 52., 360., 32.),
                    &b.1,
                    14,
                    false,
                    if b.4 { INK } else { SUB },
                    Left,
                )?;
            } else {
                b.render(g, self.mouse)?;
            }
        }
        Ok(())
    }
}
