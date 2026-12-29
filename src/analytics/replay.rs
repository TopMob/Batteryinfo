//! Local walk-forward audit of a Volt TXT. Never touches the installed database.
use super::{Forecast, Recent, adaptive::Predictor};
use crate::domain::{Reading, State};
use std::collections::BTreeMap;

fn parse(text: &str) -> Vec<Reading> {
    let mut profiles = BTreeMap::new();
    let mut rows = Vec::new();
    for line in text.lines() {
        let f: Vec<_> = line.split('|').collect();
        if f.len() == 6 && f[0].parse::<usize>().is_ok() {
            profiles.insert(f[0], (f[1], f[2].parse::<i32>().ok()));
        } else if f.len() == 13
            && let Ok(time) = chrono::DateTime::parse_from_rfc3339(f[0])
        {
            let (device, full_mwh) = profiles[f[1]];
            rows.push(Reading {
                time,
                state: match f[2] {
                    "D" => State::Discharging,
                    "B" => State::OnBattery,
                    "C" => State::Charging,
                    "F" => State::Full,
                    "P" => State::PluggedIn,
                    _ => State::Unknown,
                },
                percent: f[3].parse().ok(),
                remaining_mwh: f[4].parse().ok(),
                rate_mw: f[5].parse().ok(),
                online: match f[8] {
                    "0" => Some(false),
                    "1" => Some(true),
                    _ => None,
                },
                seconds: f[9].parse().ok(),
                event: f[11] == "1",
                break_before: f[12] != "0",
                device: Some(device.to_owned()),
                full_mwh,
                ..Default::default()
            });
        }
    }
    assert!(rows.windows(2).all(|p| p[0].time <= p[1].time));
    assert!(!rows.is_empty());
    rows
}
// Interpolate the first crossing inside a continuous segment. Future data
// is used only to score a frozen prediction, never as a feature.
fn crossing(rows: &[Reading], target: f64) -> Option<f64> {
    let first = &rows[0];
    let sign = if first.state == State::Charging {
        1.
    } else {
        -1.
    };
    for pair in rows.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        if !b.linked(a) || a.state != b.state || a.full_mwh != b.full_mwh || a.online != b.online {
            return None;
        }
        let (x, y) = (f64::from(a.remaining_mwh?), f64::from(b.remaining_mwh?));
        if (target - y) * sign <= 0. && (y - x) * sign > 0. {
            return Some(
                (a.time - first.time).num_seconds() as f64
                    + (b.time - a.time).num_seconds() as f64 * (target - x) / (y - x),
            );
        }
    }
    None
}
#[test]
#[ignore = "set VOLT_REPORT to an exported Volt TXT"]
fn compare() {
    let path = std::env::var("VOLT_REPORT").unwrap();
    let rows = if path == "@snapshot" {
        let db = crate::storage::History::reader().unwrap();
        let mut rows = Vec::new();
        db.visit::<rusqlite::Error>(None, None, |r| {
            rows.push(r);
            Ok(())
        })
        .unwrap();
        rows
    } else {
        parse(&std::fs::read_to_string(path).unwrap())
    };
    assert!(!rows.is_empty());
    let mut old = Forecast::default();
    let mut recent = Recent::default();
    let mut model = Predictor::default();
    let mut cold = Predictor::default();
    let mut scores = BTreeMap::<(&str, &str), Vec<f64>>::new();
    let mut possible = BTreeMap::<&str, usize>::new();
    for (i, r) in rows.iter().enumerate() {
        recent.push(r);
        let baseline = recent.estimate(r, old.update(r));
        model.update(r, true);
        cold.update(r, false);
        let (Some(start), Some(full)) = (r.remaining_mwh.map(f64::from), r.full_mwh.map(f64::from))
        else {
            continue;
        };
        let charge = r.state == State::Charging;
        if !charge && !r.state.draining() {
            continue;
        }
        let remaining = if charge { full - start } else { start };
        if remaining <= 0. {
            continue;
        }
        let targets = if charge {
            vec![
                ("charge+5", start + 0.05 * full),
                ("charge to 95", 0.95 * full),
            ]
        } else {
            vec![
                ("drain-2", start - 0.02 * full),
                ("drain-5", start - 0.05 * full),
                ("drain-10", start - 0.1 * full),
            ]
        };
        for (key, target) in targets {
            if charge && target <= start {
                continue;
            }
            let Some(actual) = crossing(&rows[i..], target) else {
                continue;
            };
            *possible.entry(key).or_default() += 1;
            let (Some(old_eta), Some(projection), Some(rate)) =
                (baseline, model.projection, r.rate_mw)
            else {
                continue;
            };
            if rate == 0 || (rate > 0) != charge {
                continue;
            }
            let energy = (target - start).abs();
            let ratio = energy / remaining;
            let mut add = |name, seconds: f64| {
                scores
                    .entry((key, name))
                    .or_default()
                    .push((seconds - actual) / 60.)
            };
            add("instant", energy * 3600. / f64::from(rate).abs());
            add("old", old_eta * ratio);
            add("new", projection.to(target));
            if let Some(p) = cold.projection {
                add("cold", p.to(target));
            }
            if !charge && let Some(s) = r.seconds.filter(|v| *v > 0) {
                add("Windows", f64::from(s) * ratio);
                add("new paired Windows", projection.to(target));
            }
            if !charge && i >= rows.len() * 3 / 4 {
                add("tail-old", old_eta * ratio);
                add("tail-new", projection.to(target));
            }
        }
    }
    println!("{} rows, eligible {possible:?}", rows.len());
    for (key, mut errors) in scores {
        let n = errors.len() as f64;
        let bias = errors.iter().sum::<f64>() / n;
        for v in &mut errors {
            *v = v.abs();
        }
        errors.sort_by(f64::total_cmp);
        let mae = errors.iter().sum::<f64>() / n;
        println!(
            "{key:?} n={n} MAE={mae:.3} median={:.3} bias={bias:.3} p90={:.3}",
            (errors[(errors.len() - 1) / 2] + errors[errors.len() / 2]) * 0.5,
            errors[errors.len() * 9 / 10]
        );
    }
}
