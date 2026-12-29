use super::*;
use windows::{
    Win32::{
        Security::{Authorization::ConvertSidToStringSidW, *},
        System::{Registry::*, Threading::*},
    },
    core::{HSTRING, PWSTR},
};

pub struct Handle(pub HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: this wrapper owns exactly one successful handle acquisition.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}
pub struct Instance {
    _mutex: Handle,
    pub show: Handle,
    pub first: bool,
}
impl Instance {
    pub fn acquire(tray: bool) -> Result<Self> {
        // SAFETY: the aligned token buffer holds TOKEN_USER and the inline SID.
        // ConvertSidToStringSid allocates a separate string released with LocalFree.
        unsafe {
            let mut raw = HANDLE::default();
            OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut raw)?;
            let token = Handle(raw);
            let mut data = [0usize; 128];
            let mut len = 0;
            GetTokenInformation(
                token.0,
                TokenUser,
                Some(data.as_mut_ptr().cast()),
                size_of_val(&data) as u32,
                &mut len,
            )?;
            let user = &*data.as_ptr().cast::<TOKEN_USER>();
            let mut sid = PWSTR::null();
            ConvertSidToStringSidW(user.User.Sid, &mut sid)?;
            let id = sid.to_string();
            LocalFree(Some(HLOCAL(sid.0.cast())));
            let key = format!(
                "Local\\VoltBattery.{}",
                id.map_err(|_| Error::from_hresult(E_FAIL))?
            );
            let show = Handle(CreateEventW(
                None,
                false,
                false,
                &HSTRING::from(format!("{key}.Show")),
            )?);
            let name = HSTRING::from(key);
            SetLastError(ERROR_SUCCESS);
            let mutex = Handle(CreateMutexW(None, false, &name)?);
            let first = GetLastError() != ERROR_ALREADY_EXISTS;
            if !first && !tray {
                SetEvent(show.0)?;
            }
            Ok(Self {
                _mutex: mutex,
                show,
                first,
            })
        }
    }
}
const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const NAME: PCWSTR = w!("VoltBattery");
fn command() -> Result<HSTRING> {
    Ok(HSTRING::from(format!(
        "\"{}\" --tray",
        std::env::current_exe()?.display()
    )))
}
fn registered() -> Option<String> {
    let mut buffer = vec![0u16; 32768];
    let mut len = buffer.len() as u32 * 2;
    // SAFETY: len is the writable byte capacity, and REG_SZ includes a terminator.
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN,
            NAME,
            RRF_RT_REG_SZ,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut len),
        )
        .ok()
        .ok()?;
    }
    String::from_utf16(buffer.split(|c| *c == 0).next()?).ok()
}
pub fn enabled() -> bool {
    command().is_ok_and(|cmd| registered().is_some_and(|v| v == cmd.to_string_lossy()))
}
fn displaced(value: &str, enabled: u32, missing: impl FnOnce(&std::path::Path) -> bool) -> bool {
    let Some(old) = value
        .strip_prefix('"')
        .and_then(|v| v.strip_suffix("\" --tray"))
    else {
        return false;
    };
    let path = std::path::Path::new(old);
    enabled == 1
        && path.is_absolute()
        && !old.contains('"')
        && path
            .file_name()
            .is_some_and(|s| s.eq_ignore_ascii_case("Volt.exe"))
        && missing(path)
}
pub fn repair_startup() {
    let Some(value) = registered() else { return };
    let mut flag = 0u32;
    let mut len = 4;
    // SAFETY: DWORD output points to a live four-byte integer.
    let ok = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\VoltBattery"),
            w!("LaunchAtLogin"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut flag).cast()),
            Some(&mut len),
        )
        .is_ok()
    };
    if ok && displaced(&value, flag, |path| matches!(path.try_exists(), Ok(false))) {
        let _ = startup(true);
    }
}
pub fn startup(on: bool) -> Result<()> {
    let cmd = command()?;
    let flag = u32::from(on);
    // SAFETY: registry calls copy the null-terminated command and DWORD before returning.
    unsafe {
        if on {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                RUN,
                NAME,
                REG_SZ.0,
                Some(cmd.as_ptr().cast()),
                (cmd.len() as u32 + 1) * 2,
            )
            .ok()?
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, NAME).ok()?
        }
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            w!("Software\\VoltBattery"),
            w!("LaunchAtLogin"),
            REG_DWORD.0,
            Some((&raw const flag).cast()),
            4,
        )
        .ok()
    }
}
pub fn save_path(h: HWND, csv: bool) -> Result<Option<std::path::PathBuf>> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt};
    use windows::Win32::UI::Controls::Dialogs::*;
    let mut buf = vec![0u16; 32768];
    let name = format!(
        "Volt {}.{}",
        chrono::Local::now().format("%Y-%m-%d %H-%M"),
        if csv { "csv" } else { "txt" }
    );
    for (b, c) in buf.iter_mut().zip(name.encode_utf16()) {
        *b = c;
    }
    let mut of = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: h,
        lpstrTitle: w!("Сохранить отчёт Volt"),
        lpstrFilter: if csv {
            w!("Таблица (*.csv)\0*.csv\0")
        } else {
            w!("Отчёт для ИИ (*.txt)\0*.txt\0")
        },
        lpstrDefExt: if csv { w!("csv") } else { w!("txt") },
        lpstrFile: PWSTR(buf.as_mut_ptr()),
        nMaxFile: buf.len() as u32,
        Flags: OFN_EXPLORER | OFN_NOCHANGEDIR | OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST,
        ..Default::default()
    };
    // SAFETY: no UI borrow is held during the synchronous dialog. Storage stays live.
    unsafe {
        if !GetSaveFileNameW(&mut of).as_bool() {
            return if CommDlgExtendedError().0 == 0 {
                Ok(None)
            } else {
                Err(Error::from_hresult(E_FAIL))
            };
        }
    }
    Ok(Some(
        OsString::from_wide(buf.split(|c| *c == 0).next().unwrap()).into(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_repair_missing_opted_in_installation() {
        let cmd = r#""C:\Old Folder\Volt.exe" --tray"#;
        assert!(displaced(cmd, 1, |_| true));
        assert!(!displaced(cmd, 0, |_| true));
        assert!(!displaced(cmd, 1, |_| false));
        assert!(!displaced(&cmd.replace("Volt.exe", "Other.exe"), 1, |_| {
            true
        }));
        assert!(!displaced(&cmd.replace("--tray", "--demo"), 1, |_| true));
    }
}
