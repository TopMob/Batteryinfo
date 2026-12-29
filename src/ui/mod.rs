use crate::{
    app::Dashboard,
    domain::State,
    graphics::{Align::*, Canvas, Color, Point, Rect, rgba},
};
use windows::core::Result;
mod chart;
pub mod dialog;
mod health;
mod pages;
use crate::app::queries::{Details, Filter, Page, SIZE};
use chrono::NaiveDate;
pub(crate) mod format;
mod icons;
use icons::icon;

const INK: Color = 0xF3F0FE;
const SUB: Color = 0xADA8C3;
const BLUE: Color = 0xB99CFF;
const GREEN: Color = 0x4BDFB6;
const LINE: Color = 0x302D42;
const CARD: Color = 0x1B1929;
const WHITE: Color = 0xFFFFFF;
const SEG: [f32; 5] = [0., 43., 86., 135., 204.];
pub const MIN: (i32, i32) = (875, 555);

#[derive(Default)]
pub struct View {
    pub data: Dashboard,
    pub filter: Filter,
    pub details: Details,
    pub ticket: u64,
    pub pending: bool,
    pub startup: bool,
    pub dialog: Option<dialog::Dialog>,
    pub saving: bool,
    pub count_id: u64,
    pub db_label: String,
    pub range: usize,
    pub mouse: Option<Point>,
    pub focus: bool,
    pub scroll: f32,
    pub drag: Option<f32>,
    pub maximized: bool,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Action {
    Range(usize),
    Navigate(Page),
    Mode(usize),
    Period(usize),
    Index(usize),
    Day(Option<NaiveDate>),
    Calendar,
    Startup,
    Folder,
    Clear,
    Quit,
    Export,
    Cancel,
    Save,
    Format(bool),
    Span(usize),
    Toggle(usize),
    Month(i32),
    Pick(NaiveDate),
    Edit(usize),
    Minimize,
    Maximize,
    Close,
}
pub struct Layout {
    pub width: f32,
    pub height: f32,
    left: f32,
    right: f32,
    top: f32,
    content: f32,
}
impl Layout {
    pub fn new(width: f32, height: f32) -> Self {
        let left = ((width - 1350.) / 2.).max(28.);
        Self {
            width,
            height,
            left,
            right: width - left,
            top: 54.,
            content: 780.,
        }
    }
    pub fn limit(&self) -> f32 {
        (self.content - self.height).max(0.)
    }
    pub fn thumb(&self, scroll: f32) -> Option<Rect> {
        let track = self.height - 142.;
        if self.limit() <= 0. || track <= 0. {
            return None;
        }
        let ratio = track / (track + self.limit());
        Some(Rect(
            self.width - 13.,
            138. + scroll * ratio,
            8.,
            track * ratio,
        ))
    }
    pub fn drag_to(&self, top: f32) -> f32 {
        let track = (self.height - 142.).max(1.);
        ((top - 138.) * (track + self.limit()) / track).clamp(0., self.limit())
    }
    fn body_right(&self) -> f32 {
        self.right - if self.limit() > 0. { 16. } else { 0. }
    }
    fn segment(&self, i: usize) -> Rect {
        Rect(
            self.body_right() - 230. + SEG[i],
            self.top + 284.,
            SEG[i + 1] - SEG[i],
            27.,
        )
    }
    fn hit(&self, p: Point, scroll: f32, page: Page) -> Option<Action> {
        let (x, y) = p;
        if y < 58. {
            let d = self.width - x;
            return match d {
                0.0..41.0 => Some(Action::Close),
                41.0..82.0 => Some(Action::Maximize),
                82.0..123.0 => Some(Action::Minimize),
                132.0..178.0 => Some(Action::Navigate(Page::Settings)),
                _ if (139.0..244.0).contains(&x) => Some(Action::Navigate(Page::Overview)),
                _ if (244.0..358.0).contains(&x) => Some(Action::Navigate(Page::Sessions)),
                _ if (358.0..490.0).contains(&x) => Some(Action::Navigate(Page::Health)),
                _ if (490.0..593.0).contains(&x) => Some(Action::Navigate(Page::Log)),
                _ => None,
            };
        }
        if Rect(self.right - 162., 78., 162., 37.).has(p) {
            return Some(Action::Export);
        }
        if page != Page::Overview || y < 134. {
            return None;
        }
        if Rect(self.body_right() - 150., 615., 133., 35.).has((x, y + scroll)) {
            return Some(Action::Navigate(Page::Sessions));
        }
        if y >= 134. {
            for i in 0..4 {
                if self.segment(i).has((x, y + scroll)) {
                    return Some(Action::Range(i));
                }
            }
        }
        None
    }
}
fn card(g: &Canvas, b: Rect) {
    g.fill(b, 16., CARD);
    g.border(b, 16., LINE)
}
impl View {
    pub fn pointer(&mut self, l: &Layout, p: Point) -> bool {
        if let Some(offset) = self.drag {
            let old = self.scroll;
            self.scroll = l.drag_to(p.1 - offset);
            return self.scroll != old;
        }
        let key = |(x, y): Point| {
            let a = l.left + 70.;
            let b = l.body_right() - 42.;
            let top = 394. - self.scroll;
            if self.filter.page == Page::Overview
                && self.dialog.is_none()
                && y >= 134.
                && Rect(a - 16., top - 10., b - a + 32., 146.).has((x, y))
            {
                let step = chart::SPAN[self.range] as f32 / (b - a);
                return (None, ((b - x) * step + 0.01).round() as i32);
            }
            let id = if self.filter.page == Page::Log {
                (y / 3.) as i32
            } else if self.filter.page == Page::Health {
                (x / 3.) as i32
            } else if y < 58. {
                (x / 10.) as i32
            } else {
                0
            };
            (self.hit(l, (x, y)), -10000 - id)
        };
        let old = self.mouse.map(key);
        let changed = old != Some(key(p));
        self.mouse = Some(p);
        changed
    }
    pub fn draw(&self, g: &Canvas, mut l: Layout) -> Result<()> {
        l.content = self.content();
        self.header(g, &l)?;
        let scroll = self.scroll.min(l.limit());
        l.top -= scroll;
        g.clip(Rect(0., 134., l.width, l.height - 134.), || {
            if self.filter.page != Page::Overview {
                return self.draw_page(g, &l);
            }
            self.metrics(g, &l)?;
            self.chart(g, &l)?;
            self.sessions(g, &l)
        })?;
        if let Some(thumb) = l.thumb(scroll) {
            g.fill(thumb, 4., if self.drag.is_some() { BLUE } else { 0x514967 });
        }
        if let Some(dialog) = &self.dialog {
            dialog.draw(self, g, &l)?;
        }
        Ok(())
    }
    fn header(&self, g: &Canvas, l: &Layout) -> Result<()> {
        let w = l.width;
        let hover = self.mouse.and_then(|m| self.hit(l, m));
        g.fill(Rect(0., 0., w, 58.), 0., 0x161420);
        g.fill(Rect(0., 57., w, 1.), 0., LINE);
        g.panel(Rect(25., 14., 30., 30.), 8., 0xB184FF, 0x6530E2)?;
        g.polygon(
            &[
                (43.75, 17.9),
                (31.6, 30.95),
                (38.38, 30.95),
                (36.25, 40.1),
                (48.4, 27.05),
                (41.62, 27.05),
            ],
            WHITE,
        )?;
        g.text(Rect(64., 7., 70., 42.), "Volt", 23, true, INK, Left)?;
        for (i, (x, key, name)) in [
            (152., "dashboard", "Обзор"),
            (258., "clock", "Сеансы"),
            (372., "heart", "Здоровье"),
            (505., "list", "Журнал"),
        ]
        .into_iter()
        .enumerate()
        {
            let color = if i == self.filter.page as usize {
                BLUE
            } else if self
                .mouse
                .is_some_and(|p| Rect(x - 10., 0., 100., 58.).has(p))
            {
                INK
            } else {
                SUB
            };
            icon(g, key, x, 20., 18., color)?;
            g.text(Rect(x + 26., 8., 87., 41.), name, 14, true, color, Left)?;
        }
        let (left, width) = [
            (148., 78.),
            (254., 87.),
            (368., 104.),
            (501., 87.),
            (w - 170., 26.),
        ][self.filter.page as usize];
        g.fill(Rect(left, 54., width, 3.), 1.5, BLUE);
        let status = if self.data.demo {
            "Демо"
        } else if self.data.error.is_some() {
            "Ошибка"
        } else if self.data.ready {
            "Запись"
        } else {
            "Запуск"
        };
        g.dot(
            (w - 238., 28.5),
            4.,
            if self.data.error.is_some() {
                0xFF96A9
            } else {
                GREEN
            },
        );
        g.text(Rect(w - 226., 9., 53., 39.), status, 13, false, SUB, Left)?;
        icon(
            g,
            "gear",
            w - 167.,
            19.,
            20.,
            if self.filter.page == Page::Settings {
                BLUE
            } else {
                SUB
            },
        )?;
        g.fill(Rect(w - 129., 18., 1., 22.), 0., LINE);
        for (i, a) in [Action::Close, Action::Maximize, Action::Minimize]
            .iter()
            .enumerate()
        {
            let x = w - 20.5 - 41. * i as f32;
            if Some(*a) == hover {
                g.fill(
                    Rect(x - 20., 9., 40., 39.),
                    7.,
                    if i == 0 { 0xC43B52 } else { 0x332D46 },
                )
            }
            let c = 0xCDC7E2;
            match i {
                0 => {
                    g.line((x - 5., 24.), (x + 5., 34.), 1.4, c);
                    g.line((x - 5., 34.), (x + 5., 24.), 1.4, c)
                }
                1 => {
                    if self.maximized {
                        g.border(Rect(x - 3., 22., 10., 10.), 0., c);
                        g.fill(Rect(x - 6., 25., 10., 10.), 0., 0x161420)
                    }
                    g.border(Rect(x - 5., 24., 11., 11.), 0., c)
                }
                _ => g.line((x - 5., 29.), (x + 5., 29.), 1., c),
            }
        }
        let x = l.left;
        let device = self
            .data
            .latest
            .device
            .as_deref()
            .unwrap_or(if self.data.ready {
                "Данные Windows"
            } else {
                ""
            });
        let (title, offset, subtitle) = match self.filter.page {
            Page::Overview => ("Аккумулятор", 191., device.to_owned()),
            Page::Sessions => (
                "Сеансы",
                119.,
                self.details.spent_mwh.map_or_else(
                    || "Время по сохранённым замерам".into(),
                    |mwh| {
                        format!(
                            "Расход {}{:.2} Вт ч   В среднем {:.2} Вт",
                            if self.details.estimated { "≈ " } else { "" },
                            mwh as f64 / 1000.,
                            self.details.mean_mw.unwrap_or_default() / 1000.
                        )
                        .replace('.', ",")
                    },
                ),
            ),
            Page::Health => ("Здоровье батареи", 260., device.to_owned()),
            Page::Log => (
                "Журнал измерений",
                278.,
                format!("Записей в выборке  {}", self.details.count),
            ),
            Page::Settings => ("Настройки", 162., "Volt  2.0".into()),
        };
        g.text(Rect(x, 73., offset, 47.), title, 27, true, INK, Left)?;
        if !subtitle.is_empty() {
            g.fill(Rect(x + offset, 89., 1., 18.), 0., LINE);
            g.text(
                Rect(x + offset + 15., 81., l.right - x - offset - 190., 34.),
                &subtitle,
                13,
                false,
                SUB,
                Left,
            )?;
        }
        let b = Rect(l.right - 162., 78., 162., 37.);
        if self.saving {
            return g.text(b, "Сохранение…", 14, true, BLUE, Middle);
        }
        g.fill(
            b,
            8.,
            if self.mouse.is_some_and(|m| b.has(m)) {
                0x8758F2
            } else {
                0x7746E8
            },
        );
        icon(g, "download", b.0 + 15., 87., 18., WHITE)?;
        g.text(
            Rect(b.0 + 41., 78., 121., 37.),
            "Экспорт отчёта",
            14,
            true,
            WHITE,
            Left,
        )
    }
    fn metrics(&self, g: &Canvas, l: &Layout) -> Result<()> {
        let x = l.left;
        let y = l.top + 80.;
        let split = (l.body_right() - x) * 0.46;
        let w = split - 8.;
        let hero = Rect(x, y, w, 166.);
        g.panel(hero, 16., 0x7F4BF0, 0x3C1E7F)?;
        g.clip(hero.inset(1.), || {
            for i in 0..17 {
                let n = i as f32;
                let path: Vec<_> = (0..=45)
                    .map(|j| {
                        let t = j as f32 / 45.;
                        let s = 1. - t;
                        let bez = |a, b, c, d| {
                            a * s * s * s + 3. * b * s * s * t + 3. * c * s * t * t + d * t * t * t
                        };
                        (
                            x + bez(w * 0.22, w * 0.58, w * 0.88, w + 40.),
                            y + bez(181. + n * 4., 124. + n * 5., 249. - n * 9., 110. - n * 6.),
                        )
                    })
                    .collect();
                g.stroke(&path, 1., rgba(0xE1CCFF, 30 - i))?;
            }
            Ok(())
        })?;
        let arc = |fraction: f32| -> Vec<Point> {
            (0..=120)
                .map(|i| {
                    let a = std::f32::consts::TAU * fraction * i as f32 / 120.;
                    (x + 89. + 59. * a.sin(), y + 83. - 59. * a.cos())
                })
                .collect()
        };
        g.stroke(&arc(1.), 9., rgba(WHITE, 54))?;
        let r = &self.data.latest;
        let health = self.filter.page == Page::Health;
        let smoothed = self.data.wear.estimate(r);
        let condition = smoothed.or_else(|| r.health());
        let progress = if health {
            condition
        } else {
            r.percent.map(f64::from)
        };
        if let Some(percent) = progress.map(|v| v.clamp(0., 100.)).filter(|v| *v > 0.) {
            g.stroke(&arc(percent as f32 / 100.), 9., WHITE)?;
        }
        let percent =
            |v: Option<f64>| v.map_or("—".into(), |x| format!("{x:.1}%").replace('.', ","));
        let level = if health {
            percent(condition)
        } else {
            format::pct(r.percent)
        };
        g.text(
            Rect(x + 24., y + 18., 130., 130.),
            &level,
            if health {
                28
            } else if level.len() > 3 {
                32
            } else {
                36
            },
            true,
            WHITE,
            Middle,
        )?;
        let label = x + 176.;
        icon(
            g,
            if health {
                "heart"
            } else if r.state == State::Charging {
                "bolt"
            } else if r.state.draining() {
                "drain"
            } else {
                "battery"
            },
            label,
            y + 45.,
            21.,
            WHITE,
        )?;
        let name = if health {
            "Здоровье"
        } else {
            r.state.name()
        };
        g.text(
            Rect(label + 28., y + 40., 145., 32.),
            name,
            if name.chars().count() > 9 { 18 } else { 21 },
            true,
            WHITE,
            Left,
        )?;
        let detail = if health {
            format!("Износ  {}", percent(condition.map(|h| (100. - h).max(0.))))
        } else {
            format::detail(&self.data)
        };
        g.text(
            Rect(label, y + 76., w - 184., 28.),
            &detail,
            if w < 390. || detail.chars().count() > 21 {
                13
            } else {
                15
            },
            true,
            WHITE,
            Left,
        )?;
        let stamp = if health {
            if smoothed.is_some() {
                "Медиана за неделю".into()
            } else {
                "От заводской ёмкости".into()
            }
        } else if self.data.error.is_some() {
            "Повтор записи через 15 с".into()
        } else if self.data.history_error.is_some() {
            "История неполная".into()
        } else if self.data.ready {
            format!("Замер в {}", r.time.format("%H:%M:%S"))
        } else {
            String::new()
        };
        g.text(
            Rect(label, y + 101., 182., 25.),
            &stamp,
            13,
            false,
            0xE3D8FF,
            Left,
        )?;
        let mx = x + split + 8.;
        let mw = l.body_right() - mx;
        card(g, Rect(mx, y, mw, 166.));
        g.fill(Rect(mx + 23., y + 82., mw - 46., 1.), 0., 0x322F46);
        let metrics = if health {
            [
                (
                    "battery",
                    "Полная сейчас",
                    format::value(r.full_mwh, "Вт ч"),
                    BLUE,
                ),
                (
                    "bolt",
                    "С завода",
                    format::value(r.design_mwh, "Вт ч"),
                    GREEN,
                ),
                (
                    "cycle",
                    "Циклы",
                    r.cycles.map_or("—".into(), |v| v.to_string()),
                    0x80B9FF,
                ),
                (
                    "pulse",
                    "Температура",
                    r.temperature_c
                        .map_or("—".into(), |v| format!("{v:.1} °C").replace('.', ",")),
                    0xFABC70,
                ),
            ]
        } else {
            [
                (
                    "battery",
                    "Запас энергии",
                    format::value(r.remaining_mwh, "Вт ч"),
                    BLUE,
                ),
                ("bolt", "Мощность", format::value(r.rate_mw, "Вт"), 0xFABC70),
                (
                    "pulse",
                    "Напряжение",
                    format::value(r.voltage_mv, "В"),
                    0x80B9FF,
                ),
                (
                    "heart",
                    "Здоровье",
                    condition.map_or_else(|| "—".into(), |v| format!("{v:.1}%").replace('.', ",")),
                    GREEN,
                ),
            ]
        };
        for (i, (key, name, value, c)) in metrics.into_iter().enumerate() {
            let px = mx + 23. + (i % 2) as f32 * (mw - 46.) / 2.;
            let py = y + 46. + (i / 2) as f32 * 73.;
            symbol(g, key, px, py, 36., c)?;
            g.text(
                Rect(px + 48., py - 26., 140., 23.),
                name,
                13,
                false,
                SUB,
                Left,
            )?;
            g.text(
                Rect(px + 48., py - 4., 146., 30.),
                &value,
                if mw < 440. && value.chars().count() > 10 {
                    18
                } else {
                    21
                },
                true,
                INK,
                Left,
            )?;
        }
        Ok(())
    }
    fn sessions(&self, g: &Canvas, l: &Layout) -> Result<()> {
        let x = l.left;
        let y = l.top + 547.;
        let w = l.body_right() - x;
        card(g, Rect(x, y, w, 155.));
        g.text(
            Rect(x + 23., y + 16., 234., 35.),
            "Последние сеансы",
            18,
            true,
            INK,
            Left,
        )?;
        g.text(
            Rect(l.body_right() - 144., y + 16., 92., 35.),
            "Все сеансы",
            14,
            true,
            BLUE,
            Right,
        )?;
        icon(g, "right", l.body_right() - 45., y + 24., 18., BLUE)?;
        if self.data.sessions.is_empty() {
            g.text(
                Rect(x + 23., y + 53., w - 46., 40.),
                "Здесь появятся сеансы при зарядке или работе от батареи.",
                14,
                false,
                SUB,
                Left,
            )?;
        }
        for (i, s) in self.data.sessions.iter().take(2).enumerate() {
            self.session_row(g, l, s, y + 76. + i as f32 * 44.)?;
        }
        Ok(())
    }
    fn session_row(
        &self,
        g: &Canvas,
        l: &Layout,
        s: &crate::analytics::Session,
        mid: f32,
    ) -> Result<()> {
        let x = l.left;
        let w = l.body_right() - x;
        let (key, mode, c) = if s.charging {
            ("bolt", "Зарядка", GREEN)
        } else {
            ("drain", "Разрядка", BLUE)
        };
        let date = format::period(s);
        let pct = format!("{}   →   {}", format::pct(s.from), format::pct(s.to));
        let duration = if s.start == s.end {
            "1 замер".into()
        } else {
            format::duration((s.end - s.start).num_seconds() as f64)
        };
        let state = if s.active {
            "Сейчас"
        } else if s.interrupted {
            "Прерван"
        } else {
            "Завершён"
        };

        let unit = (w - 138.) / 4.44;
        symbol(g, key, x + 23., mid, 32., c)?;
        g.text(
            Rect(x + 65., mid - 14., 100., 28.),
            mode,
            14,
            true,
            INK,
            Left,
        )?;
        g.text(
            Rect(x + 23. + unit * 1.1, mid - 14., unit * 1.56, 28.),
            &date,
            if date.chars().count() > 23 && unit < 165. {
                11
            } else {
                13
            },
            false,
            SUB,
            Left,
        )?;
        g.text(
            Rect(x + 23. + unit * 2.66, mid - 14., 115., 28.),
            &pct,
            14,
            true,
            INK,
            Left,
        )?;
        g.text(
            Rect(x + 23. + unit * 3.66, mid - 14., 92., 28.),
            &duration,
            14,
            true,
            INK,
            Left,
        )?;
        g.text(
            Rect(l.body_right() - 115., mid - 14., 92., 28.),
            state,
            13,
            true,
            if s.active { GREEN } else { SUB },
            Right,
        )?;
        Ok(())
    }
}
fn symbol(g: &Canvas, key: &str, x: f32, y: f32, size: f32, c: Color) -> Result<()> {
    g.fill(Rect(x, y - size / 2., size, size), 10., rgba(c, 31));
    icon(g, key, x + (size - 19.) / 2., y - 9.5, 19., c)
}
