use super::pages::Button;
use super::*;
use crate::export::Selection;
use chrono::{Datelike, Duration, Months};
pub enum Dialog {
    Calendar(NaiveDate),
    Export(Options),
}
pub struct Options {
    pub count: Option<std::result::Result<i64, String>>,
    pub csv: bool,
    pub modes: [bool; 4],
    pub span: usize,
    pub dates: [String; 2],
    pub edit: Option<usize>,
    pub replace: bool,
}
impl Options {
    pub fn new(day: NaiveDate) -> Self {
        Self {
            count: None,
            csv: false,
            modes: [true; 4],
            span: 0,
            dates: [
                day.format("%d.%m.%Y 00:00").to_string(),
                day.format("%d.%m.%Y 23:59").to_string(),
            ],
            edit: None,
            replace: false,
        }
    }
    pub fn input(&mut self, c: char) {
        if let Some(i) = self.edit {
            let s = &mut self.dates[i];
            if self.replace {
                s.clear();
                self.replace = false;
            }
            if c == '\u{8}' {
                s.pop();
                return;
            }
            if c.is_ascii_digit() && s.len() < 16 {
                match s.len() {
                    2 | 5 => s.push('.'),
                    10 => s.push(' '),
                    13 => s.push(':'),
                    _ => {}
                }
                s.push(c);
            }
        }
    }
    pub fn selection(&self, v: &View) -> std::result::Result<Selection, String> {
        let now = if v.data.demo {
            v.data.now()
        } else {
            chrono::Local::now().fixed_offset()
        };
        Selection::new(now, self.span, self.modes, self.csv, &self.dates).map_err(|e| e.to_string())
    }
}
impl Dialog {
    fn bounds(&self, l: &Layout) -> Rect {
        let (w, h) = match self {
            Self::Calendar(_) => (350., 380.),
            Self::Export(o) => (548., if o.span == 4 { 482. } else { 420. }),
        };
        Rect((l.width - w) / 2., (l.height - h) / 2., w, h)
    }
    pub(super) fn buttons(&self, l: &Layout) -> Vec<Button> {
        let Rect(x, y, w, h) = self.bounds(l);
        let mut out = vec![];
        match self {
            Self::Calendar(day) => {
                out.push(Button::new(
                    Rect(x + 20., y + 17., 36., 32.),
                    "‹",
                    Action::Month(-1),
                ));
                out.push(Button::new(
                    Rect(x + w - 56., y + 17., 36., 32.),
                    "›",
                    Action::Month(1),
                ));
                let first = day.with_day(1).unwrap();
                for i in 0..42 {
                    let date = first
                        + Duration::days(i - i64::from(first.weekday().num_days_from_monday()));
                    if date.month() == day.month() {
                        out.push(Button(
                            Rect(
                                x + 21. + (i % 7) as f32 * 44.,
                                y + 90. + (i / 7) as f32 * 37.,
                                42.,
                                35.,
                            ),
                            date.day().to_string(),
                            Action::Pick(date),
                            date == *day,
                            true,
                        ));
                    }
                }
                out.push(Button::new(
                    Rect(x + 115., y + 325., 120., 36.),
                    "Отмена",
                    Action::Cancel,
                ));
            }
            Self::Export(o) => {
                for (i, s) in ["Отчёт для ИИ (TXT)", "Таблица (CSV)"].iter().enumerate()
                {
                    out.push(Button(
                        Rect(x + 24. + i as f32 * 250., y + 48., 250., 40.),
                        s.to_string(),
                        Action::Format(i == 1),
                        o.csv == (i == 1),
                        true,
                    ));
                }
                for (i, s) in ["24 часа", "48 часов", "7 дней", "Всё время", "Свой период"]
                    .iter()
                    .enumerate()
                {
                    out.push(Button(
                        Rect(x + 24. + i as f32 * 100., y + 161., 100., 38.),
                        s.to_string(),
                        Action::Span(i),
                        o.span == i,
                        true,
                    ));
                }
                if o.span == 4 {
                    for i in 0..2 {
                        out.push(Button(
                            Rect(x + 24. + 260. * i as f32, y + 239., 240., 39.),
                            o.dates[i].clone(),
                            Action::Edit(i),
                            o.edit == Some(i),
                            true,
                        ));
                    }
                }
                for (i, s) in ["Зарядка", "Разрядка", "От сети", "Прочее"]
                    .iter()
                    .enumerate()
                {
                    out.push(Button(
                        Rect(x + 24. + i as f32 * 126., y + h - 130., 120., 34.),
                        format!("{}  {s}", if o.modes[i] { "✓" } else { "□" }),
                        Action::Toggle(i),
                        o.modes[i],
                        true,
                    ));
                }
                out.push(Button::new(
                    Rect(x + w - 235., y + h - 59., 92., 38.),
                    "Отмена",
                    Action::Cancel,
                ));
                out.push(Button(
                    Rect(x + w - 134., y + h - 59., 110., 38.),
                    "Сохранить".into(),
                    Action::Save,
                    false,
                    matches!(o.count, Some(Ok(1..))),
                ));
            }
        }
        out
    }
    pub(super) fn draw(&self, v: &View, g: &Canvas, l: &Layout) -> Result<()> {
        g.fill(Rect(0., 0., l.width, l.height), 0., rgba(0x090812, 185));
        let b = self.bounds(l);
        card(g, b);
        let Rect(x, y, w, h) = b;
        let label = |dy, text: &str, bold| {
            g.text(
                Rect(x + 24., y + dy, w - 48., 27.),
                text,
                if bold { 15 } else { 13 },
                bold,
                if bold { INK } else { SUB },
                Left,
            )
        };
        match self {
            Self::Calendar(day) => {
                let name = [
                    "Январь",
                    "Февраль",
                    "Март",
                    "Апрель",
                    "Май",
                    "Июнь",
                    "Июль",
                    "Август",
                    "Сентябрь",
                    "Октябрь",
                    "Ноябрь",
                    "Декабрь",
                ][day.month0() as usize];
                g.text(
                    Rect(x + 60., y + 17., w - 120., 32.),
                    &format!("{name} {}", day.year()),
                    17,
                    true,
                    INK,
                    Middle,
                )?;
                for (i, name) in ["Пн", "Вт", "Ср", "Чт", "Пт", "Сб", "Вс"]
                    .iter()
                    .enumerate()
                {
                    g.text(
                        Rect(x + 21. + 44. * i as f32, y + 53., 42., 36.),
                        name,
                        13,
                        true,
                        SUB,
                        Middle,
                    )?;
                }
            }
            Self::Export(o) => {
                label(14., "Формат файла", true)?;
                label(
                    93.,
                    if o.csv {
                        "Исходные замеры для таблиц. UTF-8, разделитель — запятая."
                    } else {
                        "Сводка, сеансы, рекорды и замеры в одном файле для чата с ИИ."
                    },
                    false,
                )?;
                label(129., "Период", true)?;
                label(
                    204.,
                    match o.span {
                        4 => "Введите даты и время цифрами. Последняя минута включена.",
                        3 => "Все сохранённые записи с начала наблюдений.",
                        _ => "Период отсчитывается от момента экспорта.",
                    },
                    false,
                )?;
                label(h - 165., "Режимы питания", true)?;
                g.fill(Rect(x, y + h - 78., w, 1.), 0., LINE);
                let status = match &o.count {
                    Some(Ok(0)) => "Нет подходящих записей".into(),
                    Some(Ok(n)) => format!("Записей в отчёте  {n}"),
                    Some(Err(e)) => e.clone(),
                    None => "Подсчёт записей…".into(),
                };
                g.text(
                    Rect(x + 24., y + h - 61., w - 266., 42.),
                    &status,
                    if status.chars().count() > 36 { 11 } else { 13 },
                    false,
                    if matches!(o.count, Some(Err(_))) {
                        0xFF96A9
                    } else {
                        SUB
                    },
                    Left,
                )?;
            }
        }
        for b in self.buttons(l) {
            b.render(g, v.mouse)?;
        }
        Ok(())
    }
}
impl View {
    pub fn count_demo(&mut self) {
        if let Some(Dialog::Export(o)) = &self.dialog {
            let count = o.selection(self).and_then(|s| {
                s.count(&crate::app::queries::demo_db(&self.data.rows))
                    .map_err(|e| e.to_string())
            });
            if let Some(Dialog::Export(o)) = &mut self.dialog {
                o.count = Some(count);
            }
        }
    }
    pub fn today(&self) -> NaiveDate {
        if self.data.demo {
            self.data.now().date_naive()
        } else {
            chrono::Local::now().date_naive()
        }
    }
    pub fn change(&mut self, a: Action) -> bool {
        let mut refresh = false;
        match a {
            Action::Navigate(page) => {
                self.filter.page = page;
                self.filter.index = 0;
                refresh = true;
            }
            Action::Day(day) => {
                self.filter.day = day;
                self.filter.index = 0;
                refresh = true;
            }
            Action::Mode(mode) => {
                self.filter.mode = mode;
                self.filter.index = 0;
                refresh = true;
            }
            Action::Period(period) => {
                self.filter.period = period;
                self.filter.index = 0;
                refresh = true;
            }
            Action::Index(i) => {
                self.filter.index = i;
                refresh = true;
            }
            Action::Range(i) => self.range = i,
            Action::Calendar => {
                self.dialog = Some(Dialog::Calendar(
                    self.filter.day.unwrap_or_else(|| self.today()),
                ))
            }
            Action::Export if !self.saving => {
                self.dialog = Some(Dialog::Export(Options::new(self.today())))
            }
            Action::Cancel => self.dialog = None,
            Action::Month(delta) => {
                if let Some(Dialog::Calendar(day)) = &mut self.dialog {
                    let next = if delta < 0 {
                        day.checked_sub_months(Months::new(1))
                    } else {
                        day.checked_add_months(Months::new(1))
                    };
                    if let Some(next) = next
                        && (1..=9999).contains(&next.year())
                    {
                        *day = next;
                    }
                }
            }
            Action::Pick(day) => {
                self.dialog = None;
                return self.change(Action::Day(Some(day)));
            }
            _ => {
                if let Some(Dialog::Export(o)) = &mut self.dialog {
                    match a {
                        Action::Format(csv) => o.csv = csv,
                        Action::Span(i) => {
                            o.span = i;
                            o.edit = None;
                        }
                        Action::Edit(i) => {
                            o.edit = Some(i);
                            o.replace = true;
                        }
                        Action::Toggle(i) => o.modes[i] = !o.modes[i],
                        _ => {}
                    }
                }
            }
        }
        if refresh {
            self.scroll = 0.;
            self.details = Details::default();
            self.ticket += 1;
        }
        refresh
    }
    pub fn demo_page(&mut self, page: Page) {
        self.change(Action::Navigate(page));
        self.details = self
            .filter
            .fetch(
                &crate::app::queries::demo_db(&self.data.rows),
                &self.data.latest,
            )
            .unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn log_page_calendar_and_modal_input() {
        let mut v = View {
            data: Dashboard::demo(),
            ..Default::default()
        };
        v.demo_page(Page::Log);
        let l = v.layout(875., 555.);
        assert_eq!(v.hit(&l, (770., 170.)), Some(Action::Index(1)));
        assert_eq!(v.hit(&l, (122., 170.)), Some(Action::Calendar));
        v.change(Action::Calendar);
        assert!(v.hit(&l, (182., 30.)).is_none());
        let today = v.today();
        v.change(Action::Pick(today));
        assert_eq!(v.filter.day, Some(today));
        assert!(v.dialog.is_none());
        v.change(Action::Export);
        v.change(Action::Span(4));
        v.change(Action::Edit(0));
        let Some(Dialog::Export(o)) = &mut v.dialog else {
            panic!()
        };
        for c in "281220260901".chars() {
            o.input(c)
        }
        assert_eq!(o.dates[0], "28.12.2026 09:01");
        let Some(Dialog::Export(o)) = &v.dialog else {
            panic!()
        };
        assert!(o.selection(&v).is_ok());
    }
}
