use crate::{analytics::Session, app::Dashboard, domain::State};
use chrono::{DateTime, Datelike, FixedOffset};

pub fn pct(n: Option<i32>) -> String {
    n.map_or_else(|| "—".into(), |v| format!("{v}%"))
}
pub fn value(n: Option<i32>, unit: &str) -> String {
    n.map_or_else(
        || "—".into(),
        |v| {
            let sign = if unit == "Вт" && v > 0 { "+" } else { "" };
            format!("{sign}{:.2} {unit}", v as f64 / 1000.)
                .replace('.', ",")
                .replace('-', "−")
        },
    )
}
pub fn date(t: DateTime<FixedOffset>) -> String {
    let months = [
        "янв", "фев", "мар", "апр", "май", "июн", "июл", "авг", "сен", "окт", "ноя", "дек",
    ];
    format!("{} {}", t.day(), months[t.month0() as usize])
}
pub fn period(s: &Session) -> String {
    let other = if s.start.date_naive() != s.end.date_naive() {
        format!("{} ", date(s.end))
    } else {
        String::new()
    };
    format!(
        "{}   {} – {other}{}",
        date(s.start),
        s.start.format("%H:%M"),
        s.end.format("%H:%M")
    )
}
pub fn duration(seconds: f64) -> String {
    let minutes = (seconds / 60.).round_ties_even() as i64;
    if seconds < 60. {
        "< 1 мин".into()
    } else if minutes >= 60 {
        format!("{} ч {:02} мин", minutes / 60, minutes % 60)
    } else {
        format!("{minutes} мин")
    }
}
pub fn detail(d: &Dashboard) -> String {
    let r = &d.latest;
    match r.state {
        State::Full => "Питание от сети".into(),
        State::PluggedIn => "Без зарядки".into(),
        State::NoBattery => "Проверьте подключение".into(),
        State::Unknown => "Ожидание данных".into(),
        _ if d.quality == crate::analytics::adaptive::Quality::Stalled => "Заряд не растёт".into(),
        _ if r.critical => "Критический заряд".into(),
        _ if d.eta.is_some() => format!(
            "{}  ≈  {}",
            if r.state == State::Charging {
                "До 100%"
            } else {
                "Осталось"
            },
            duration(d.eta.unwrap())
        ),
        _ if d
            .sessions
            .first()
            .is_some_and(|s| s.active && s.charging == (r.state == State::Charging)) =>
        {
            format!(
                "С начала  {}",
                duration((r.time - d.sessions[0].start).num_seconds() as f64)
            )
        }
        _ => "Прогноз недоступен".into(),
    }
}
