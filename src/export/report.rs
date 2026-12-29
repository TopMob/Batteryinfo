use super::*;
use crate::analytics::{Sessions, health::Records};
use std::collections::BTreeMap;

#[derive(Default)]
struct Pack {
    key: Reading,
    records: Records,
    count: usize,
    first: Option<Reading>,
    last: Option<Reading>,
}
fn stamp(t: Moment) -> String {
    t.format("%Y-%m-%dT%T%:z").to_string()
}
fn n(v: Option<i32>) -> String {
    v.map_or("-".into(), |x| x.to_string())
}
fn decimal(v: Option<f64>) -> String {
    v.map_or("-".into(), |x| {
        format!("{x:.2}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .into()
    })
}
fn clean(v: Option<&str>) -> String {
    v.filter(|s| !s.trim().is_empty())
        .unwrap_or("-")
        .trim()
        .replace('|', "/")
        .replace(['\n', '\r', '\t'], " ")
}
pub(super) fn write(
    sel: &Selection,
    db: &History,
    out: &mut impl Write,
    rows: &mut impl Write,
) -> Result<()> {
    let mut packs: Vec<Pack> = Vec::new();
    let mut profiles = BTreeMap::new();
    let mut acc = Sessions::default();
    let mut total = 0;
    let mut count = 0;
    let mut breaks = 0;
    let mut first = None;
    let mut last: Option<Reading> = None;
    let mut skipped = false;
    db.visit::<Box<dyn std::error::Error>>(sel.start, sel.end, |mut r| {
        total += 1;
        if !sel.includes(&r) {
            skipped = true;
            return Ok(());
        }
        let index = packs
            .iter()
            .position(|p| p.key.same_pack(&r))
            .unwrap_or_else(|| {
                packs.push(Pack {
                    key: r.clone(),
                    ..Default::default()
                });
                packs.len() - 1
            });
        let p = &mut packs[index];
        p.records.add(&r);
        if matches!(r.full_mwh, Some(1..)) {
            p.first.get_or_insert_with(|| r.clone());
            p.last = Some(r.clone());
            p.count += 1;
        }
        let next = profiles.len() + 1;
        let id = profiles
            .entry((index + 1, r.full_mwh, r.cycles))
            .or_insert(next);
        let mut gap = String::new();
        if r.break_before {
            gap.push('R')
        }
        if skipped {
            gap.push('F')
        }
        if let Some(old) = &last {
            if r.time - old.time > Duration::seconds(90) || r.time < old.time {
                gap.push('T')
            }
            if !old.same_pack(&r) {
                gap.push('B')
            }
            if !gap.is_empty() {
                breaks += 1
            }
        }
        r.break_before = !gap.is_empty();
        if gap.is_empty() {
            gap.push('0')
        }
        let code = match r.state {
            State::Charging => "C",
            State::Discharging => "D",
            State::OnBattery => "B",
            State::PluggedIn => "P",
            State::Full => "F",
            State::NoBattery => "N",
            State::Unknown => "U",
        };
        writeln!(
            rows,
            "{}|{id}|{code}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{gap}",
            stamp(r.time),
            n(r.percent),
            n(r.remaining_mwh),
            n(r.rate_mw),
            n(r.voltage_mv),
            decimal(r.temperature_c),
            n(r.online.map(i32::from)),
            n(r.seconds),
            u8::from(r.critical),
            u8::from(r.event)
        )?;
        acc.push(&r, index + 1);
        first.get_or_insert(r.time);
        last = Some(r);
        skipped = false;
        count += 1;
        Ok(())
    })?;
    rows.flush()?;
    let Some(last) = last else {
        return Err("Нет подходящих записей.".into());
    };
    let modes = [
        "зарядка",
        "разрядка и работа от батареи",
        "от сети",
        "прочее",
    ]
    .into_iter()
    .zip(sel.modes)
    .filter_map(|(name, on)| on.then_some(name))
    .collect::<Vec<_>>()
    .join(", ");
    let period = match (sel.start, sel.end) {
        (Some(a), Some(b)) => format!("{} — {}", stamp(a), stamp(b)),
        _ => "Вся история".into(),
    };
    writeln!(
        out,
        "Volt — журнал батареи ноутбука под Windows\nПериод — {period}. Фильтр — {modes}.\nВ выборке {count} из {total} записей. Первая {}, последняя {}. Разрывов между строками {breaks}.",
        stamp(first.unwrap()),
        stamp(last.time)
    )?;
    writeln!(
        out,
        "Плановый шаг 60 с. Дополнительные события меняют шаг. Время местное со смещением UTC. Длительности считай по времени строк, среднюю мощность взвешивай по длительности. Пропуски не заполняй. Дефис означает отсутствие данных.\nC — зарядка, D — разрядка, B — работа от батареи, P — сеть, F — полный заряд, N — нет батареи, U — неизвестно.\n\n[Наблюдаемые интервалы]\nОдиночная точка не измеряет длительность. B объединён с D. switch — смена режима, gap — разрыв, limit — конец выборки."
    )?;
    let sessions = acc.finish();
    for charge in [false, true] {
        let mut energy = crate::analytics::energy::Consumption::default();
        let mut ms = 0;
        let mut measured = 0;
        let mut singles = 0;
        for s in sessions.iter().filter(|s| s.charging == charge) {
            if s.start == s.end {
                singles += 1
            } else {
                energy.observe(s);
                measured += 1;
                ms += (s.end - s.start).num_milliseconds()
            }
        }
        let duration = if measured > 0 {
            format!("{:.0} с", ms as f64 / 1000.)
        } else {
            "недостаточно данных".into()
        };
        writeln!(
            out,
            "{} — {duration}. Измеренных интервалов {measured}, одиночных точек {singles}.",
            if charge {
                "Зарядка"
            } else {
                "Разрядка"
            }
        )?;
        if let Some((mwh, mw)) = energy.totals() {
            writeln!(
                out,
                "Энергия {}{:.3} Вт ч, средняя мощность {:.2} Вт.",
                if energy.estimated { "≈ " } else { "" },
                mwh / 1000.,
                mw / 1000.
            )?;
        }
    }
    writeln!(
        out,
        "battery|state|start|end|duration_s|from_pct|to_pct|from_mWh|to_mWh|end_reason"
    )?;
    for s in sessions.iter().rev() {
        let reason = if s.interrupted || s.active && skipped {
            "gap"
        } else if s.active {
            "limit"
        } else {
            "switch"
        };
        writeln!(
            out,
            "{}|{}|{}|{}|{:.0}|{}|{}|{}|{}|{reason}",
            s.battery,
            if s.charging { "C" } else { "D" },
            stamp(s.start),
            stamp(s.end),
            (s.end - s.start).num_milliseconds() as f64 / 1000.,
            n(s.from),
            n(s.to),
            n(s.start_mwh),
            n(s.end_mwh)
        )?;
    }
    writeln!(
        out,
        "\n[Батареи и изменение ёмкости]\nГруппировка по модели, производителю, химии и заводской ёмкости. Изменения полной ёмкости контроллера могут быть связаны с калибровкой. health_pct = 100 × full_mWh / design_mWh. delta_pp — разница в процентных пунктах.\nbattery|model|maker|chemistry|design_mWh|samples|first|last|first_full_mWh|last_full_mWh|delta_mWh|first_health_pct|last_health_pct|delta_pp"
    )?;
    for (i, p) in packs.iter().enumerate() {
        let r = &p.key;
        let a = p.first.as_ref();
        let b = p.last.as_ref();
        let date = |v: Option<&Reading>| v.map_or("-".into(), |r| stamp(r.time));
        let x = a.and_then(|r| r.full_mwh);
        let y = b.and_then(|r| r.full_mwh);
        let h = a.and_then(Reading::health);
        let k = b.and_then(Reading::health);
        writeln!(
            out,
            "{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
            i + 1,
            clean(r.device.as_deref()),
            clean(r.manufacturer.as_deref()),
            clean(r.chemistry.as_deref()),
            n(r.design_mwh),
            p.count,
            date(a),
            date(b),
            n(x),
            n(y),
            n(y.zip(x).filter(|_| p.count > 1).map(|(b, a)| b - a)),
            decimal(h),
            decimal(k),
            decimal(k.zip(h).filter(|_| p.count > 1).map(|(b, a)| b - a))
        )?;
    }
    writeln!(
        out,
        "\n[Минимум и максимум за выбранный период с учётом фильтра]\nВремя первого достижения среди сохранённых замеров.\nbattery|metric|min_value|min_time|max_value|max_time"
    )?;
    for (i, p) in packs.iter().enumerate() {
        for (key, pair) in ["pct", "remaining_mWh", "full_mWh"]
            .into_iter()
            .zip(p.records.0)
        {
            write!(out, "{}|{key}", i + 1)?;
            for point in pair {
                if let Some(v) = point {
                    write!(out, "|{}|{}", v.value, stamp(v.time))?
                } else {
                    write!(out, "|-|-")?
                }
            }
            writeln!(out)?;
        }
    }
    writeln!(
        out,
        "\n[Профили]\nprofile|battery|full_mWh|health_pct|cycles|wear_pct"
    )?;
    for ((pack, full, cycles), id) in profiles {
        let health = full
            .filter(|x| *x > 0)
            .zip(packs[pack - 1].key.design_mwh.filter(|x| *x > 0))
            .map(|(f, d)| 100. * f as f64 / d as f64);
        writeln!(
            out,
            "{id}|{pack}|{}|{}|{}|{}",
            n(full),
            decimal(health),
            n(cycles),
            decimal(health.map(|h| (100. - h).max(0.)))
        )?;
    }
    writeln!(
        out,
        "\n[Замеры по времени]\npower_mW — мощность со знаком, плюс при зарядке. ac — сеть, critical — критический заряд, event — событие. runtime_s — оценка Windows в секундах. gap — разрыв перед замером, R — перезапуск, F — фильтр, T — пауза свыше 90 с или откат часов, B — смена батареи, 0 — нет разрыва.\ntime|profile|state|pct|remaining_mWh|power_mW|voltage_mV|temp_C|ac|runtime_s|critical|event|gap"
    )?;
    Ok(())
}
