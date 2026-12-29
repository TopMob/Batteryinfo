mod report;
use crate::{
    domain::{Reading, State},
    storage::History,
};
use chrono::{DateTime, Duration, FixedOffset, Local, NaiveDateTime, TimeZone};
use std::{
    fs::{self, File},
    io::{BufWriter, Seek, Write},
    os::windows::fs::OpenOptionsExt,
    path::Path,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
type Moment = DateTime<FixedOffset>;
#[derive(Clone)]
pub struct Selection {
    pub csv: bool,
    pub modes: [bool; 4],
    pub start: Option<Moment>,
    pub end: Option<Moment>,
}
impl Selection {
    pub fn new(
        now: Moment,
        span: usize,
        modes: [bool; 4],
        csv: bool,
        dates: &[String; 2],
    ) -> Result<Self> {
        if !modes.contains(&true) {
            return Err("Выберите хотя бы один режим питания.".into());
        }
        let parse = |s: &str| -> Result<Moment> {
            if s.len() != 16 {
                return Err("Укажите обе даты и время.".into());
            }
            let date = NaiveDateTime::parse_from_str(s, "%d.%m.%Y %H:%M")
                .map_err(|_| "Укажите дату и время в формате ДД.ММ.ГГГГ ЧЧ:ММ.")?;
            Ok(Local
                .from_local_datetime(&date)
                .single()
                .ok_or("Укажите однозначное местное время.")?
                .fixed_offset())
        };
        let (start, end) = match span {
            0..=2 => (Some(now - Duration::hours([24, 48, 168][span])), Some(now)),
            3 => (None, None),
            _ => {
                let a = parse(&dates[0])?;
                let b = parse(&dates[1])?;
                if b < a {
                    return Err("Конец периода указан раньше начала.".into());
                }
                (
                    Some(a),
                    Some(b + Duration::minutes(1) - Duration::nanoseconds(100)),
                )
            }
        };
        Ok(Self {
            csv,
            modes,
            start,
            end,
        })
    }
    pub fn count(&self, db: &History) -> rusqlite::Result<i64> {
        Ok(db
            .counts(self.start, self.end)?
            .into_iter()
            .filter(|(state, _)| self.accepts(*state))
            .map(|(_, n)| n)
            .sum())
    }
    fn includes(&self, r: &Reading) -> bool {
        self.accepts(r.state)
    }
    fn accepts(&self, state: State) -> bool {
        self.modes[match state {
            State::Charging => 0,
            State::Discharging | State::OnBattery => 1,
            State::Full | State::PluggedIn => 2,
            _ => 3,
        }]
    }
    pub fn save(&self, db: &History, path: &Path) -> Result<()> {
        let ext = if self.csv { "csv" } else { "txt" };
        if !path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case(ext))
        {
            return Err(format!("Выберите файл .{ext}").into());
        }
        let tmp = path.with_file_name(format!(
            ".volt-{}-{}.tmp",
            std::process::id(),
            Local::now().timestamp_micros()
        ));
        let mut output = BufWriter::new(File::create_new(&tmp)?);
        let write = || -> Result<()> {
            if self.csv {
                self.csv(db, &mut output)?;
            } else {
                let mut table = File::options()
                    .create_new(true)
                    .read(true)
                    .write(true)
                    .custom_flags(0x04000000)
                    .open(tmp.with_extension("rows"))?; // FILE_FLAG_DELETE_ON_CLOSE
                report::write(
                    self,
                    db,
                    &mut output,
                    &mut BufWriter::with_capacity(65536, &mut table),
                )?;
                table.rewind()?;
                std::io::copy(&mut table, &mut output)?;
            }
            output.flush()?;
            output.get_ref().sync_all()?;
            drop(output);
            fs::rename(&tmp, path)?;
            Ok(())
        };
        let result = write();
        if result.is_err() {
            let _ = fs::remove_file(tmp);
        }
        result
    }
    fn csv(&self, db: &History, out: &mut impl Write) -> Result<()> {
        write!(
            out,
            "\u{feff}Timestamp,State,Percent,Remaining_mWh,Full_mWh,Design_mWh,Health_percent,Rate_mW,Voltage_mV,Cycles,Temperature_C,Online,Device,Manufacturer,Chemistry,Remaining_seconds,Critical,BreakBefore,IsEvent\r\n"
        )?;
        let mut any = false;
        let mut gap = false;
        db.visit::<Box<dyn std::error::Error>>(self.start, self.end, |r| {
            if !self.includes(&r) {
                gap = true;
                return Ok(());
            }
            let flag = |b| if b { "True" } else { "False" };
            let n = |v: Option<i32>| v.map_or(String::new(), |x| x.to_string());
            write!(
                out,
                "{}.{:07}{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}\r\n",
                r.time.format("%Y-%m-%dT%T"),
                r.time.timestamp_subsec_nanos() / 100,
                r.time.format("%:z"),
                r.state.db(),
                n(r.percent),
                n(r.remaining_mwh),
                n(r.full_mwh),
                n(r.design_mwh),
                r.health().map_or(String::new(), |h| format!("{h:.2}")),
                n(r.rate_mw),
                n(r.voltage_mv),
                n(r.cycles),
                r.temperature_c.map_or(String::new(), |t| t.to_string()),
                r.online.map_or("", flag),
                quote(r.device.as_deref()),
                quote(r.manufacturer.as_deref()),
                quote(r.chemistry.as_deref()),
                n(r.seconds),
                flag(r.critical),
                flag(gap || r.break_before),
                flag(r.event)
            )?;
            any = true;
            gap = false;
            Ok(())
        })?;
        if !any {
            return Err("Нет подходящих записей.".into());
        }
        Ok(())
    }
}
fn quote(s: Option<&str>) -> String {
    let Some(s) = s else { return String::new() };
    let prefix = if s.trim_start().starts_with(['=', '+', '-', '@']) {
        "'"
    } else {
        ""
    };
    format!("\"{prefix}{}\"", s.replace('"', "\"\""))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inclusive_minute_and_invalid_filters() {
        let date = "28.12.2026 09:15".to_string();
        let dates = [date.clone(), date];
        let now = Local::now().fixed_offset();
        let s = Selection::new(now, 4, [true; 4], false, &dates).unwrap();
        assert_eq!(
            s.end.unwrap() - s.start.unwrap(),
            Duration::seconds(60) - Duration::nanoseconds(100)
        );
        assert!(Selection::new(now, 4, [false; 4], false, &dates).is_err());
        assert!(
            Selection::new(
                now,
                4,
                [true; 4],
                false,
                &["29.12.2026 00:00".into(), dates[1].clone()]
            )
            .is_err()
        );
    }
    #[test]
    fn compatible_export_and_failure_preserves_file() {
        let mut d = crate::app::Dashboard::demo();
        d.rows[0].device = Some(" =1,\"2\"".into());
        let db = crate::app::queries::demo_db(&d.rows);
        let mut sel = Selection::new(d.now(), 3, [true; 4], true, &Default::default()).unwrap();
        let path = std::env::temp_dir().join(format!(
            "volt-test-{}-{}.csv",
            std::process::id(),
            Local::now().timestamp_micros()
        ));
        assert_eq!(sel.count(&db).unwrap(), 226);
        sel.save(&db, &path).unwrap();
        let csv = fs::read_to_string(&path).unwrap();
        assert_eq!(csv.lines().count(), 227);
        assert!(csv.contains("\"' =1,\"\"2\"\"\""));
        assert!(csv.contains(".0000000+03:00,Discharging,95"));
        sel.modes = [false, false, true, true];
        assert!(sel.save(&db, &path).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), csv);
        fs::remove_file(&path).unwrap();
        sel.csv = false;
        sel.modes = [true, false, false, false];
        let path = path.with_extension("txt");
        sel.save(&db, &path).unwrap();
        let txt = fs::read_to_string(&path).unwrap();
        assert!(txt.contains("[Профили]") && txt.contains("|FT\n"));
        fs::remove_file(&path).unwrap();
    }
}
