use crate::monitoring::{self, Control, Monitor};
use crate::{
    graphics::Canvas,
    ui::{Action, Layout, MIN, View},
};
use std::{
    cell::{Cell, RefCell},
    mem::size_of,
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{HiDpi::*, Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
    },
    core::{Error, PCWSTR, Result, w},
};
mod actions;
mod snapshot;
mod system;
use crate::{app::queries::Page, ui::dialog::Dialog};
use actions::action;
pub use snapshot::snapshots;
mod bench;

const UPDATE: u32 = WM_APP + 11;
const TRAY: u32 = WM_APP + 10;
const CLASS: PCWSTR = w!("Volt.Native.Window");
const TITLE: PCWSTR = w!("Volt — монитор аккумулятора");
thread_local! {
 static MONITOR:RefCell<Option<Monitor>>=const{RefCell::new(None)};
 static VIEW:RefCell<View>=RefCell::default();
 static SURFACE:RefCell<Option<Canvas>>=const{RefCell::new(None)};
 static LAST_TIP:RefCell<Option<String>>=const{RefCell::new(None)};
 static RESTART:Cell<u32>=const{Cell::new(0)};
 static ICON:Cell<HICON>=Cell::default();
 static BENCH:Cell<bool>=const{Cell::new(false)};
}
pub fn run(tray: bool, bench: bool, demo: bool) -> Result<()> {
    // SAFETY: this thread owns the single top-level window for its whole message loop.
    unsafe {
        let title = if bench {
            w!("Volt замеры")
        } else if demo {
            w!("Volt демо")
        } else {
            TITLE
        };
        let instance_lock = if !bench && !demo {
            let lock = system::Instance::acquire(tray)?;
            if !lock.first {
                return Ok(());
            }
            Some(lock)
        } else {
            None
        };
        if demo
            && !bench
            && let Ok(existing) = FindWindowW(CLASS, title)
        {
            if !tray {
                PostMessageW(Some(existing), WM_COMMAND, WPARAM(1), LPARAM(0))?;
            }
            return Ok(());
        }
        if bench || demo {
            VIEW.with_borrow_mut(|v| v.data = crate::app::Dashboard::demo());
        }
        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        let icon = LoadIconW(Some(instance), PCWSTR(1usize as _))?;
        ICON.set(icon);
        BENCH.set(bench);
        RESTART.set(RegisterWindowMessageW(w!("TaskbarCreated")));
        if RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(callback),
            hInstance: instance,
            hIcon: icon,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: CLASS,
            style: CS_DBLCLKS | CS_HREDRAW | CS_VREDRAW,
            ..Default::default()
        }) == 0
        {
            return Err(Error::from_thread());
        }
        let mut work = RECT::default();
        SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some((&raw mut work).cast()),
            Default::default(),
        )?;
        let scale = GetDpiForSystem() as f32 / 96.;
        let size = |n: f32| (scale * n).round() as i32;
        let w = size(1080.)
            .min(work.right - work.left - size(28.))
            .max(size(875.));
        let h = size(790.)
            .min(work.bottom - work.top - size(28.))
            .max(size(555.));
        let hwnd = CreateWindowExW(
            Default::default(),
            CLASS,
            title,
            WS_POPUP | WS_THICKFRAME | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX,
            (work.right + work.left - w) / 2,
            (work.bottom + work.top - h) / 2,
            w,
            h,
            None,
            None,
            Some(instance),
            None,
        )?;
        if !bench && !demo {
            system::repair_startup();
        }
        update_tray(hwnd, NIM_ADD);
        if !bench && !demo {
            let owner = hwnd.0 as usize;
            let mut source = battery::Reader::default();
            let worker = monitoring::start(
                move |invalidate| {
                    if invalidate {
                        source.invalidate();
                    }
                    source.read()
                },
                move || {
                    // Only send a wake-up to the window. All readings go through the channel.
                    let _ = PostMessageW(Some(HWND(owner as _)), UPDATE, WPARAM(0), LPARAM(0));
                },
            );
            MONITOR.set(Some(worker));
        }
        if bench {
            bench::start(hwnd)?;
        } else if !tray {
            open(hwnd)
        }
        let mut msg = MSG::default();
        loop {
            if let Some(lock) = &instance_lock {
                let result = MsgWaitForMultipleObjectsEx(
                    Some(&[lock.show.0]),
                    u32::MAX,
                    QS_ALLINPUT,
                    MWMO_INPUTAVAILABLE,
                );
                if result == WAIT_OBJECT_0 {
                    open(hwnd);
                    continue;
                }
                if result == WAIT_FAILED {
                    return Err(Error::from_thread());
                }
                if !PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    continue;
                }
                if msg.message == WM_QUIT {
                    if msg.wParam.0 != 0 {
                        return Err(Error::from_hresult(E_FAIL));
                    }
                    break;
                }
            } else {
                let rc = GetMessageW(&mut msg, None, 0, 0).0;
                if rc < 0 {
                    return Err(Error::from_thread());
                }
                if rc == 0 && msg.wParam.0 != 0 {
                    return Err(Error::from_hresult(E_FAIL));
                }
                if rc == 0 {
                    break;
                }
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        Ok(())
    }
}
const TRAY_RETRY: usize = 71;
fn tray_attempt(
    op: NOTIFY_ICON_MESSAGE,
    mut send: impl FnMut(NOTIFY_ICON_MESSAGE) -> bool,
) -> bool {
    send(op) || (op == NIM_MODIFY && send(NIM_ADD))
}
fn update_tray(h: HWND, op: NOTIFY_ICON_MESSAGE) {
    let success = tray_attempt(op, |msg| notify(h, msg).is_ok());
    // SAFETY: the window owns this retry timer and destroys it on exit.
    unsafe {
        if success {
            let _ = KillTimer(Some(h), TRAY_RETRY);
        } else {
            SetTimer(Some(h), TRAY_RETRY, 5000, None);
        }
    }
}
fn tray_text(d: &crate::app::Dashboard) -> String {
    if d.demo {
        "Volt Rust — демонстрация интерфейса".to_owned()
    } else if let Some(error) = &d.error {
        format!("Volt Ошибка записи {error}")
    } else if let Some(error) = &d.history_error {
        format!("Volt Ошибка чтения истории. {error}")
    } else if !d.ready {
        "Volt Получение данных…".into()
    } else {
        let r = &d.latest;
        let level = r.percent.map_or(String::new(), |p| format!(" {p}%"));
        let text = match (r.state, d.eta) {
            (crate::domain::State::Charging, Some(t)) => {
                format!("До полной зарядки ≈ {}", crate::ui::format::duration(t))
            }
            (state, Some(t)) if state.draining() => {
                format!("До разрядки ≈ {}", crate::ui::format::duration(t))
            }
            (_, None) if d.quality == crate::analytics::adaptive::Quality::Stalled => {
                "Заряд не растёт".into()
            }
            (crate::domain::State::Charging, None) if r.percent == Some(100) => "Заряжен".into(),
            (state, None) if state.draining() || state == crate::domain::State::Charging => {
                format!("{}  Расчёт времени…", state.name())
            }
            _ => r.state.name().into(),
        };
        let hint = if d.eta.is_some()
            && (r.state.draining() || r.state == crate::domain::State::Charging)
        {
            use crate::analytics::adaptive::Quality;
            match d.quality {
                Quality::High => "\nУверенность высокая",
                Quality::Medium => "\nУверенность средняя",
                _ => "\nУверенность низкая",
            }
        } else {
            ""
        };
        format!("Volt{level}  {text}{hint}")
    }
}
fn notify(hwnd: HWND, op: NOTIFY_ICON_MESSAGE) -> Result<()> {
    let mut data = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        uFlags: NIF_ICON | NIF_TIP | NIF_MESSAGE,
        uCallbackMessage: TRAY,
        hIcon: ICON.get(),
        ..Default::default()
    };
    let tip = VIEW.with_borrow(|v| tray_text(&v.data));
    if op == NIM_MODIFY && LAST_TIP.with_borrow(|last| last.as_ref() == Some(&tip)) {
        return Ok(());
    }
    for (dest, v) in data.szTip.iter_mut().zip(tip.encode_utf16().take(127)) {
        *dest = v;
    }
    // SAFETY: shared executable icon and owner window remain valid until NIM_DELETE.
    let result = unsafe { Shell_NotifyIconW(op, &data).ok() };
    LAST_TIP.set((op != NIM_DELETE && result.is_ok()).then_some(tip));
    result
}
fn menu(h: HWND) -> Result<()> {
    // SAFETY: the popup is owned here and released even if population fails.
    unsafe {
        let mut cursor = POINT::default();
        GetCursorPos(&mut cursor)?;
        let m = CreatePopupMenu()?;
        let res = (|| {
            AppendMenuW(m, MF_STRING, 1, w!("Открыть Volt"))?;
            AppendMenuW(m, MF_STRING, 3, w!("Отчёт для ИИ…"))?;
            AppendMenuW(m, MF_SEPARATOR, 0, None)?;
            AppendMenuW(m, MF_STRING, 2, w!("Завершить работу"))?;
            let _ = SetForegroundWindow(h);
            let _ = TrackPopupMenu(m, TPM_RIGHTBUTTON, cursor.x, cursor.y, None, h, None);
            PostMessageW(Some(h), WM_NULL, WPARAM(0), LPARAM(0))
        })();
        DestroyMenu(m)?;
        res
    }
}
fn redraw(h: HWND) {
    // SAFETY: invalidation posts paint work to this thread.
    unsafe {
        let _ = InvalidateRect(Some(h), None, false);
    }
}
fn open(h: HWND) {
    // SAFETY: no mutable state is borrowed across synchronous window callbacks.
    unsafe {
        let _ = ShowWindow(
            h,
            if BENCH.get() {
                SW_SHOWNOACTIVATE
            } else {
                SW_SHOW
            },
        );
        if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() {
            let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        }
        if !BENCH.get() {
            let _ = SetForegroundWindow(h);
        }
    }
    actions::refresh(h);
    redraw(h)
}
fn hide(h: HWND) {
    control(Control::Overview(false));
    // SAFETY: retain the tray owner but drop device resources after hiding.
    unsafe {
        let _ = ShowWindow(h, SW_HIDE);
    }
    SURFACE.with_borrow_mut(|s| *s = None);
    VIEW.with_borrow_mut(|v| {
        v.mouse = None;
        v.dialog = None;
        v.ticket += 1;
        v.details = Default::default();
    });
}
fn maximize(h: HWND) {
    // SAFETY: the top-level window is valid during dispatch.
    unsafe {
        let _ = ShowWindow(
            h,
            if IsZoomed(h).as_bool() {
                SW_RESTORE
            } else {
                SW_MAXIMIZE
            },
        );
    }
}
fn paint(h: HWND, rect: RECT, dpi: f32) -> Result<()> {
    // SAFETY: BeginPaint and EndPaint bracket all access to this DC.
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let dc = BeginPaint(h, &mut ps);
        let render = || {
            SURFACE.with_borrow_mut(|slot| -> Result<()> {
                if slot.is_none() {
                    *slot = Some(Canvas::new()?);
                }
                slot.as_ref().unwrap().frame(dc, rect, dpi, |g| {
                    VIEW.with_borrow(|v| {
                        v.draw(
                            g,
                            Layout::new(
                                rect.right as f32 * 96. / dpi,
                                rect.bottom as f32 * 96. / dpi,
                            ),
                        )
                    })
                })
            })
        };
        let result = std::panic::catch_unwind(|| {
            render().or_else(|_| {
                SURFACE.with_borrow_mut(|s| *s = None);
                render()
            })
        })
        .unwrap_or_else(|_| Err(Error::from_hresult(E_FAIL)));
        let _ = EndPaint(h, &ps);
        result
    }
}
unsafe extern "system" fn callback(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let res = std::panic::catch_unwind(|| dispatch(h, msg, w, l));
    if let Ok(Ok(value)) = res {
        return value;
    }
    // A transient panel or shell failure must not stop the recorder.
    // SAFETY: only use the callback's window, no RefCell borrows cross Win32 calls.
    unsafe {
        if msg == WM_PAINT {
            let _ = MONITOR.try_with(|m| {
                if let Ok(owner) = m.try_borrow()
                    && let Some(worker) = owner.as_ref()
                {
                    let _ = worker.commands.send(Control::Overview(false));
                }
            });
            let _ = ValidateRect(Some(h), None);
            let _ = ShowWindow(h, SW_HIDE);
            let _ = SURFACE.try_with(|s| {
                if let Ok(mut slot) = s.try_borrow_mut() {
                    *slot = None;
                }
            });
        } else if msg == WM_DESTROY || BENCH.try_with(Cell::get).unwrap_or(false) {
            PostQuitMessage(1);
        } else if msg == WM_NCCREATE {
            return LRESULT(0);
        } else if msg == WM_CREATE {
            return LRESULT(-1);
        }
    }
    LRESULT(0)
}
fn control(cmd: Control) {
    MONITOR.with_borrow(|worker| {
        if let Some(worker) = worker {
            let _ = worker.commands.send(cmd);
        }
    });
}
fn dispatch(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> Result<LRESULT> {
    // SAFETY: only called from the window procedure. Interpret LPARAM pointers
    // exclusively for the matching system messages, without retaining them.
    unsafe {
        let dpi = GetDpiForWindow(h).max(1) as f32;
        let scale = dpi / 96.;
        let mut r = RECT::default();
        let _ = GetClientRect(h, &mut r);
        let layout =
            VIEW.with_borrow(|v| v.layout(r.right as f32 / scale, r.bottom as f32 / scale));
        let mut pt = POINT {
            x: l.0 as i16 as i32,
            y: (l.0 >> 16) as i16 as i32,
        };
        let hit = |p| VIEW.with_borrow(|v| v.hit(&layout, p));
        match msg {
            WM_NCCALCSIZE => return Ok(LRESULT(0)),
            WM_ERASEBKGND => return Ok(LRESULT(1)),
            WM_GETMINMAXINFO => {
                let m = &mut *(l.0 as *mut MINMAXINFO);
                m.ptMinTrackSize = POINT {
                    x: (MIN.0 as f32 * scale).round() as i32,
                    y: (MIN.1 as f32 * scale).round() as i32,
                };
                let mut mi = MONITORINFO {
                    cbSize: size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                if GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut mi)
                    .as_bool()
                {
                    let a = mi.rcWork;
                    m.ptMaxPosition = POINT {
                        x: a.left - mi.rcMonitor.left,
                        y: a.top - mi.rcMonitor.top,
                    };
                    m.ptMaxSize = POINT {
                        x: a.right - a.left,
                        y: a.bottom - a.top,
                    };
                }
            }
            WM_DPICHANGED => {
                let b = *(l.0 as *const RECT);
                SetWindowPos(
                    h,
                    None,
                    b.left,
                    b.top,
                    b.right - b.left,
                    b.bottom - b.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                )?;
                redraw(h);
            }
            WM_NCHITTEST => {
                let _ = ScreenToClient(h, &mut pt);
                let (x, y) = (pt.x as f32 / scale, pt.y as f32 / scale);
                let frame = if !IsZoomed(h).as_bool() { 6. } else { 0. };
                let result = match (
                    x < frame,
                    x >= layout.width - frame,
                    y < frame,
                    y >= layout.height - frame,
                ) {
                    (true, _, true, _) => HTTOPLEFT,
                    (_, true, true, _) => HTTOPRIGHT,
                    (true, _, _, true) => HTBOTTOMLEFT,
                    (_, true, _, true) => HTBOTTOMRIGHT,
                    (true, _, _, _) => HTLEFT,
                    (_, true, _, _) => HTRIGHT,
                    (_, _, true, _) => HTTOP,
                    (_, _, _, true) => HTBOTTOM,
                    _ if y < 58. && hit((x, y)).is_none() => HTCAPTION,
                    _ => HTCLIENT,
                };
                return Ok(LRESULT(result as isize));
            }
            WM_PAINT if r.right > 0 && r.bottom > 0 && IsWindowVisible(h).as_bool() => {
                paint(h, r, dpi)?
            }
            WM_SIZE => {
                if w.0 == SIZE_MINIMIZED as usize {
                    hide(h)
                } else {
                    let max = IsZoomed(h).as_bool();
                    VIEW.with_borrow_mut(|v| {
                        v.maximized = max;
                        v.scroll = v.scroll.min(layout.limit())
                    });
                    redraw(h);
                }
            }
            WM_NCLBUTTONDBLCLK if w.0 == HTCAPTION as usize => maximize(h),
            WM_LBUTTONDOWN => {
                let p = (pt.x as f32 / scale, pt.y as f32 / scale);
                if let Some(thumb) = VIEW.with_borrow(|v| {
                    if v.dialog.is_none() {
                        layout.thumb(v.scroll)
                    } else {
                        None
                    }
                }) && thumb.inset(-2.).has(p)
                {
                    SetCapture(h);
                    VIEW.with_borrow_mut(|v| v.drag = Some(p.1 - thumb.1));
                    redraw(h);
                }
            }
            WM_CAPTURECHANGED => {
                VIEW.with_borrow_mut(|v| v.drag = None);
                redraw(h);
            }
            WM_MOUSEMOVE => {
                let p = (pt.x as f32 / scale, pt.y as f32 / scale);
                if hit(p).is_some() {
                    SetCursor(Some(LoadCursorW(None, IDC_HAND)?));
                }
                let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: h,
                    ..Default::default()
                });
                if VIEW.with_borrow_mut(|v| v.pointer(&layout, p)) {
                    redraw(h);
                }
            }
            0x02A3 => {
                VIEW.with_borrow_mut(|v| v.mouse = None);
                redraw(h);
            }
            WM_LBUTTONUP => {
                if VIEW.with_borrow(|v| v.drag.is_some()) {
                    let _ = ReleaseCapture();
                } else if let Some(a) = hit((pt.x as f32 / scale, pt.y as f32 / scale)) {
                    VIEW.with_borrow_mut(|v| v.focus = false);
                    action(h, a);
                }
            }
            WM_MOUSEWHEEL if VIEW.with_borrow(|v| v.dialog.is_none()) => {
                VIEW.with_borrow_mut(|v| {
                    v.scroll =
                        (v.scroll - (w.0 >> 16) as i16 as f32 * 0.4).clamp(0., layout.limit())
                });
                redraw(h);
            }
            WM_CHAR if VIEW.with_borrow(|v| v.dialog.is_some()) => {
                if let Some(ch) = char::from_u32(w.0 as u32)
                    && (ch.is_ascii_digit() || ch == '\u{8}')
                {
                    VIEW.with_borrow_mut(|v| {
                        if let Some(Dialog::Export(o)) = &mut v.dialog {
                            o.input(ch)
                        }
                    });
                    actions::count(h);
                }
                redraw(h)
            }
            WM_KEYDOWN if VIEW.with_borrow(|v| v.dialog.is_some()) => match w.0 {
                27 => action(h, Action::Cancel),
                13 if VIEW.with_borrow(|v| matches!(v.dialog, Some(Dialog::Export(_)))) => {
                    action(h, Action::Save)
                }
                9 => {
                    let i = VIEW.with_borrow(|v| {
                        if let Some(Dialog::Export(o)) = &v.dialog {
                            o.edit.map_or(0, |i| 1 - i)
                        } else {
                            0
                        }
                    });
                    action(h, Action::Edit(i))
                }
                _ => {}
            },
            WM_KEYDOWN => {
                let key = w.0;
                match key {
                    27 => hide(h),
                    49..=53 if GetKeyState(17) < 0 => action(
                        h,
                        Action::Navigate(
                            [
                                Page::Overview,
                                Page::Sessions,
                                Page::Health,
                                Page::Log,
                                Page::Settings,
                            ][key - 49],
                        ),
                    ),
                    9 | 37 | 39 | 49..=52
                        if VIEW.with_borrow(|v| v.filter.page == Page::Overview) =>
                    {
                        VIEW.with_borrow_mut(|v| {
                            let back = key == 37 || key == 9 && GetKeyState(16) < 0;
                            if key >= 49 {
                                v.range = key - 49
                            } else if key != 9 || v.focus {
                                v.range = (v.range + if back { 3 } else { 1 }) % 4;
                            }
                            v.focus = true;
                            v.scroll = v.scroll.min(175.);
                        });
                        redraw(h);
                    }
                    33..=36 | 38 | 40 => {
                        VIEW.with_borrow_mut(|v| {
                            v.scroll = match key {
                                36 => 0.,
                                35 => layout.limit(),
                                33 | 38 => (v.scroll - 90.).max(0.),
                                _ => (v.scroll + 90.).min(layout.limit()),
                            }
                        });
                        redraw(h);
                    }
                    69 if GetKeyState(17) < 0 => action(h, Action::Export),
                    81 if GetKeyState(17) < 0 => action(h, Action::Quit),
                    _ => {}
                }
            }
            WM_CLOSE => hide(h),
            TRAY => match l.0 as u32 {
                WM_LBUTTONUP => open(h),
                WM_RBUTTONUP => menu(h)?,
                _ => {}
            },
            WM_COMMAND => match w.0 & 65535 {
                1 => open(h),
                2 => action(h, Action::Quit),
                3 => {
                    open(h);
                    action(h, Action::Export)
                }
                _ => {}
            },
            WM_TIMER if w.0 == TRAY_RETRY => update_tray(h, NIM_MODIFY),
            WM_TIMER if BENCH.get() => bench::tick(h)?,
            actions::DETAILS => {
                actions::reply(h);
                VIEW.with_borrow_mut(|v| {
                    v.scroll = v.scroll.min(v.layout(layout.width, layout.height).limit())
                });
            }
            actions::COUNT => actions::counted(h),
            actions::SAVED => actions::saved(h),
            UPDATE => {
                let mut refresh = false;
                let mut cleared = None;
                MONITOR.with_borrow(|worker| {
                    if let Some(worker) = worker {
                        VIEW.with_borrow_mut(|v| {
                            for u in worker.updates.try_iter() {
                                match &u {
                                    monitoring::Update::Cleared(res) => {
                                        cleared = Some(res.clone());
                                        if res.is_ok() {
                                            actions::reset_queries();
                                            v.pending = false;
                                            v.ticket += 1;
                                            v.filter.day = None;
                                            v.filter.index = 0;
                                            v.details = Default::default();
                                            v.scroll = 0.;
                                        }
                                    }
                                    monitoring::Update::Poll { saved: true, .. } => refresh = true,
                                    _ => {}
                                }
                                v.data.apply(u);
                            }
                        });
                    }
                });
                if let Some(res) = cleared {
                    actions::message(
                        h,
                        &res.map_or_else(
                            |e| format!("Ошибка очистки. {e}"),
                            |_| "История очищена".into(),
                        ),
                    );
                }
                if refresh
                    && IsWindowVisible(h).as_bool()
                    && VIEW.with_borrow(|v| {
                        matches!(v.filter.page, Page::Health | Page::Sessions)
                            || v.filter.page == Page::Log
                                && v.filter.index == 0
                                && v.filter.day.is_none()
                    })
                {
                    actions::refresh(h)
                }
                if refresh && VIEW.with_borrow(|v| matches!(v.dialog, Some(Dialog::Export(_)))) {
                    actions::count(h);
                }
                update_tray(h, NIM_MODIFY);
                if IsWindowVisible(h).as_bool() {
                    redraw(h);
                }
            }
            WM_POWERBROADCAST => {
                match w.0 as u32 {
                    PBT_APMSUSPEND => control(Control::Suspend),
                    PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMECRITICAL | PBT_APMRESUMESUSPEND => {
                        control(Control::Resume)
                    }
                    PBT_APMPOWERSTATUSCHANGE | PBT_APMBATTERYLOW => control(Control::Power),
                    _ => {}
                }
                return Ok(LRESULT(1));
            }
            WM_DEVICECHANGE if matches!(w.0 as u32, DBT_DEVNODES_CHANGED | 0x8000 | 0x8004) => {
                control(Control::Devices)
            }
            WM_DESTROY => {
                MONITOR.set(None);
                let _ = notify(h, NIM_DELETE);
                PostQuitMessage(0);
            }
            _ if msg != 0 && msg == RESTART.get() => update_tray(h, NIM_ADD),
            _ => return Ok(DefWindowProcW(h, msg, w, l)),
        }
        Ok(LRESULT(0))
    }
}
pub mod battery;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tray_fallback_and_plain_spaces() {
        let mut attempts = Vec::new();
        assert!(tray_attempt(NIM_MODIFY, |msg| {
            attempts.push(msg);
            msg == NIM_ADD
        }));
        assert_eq!(attempts, [NIM_MODIFY, NIM_ADD]);
        assert!(!tray_attempt(NIM_MODIFY, |_| false));
        assert!(tray_attempt(NIM_ADD, |_| true));
        let mut d = crate::app::Dashboard::default();
        d.apply(monitoring::Update::Poll {
            reading: crate::domain::Reading {
                percent: Some(99),
                state: crate::domain::State::Charging,
                ..Default::default()
            },
            saved: true,
            eta: Default::default(),
        });
        assert!(tray_text(&d).contains("Расчёт времени"));
        d.eta = Some(180.);
        assert_eq!(
            tray_text(&d),
            "Volt 99%  До полной зарядки ≈ 3 мин\nУверенность низкая"
        );
        d.latest.state = crate::domain::State::Discharging;
        d.eta = Some(3900.);
        assert_eq!(
            tray_text(&d),
            "Volt 99%  До разрядки ≈ 1 ч 05 мин\nУверенность низкая"
        );
        d.latest.state = crate::domain::State::Full;
        assert_eq!(tray_text(&d), "Volt 99%  Заряжен");
    }
}
