use chrono::{DateTime, FixedOffset};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum State {
    #[default]
    Unknown,
    Charging,
    Discharging,
    PluggedIn,
    Full,
    OnBattery,
    NoBattery,
}
impl State {
    pub fn draining(self) -> bool {
        matches!(self, Self::Discharging | Self::OnBattery)
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Charging => "Зарядка",
            Self::Discharging => "Разрядка",
            Self::PluggedIn => "От сети",
            Self::Full => "Заряжен",
            Self::OnBattery => "От батареи",
            Self::NoBattery => "Нет батареи",
            Self::Unknown => "Нет данных",
        }
    }
    pub fn db(self) -> &'static str {
        match self {
            Self::Charging => "Charging",
            Self::Discharging => "Discharging",
            Self::PluggedIn => "PluggedIn",
            Self::Full => "Full",
            Self::OnBattery => "OnBattery",
            Self::NoBattery => "NoBattery",
            Self::Unknown => "Unknown",
        }
    }
    pub fn parse(s: &str) -> Self {
        [
            Self::Charging,
            Self::Discharging,
            Self::OnBattery,
            Self::PluggedIn,
            Self::Full,
            Self::NoBattery,
        ]
        .into_iter()
        .find(|x| x.db() == s)
        .unwrap_or_default()
    }
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reading {
    pub time: DateTime<FixedOffset>,
    pub state: State,
    pub percent: Option<i32>,
    pub remaining_mwh: Option<i32>,
    pub full_mwh: Option<i32>,
    pub design_mwh: Option<i32>,
    pub rate_mw: Option<i32>,
    pub voltage_mv: Option<i32>,
    pub cycles: Option<i32>,
    pub temperature_c: Option<f64>,
    pub online: Option<bool>,
    pub device: Option<String>,
    pub manufacturer: Option<String>,
    pub chemistry: Option<String>,
    pub seconds: Option<i32>,
    pub critical: bool,
    pub break_before: bool,
    pub event: bool,
}
impl Reading {
    pub fn same_pack(&self, b: &Self) -> bool {
        self.device == b.device
            && self.manufacturer == b.manufacturer
            && self.chemistry == b.chemistry
            && self.design_mwh == b.design_mwh
    }
    pub fn linked(&self, older: &Self) -> bool {
        !self.break_before
            && self.same_pack(older)
            && (0..=90_000_000)
                .contains(&(self.time.timestamp_micros() - older.time.timestamp_micros()))
    }
    pub fn health(&self) -> Option<f64> {
        Some(
            self.full_mwh.filter(|v| *v > 0)? as f64 * 100.
                / self.design_mwh.filter(|v| *v > 0)? as f64,
        )
    }
}
