use crate::domain::{Reading, State};
use std::{
    ffi::OsString,
    fs::File,
    os::windows::{ffi::OsStringExt, io::AsRawHandle},
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Devices::DeviceAndDriverInstallation::*,
        Foundation::HANDLE,
        System::{IO::DeviceIoControl, Power::*},
    },
    core::PCWSTR,
};

struct Devices(HDEVINFO);
impl Drop for Devices {
    fn drop(&mut self) {
        // SAFETY: this wrapper owns the one successful SetupDiGetClassDevsW result.
        unsafe {
            let _ = SetupDiDestroyDeviceInfoList(self.0);
        }
    }
}
fn paths() -> Vec<OsString> {
    let mut paths = Vec::new();
    // SAFETY: each interface structure supplies its own size. The variable-length
    // detail buffer is u32-aligned, bounded and lives until its path has been copied.
    unsafe {
        let Ok(set) = SetupDiGetClassDevsW(
            Some(&GUID_DEVICE_BATTERY),
            PCWSTR::null(),
            None,
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        ) else {
            return paths;
        };
        let devices = Devices(set);
        for i in 0.. {
            let mut data = SP_DEVICE_INTERFACE_DATA {
                cbSize: size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
                ..Default::default()
            };
            if SetupDiEnumDeviceInterfaces(devices.0, None, &GUID_DEVICE_BATTERY, i, &mut data)
                .is_err()
            {
                break;
            }
            let mut bytes = 0;
            let _ =
                SetupDiGetDeviceInterfaceDetailW(devices.0, &data, None, 0, Some(&mut bytes), None);
            if !(8..=65536).contains(&bytes) {
                continue;
            }
            let mut buf = vec![0u32; bytes.div_ceil(4) as usize];
            let detail = buf.as_mut_ptr().cast::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>();
            (*detail).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
            if SetupDiGetDeviceInterfaceDetailW(devices.0, &data, Some(detail), bytes, None, None)
                .is_ok()
            {
                let offset = std::mem::offset_of!(SP_DEVICE_INTERFACE_DETAIL_DATA_W, DevicePath);
                let ptr = buf.as_ptr().cast::<u8>().add(offset).cast::<u16>();
                let wide = std::slice::from_raw_parts(ptr, (bytes as usize - offset) / 2);
                if let Some(len) = wide.iter().position(|v| *v == 0)
                    && len > 0
                {
                    paths.push(OsString::from_wide(&wide[..len]));
                }
            }
        }
    }
    paths
}
// Only integer-only, repr(C) SDK response types and raw integer arrays are allowed.
trait Response: Copy + Default {}
impl Response for u32 {}
impl Response for BATTERY_INFORMATION {}
impl Response for BATTERY_STATUS {}
fn query<T: Response>(file: &File, code: u32, input: &[u32]) -> Option<T> {
    let mut out = T::default();
    let mut bytes = 0;
    // SAFETY: the synchronous driver call borrows the open file and the exact
    // initialized input and output buffers. Reject a short fixed-size response.
    unsafe {
        DeviceIoControl(
            HANDLE(file.as_raw_handle()),
            code,
            Some(input.as_ptr().cast()),
            size_of_val(input) as u32,
            Some((&raw mut out).cast()),
            size_of::<T>() as u32,
            Some(&mut bytes),
            None,
        )
        .ok()?;
    }
    (bytes as usize == size_of::<T>()).then_some(out)
}
fn text(file: &File, tag: u32, level: BATTERY_QUERY_INFORMATION_LEVEL) -> Option<String> {
    let input = [tag, level.0 as u32, 0];
    let mut buf = [0u16; 64];
    let mut bytes = 0;
    // SAFETY: synchronous read-only request; bytes is checked against the UTF-16 buffer.
    unsafe {
        DeviceIoControl(
            HANDLE(file.as_raw_handle()),
            IOCTL_BATTERY_QUERY_INFORMATION,
            Some(input.as_ptr().cast()),
            12,
            Some(buf.as_mut_ptr().cast()),
            size_of_val(&buf) as u32,
            Some(&mut bytes),
            None,
        )
        .ok()?;
    }
    let value = String::from_utf16_lossy(buf.get(..bytes as usize / 2)?)
        .trim_end_matches('\0')
        .trim()
        .to_owned();
    (!value.is_empty()).then_some(value)
}
fn positive(v: u32) -> Option<i32> {
    i32::try_from(v).ok().filter(|n| *n > 0)
}
fn percent(remaining: Option<i32>, full: Option<i32>) -> Option<i32> {
    Some((i64::from(remaining?) * 100 / i64::from(full?)).min(100) as i32)
}

#[derive(Default)]
struct Device {
    path: OsString,
    tag: u32,
    flags: u32,
    capacity: u32,
    info: BATTERY_INFORMATION,
    name: Option<String>,
    maker: Option<String>,
    temperature: bool,
}
impl Device {
    fn read(&mut self, refresh: bool, need_time: bool) -> Option<(u32, Reading)> {
        let f = File::open(&self.path).ok()?;
        let initial = self.tag == 0;
        if initial {
            self.tag = query(&f, IOCTL_BATTERY_QUERY_TAG, &[0])?;
            if self.tag == 0 {
                return None;
            }
        }
        let tag = self.tag;
        let s: BATTERY_STATUS = query(&f, IOCTL_BATTERY_QUERY_STATUS, &[tag, 0, 0, 0, 0])?;
        let refresh = initial
            || refresh
            || s.PowerState != self.flags
            || (s.Capacity <= i32::MAX as u32
                && self.capacity <= self.info.FullChargedCapacity
                && s.Capacity > self.info.FullChargedCapacity);
        if refresh {
            self.info = query(
                &f,
                IOCTL_BATTERY_QUERY_INFORMATION,
                &[tag, BatteryInformation.0 as u32, 0],
            )?;
            if self.info.Capabilities & (BATTERY_SYSTEM_BATTERY | BATTERY_IS_SHORT_TERM)
                != BATTERY_SYSTEM_BATTERY
            {
                return None;
            }
            self.flags = s.PowerState;
            if initial {
                self.name = text(&f, tag, BatteryDeviceName);
                self.maker = text(&f, tag, BatteryManufactureName);
            }
        }
        self.capacity = s.Capacity;
        let extra = |level: BATTERY_QUERY_INFORMATION_LEVEL| {
            query::<u32>(
                &f,
                IOCTL_BATTERY_QUERY_INFORMATION,
                &[tag, level.0 as u32, 0],
            )
        };
        let temperature_c = if refresh || self.temperature {
            extra(BatteryTemperature)
                .filter(|k| (1..5000).contains(k))
                .map(|k| k as f64 / 10. - 273.15)
        } else {
            None
        };
        self.temperature = temperature_c.is_some();
        let seconds = if need_time && self.flags & BATTERY_DISCHARGING != 0 {
            extra(BatteryEstimatedTime).and_then(positive)
        } else {
            None
        };
        let info = self.info;
        let chemistry = String::from_utf8_lossy(&info.Chemistry)
            .trim_end_matches(['\0', ' '])
            .to_owned();
        let absolute = info.Capabilities & BATTERY_CAPACITY_RELATIVE == 0;
        let remaining = i32::try_from(s.Capacity).ok();
        let full = positive(info.FullChargedCapacity);
        Some((
            s.PowerState,
            Reading {
                percent: percent(remaining, full),
                remaining_mwh: remaining.filter(|_| absolute),
                full_mwh: full.filter(|_| absolute),
                design_mwh: positive(info.DesignedCapacity).filter(|_| absolute),
                rate_mw: (absolute && s.Rate != i32::MIN).then_some(s.Rate),
                voltage_mv: positive(s.Voltage),
                cycles: positive(info.CycleCount),
                temperature_c,
                seconds,
                device: self.name.clone(),
                manufacturer: self.maker.clone(),
                chemistry: (!chemistry.is_empty()).then_some(chemistry),
                ..Reading::default()
            },
        ))
    }
}
fn combine(power: SYSTEM_POWER_STATUS, packs: &[(u32, Reading)]) -> Reading {
    let flags = packs.iter().fold(0, |bits, (f, _)| bits | *f);
    let known = power.BatteryFlag != 255;
    let online = match power.ACLineStatus {
        0 => Some(false),
        1 => Some(true),
        _ if !packs.is_empty() => Some(flags & BATTERY_POWER_ON_LINE != 0),
        _ => None,
    };
    if packs.is_empty() && known && power.BatteryFlag & 128 != 0 {
        return Reading {
            online,
            state: State::NoBattery,
            ..Default::default()
        };
    }
    let mut r = match packs {
        [] => Reading::default(),
        [(_, one)] => one.clone(),
        _ => {
            let sum = |get: fn(&Reading) -> Option<i32>| {
                packs
                    .iter()
                    .try_fold(0i64, |acc, (_, p)| Some(acc + i64::from(get(p)?)))
                    .and_then(|v| i32::try_from(v).ok())
                    .filter(|v| *v != i32::MIN)
            };
            Reading {
                remaining_mwh: sum(|r| r.remaining_mwh),
                full_mwh: sum(|r| r.full_mwh),
                design_mwh: sum(|r| r.design_mwh),
                rate_mw: sum(|r| r.rate_mw),
                device: Some(format!("{} batteries", packs.len())),
                ..Default::default()
            }
        }
    };
    r.online = online;
    r.percent = (power.BatteryLifePercent <= 100)
        .then_some(power.BatteryLifePercent as i32)
        .or(r.percent)
        .or_else(|| percent(r.remaining_mwh, r.full_mwh));
    r.critical = flags & BATTERY_CRITICAL != 0 || known && power.BatteryFlag & 4 != 0;
    let charge = if packs.is_empty() {
        known && power.BatteryFlag & 8 != 0
    } else {
        flags & BATTERY_CHARGING != 0
    };
    r.state = match (charge, flags & BATTERY_DISCHARGING != 0) {
        (true, false) => State::Charging,
        (false, true) => State::Discharging,
        _ if r.rate_mw.is_some_and(|v| v > 0) => State::Charging,
        _ if r.rate_mw.is_some_and(|v| v < 0) => State::Discharging,
        _ => match online {
            Some(true) if r.percent == Some(100) => State::Full,
            Some(true) => State::PluggedIn,
            Some(false) => State::OnBattery,
            None => State::Unknown,
        },
    };
    r.seconds = if r.state.draining() {
        positive(power.BatteryLifeTime).or(r.seconds)
    } else {
        None
    };
    r
}
#[derive(Default)]
pub struct Reader {
    devices: Vec<Device>,
    discover: Option<Instant>,
    ac: Option<u8>,
}
impl Reader {
    pub fn invalidate(&mut self) {
        self.discover = None;
    }
    pub fn read(&mut self) -> Reading {
        let mut power = SYSTEM_POWER_STATUS::default();
        // SAFETY: the system writes a single SYSTEM_POWER_STATUS to the stack.
        if unsafe { GetSystemPowerStatus(&mut power) }.is_err() {
            power = SYSTEM_POWER_STATUS {
                ACLineStatus: 255,
                BatteryFlag: 255,
                BatteryLifePercent: 255,
                ..Default::default()
            };
        }
        let now = Instant::now();
        let changed = self.ac.replace(power.ACLineStatus) != Some(power.ACLineStatus);
        let absent = power.BatteryFlag != 255 && power.BatteryFlag & 128 != 0;
        let need_time = positive(power.BatteryLifeTime).is_none();
        let cached = self.discover.is_some_and(|t| t > now)
            && !(changed && self.devices.is_empty())
            && (!absent || self.devices.is_empty());
        let packs = if cached {
            self.devices
                .iter_mut()
                .map(|d| d.read(changed, need_time))
                .collect::<Option<Vec<_>>>()
        } else {
            None
        };
        let packs = packs.unwrap_or_else(|| {
            self.devices.clear();
            let mut found = Vec::new();
            for path in paths() {
                let mut d = Device {
                    path,
                    ..Default::default()
                };
                if let Some(p) = d.read(true, need_time) {
                    self.devices.push(d);
                    found.push(p)
                }
            }
            self.discover =
                Some(now + Duration::from_secs(if found.is_empty() { 60 } else { 3600 }));
            found
        });
        let mut r = combine(power, &packs);
        r.time = chrono::Local::now().fixed_offset();
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hardware() {
        let mut source = Reader::default();
        println!("{:#?}", source.read());
        println!("cached: {:?}", source.read());
        source.invalidate();
        println!("refreshed: {:?}", source.read());
    }
    #[test]
    fn missing_fields_and_multiple() {
        let power = SYSTEM_POWER_STATUS {
            BatteryLifePercent: 255,
            BatteryFlag: 255,
            ACLineStatus: 255,
            ..Default::default()
        };
        assert_eq!(combine(power, &[]).state, State::Unknown);
        let p = Reading {
            remaining_mwh: Some(4000),
            full_mwh: Some(8000),
            rate_mw: Some(-5000),
            voltage_mv: Some(11000),
            ..Default::default()
        };
        let both = combine(power, &[(2, p.clone()), (2, p.clone())]);
        assert_eq!(
            (
                both.remaining_mwh,
                both.rate_mw,
                both.percent,
                both.voltage_mv
            ),
            (Some(8000), Some(-10000), Some(50), None)
        );
        let incomplete = combine(power, &[(2, p), (2, Reading::default())]);
        assert_eq!((incomplete.rate_mw, incomplete.percent), (None, None));
    }
}
