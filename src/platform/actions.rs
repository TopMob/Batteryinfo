use super::*;
use crate::{
    app::queries::{Page, Queries, SIZE},
    storage::History,
    ui::dialog::Dialog,
};
use std::sync::mpsc::{Receiver, channel};
pub(super) const DETAILS: u32 = WM_APP + 12;
pub(super) const COUNT: u32 = WM_APP + 14;
struct Counter {
    tx: std::sync::mpsc::Sender<(u64, crate::export::Selection)>,
    rx: Receiver<(u64, std::result::Result<i64, String>)>,
}
impl Counter {
    fn new(h: HWND) -> Self {
        let (tx, requests) = channel::<(u64, crate::export::Selection)>();
        let (send, rx) = channel();
        let notify = wake(h, COUNT);
        std::thread::spawn(move || {
            while let Ok(request) = requests.recv() {
                let (id, sel) = requests.try_iter().last().unwrap_or(request);
                let result = History::reader()
                    .and_then(|db| sel.count(&db))
                    .map_err(|e| e.to_string());
                if send.send((id, result)).is_err() {
                    break;
                }
                notify();
            }
        });
        Self { tx, rx }
    }
}
pub(super) fn count(h: HWND) {
    VIEW.with_borrow_mut(|v| {
        v.count_id += 1;
        if v.data.demo {
            v.count_demo();
            return;
        }
        let Some(Dialog::Export(o)) = &v.dialog else {
            return;
        };
        let selection = o.selection(v);
        let Some(Dialog::Export(o)) = &mut v.dialog else {
            return;
        };
        o.count = None;
        match selection {
            Err(e) => o.count = Some(Err(e)),
            Ok(sel) => COUNTER.with_borrow_mut(|slot| {
                let _ = slot
                    .get_or_insert_with(|| Counter::new(h))
                    .tx
                    .send((v.count_id, sel));
            }),
        }
    })
}
pub(super) fn counted(h: HWND) {
    COUNTER.with_borrow(|slot| {
        if let Some(c) = slot {
            VIEW.with_borrow_mut(|v| {
                for (id, result) in c.rx.try_iter() {
                    if id == v.count_id
                        && let Some(Dialog::Export(o)) = &mut v.dialog
                    {
                        o.count = Some(result);
                    }
                }
            });
        }
    });
    redraw(h)
}
pub(super) const SAVED: u32 = WM_APP + 13;
type SaveResult = std::result::Result<std::path::PathBuf, String>;
thread_local! {
    static COUNTER:RefCell<Option<Counter>>=const{RefCell::new(None)};
    static QUERIES:RefCell<Option<Queries>>=const{RefCell::new(None)};
    static OUTPUT:RefCell<Option<Receiver<SaveResult>>>=const{RefCell::new(None)};
}
pub(super) fn message(h: HWND, text: &str) {
    // SAFETY: the owner window and UTF-16 message live through the modal loop.
    unsafe {
        MessageBoxW(
            Some(h),
            &windows::core::HSTRING::from(text),
            TITLE,
            MB_OK | MB_ICONINFORMATION,
        );
    }
}
fn wake(h: HWND, msg: u32) -> impl Fn() + Send + 'static {
    let id = h.0 as usize;
    move || {
        // SAFETY: transmit no pointers. A destroyed owner can safely reject the wake-up.
        unsafe {
            let _ = PostMessageW(Some(HWND(id as _)), msg, WPARAM(0), LPARAM(0));
        }
    }
}
pub(super) fn reset_queries() {
    QUERIES.set(None);
}
pub(super) fn refresh(h: HWND) {
    // SAFETY: this is the panel owned by the current UI thread.
    let visible = unsafe { IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool() };
    VIEW.with_borrow_mut(|v| {
        if !v.data.demo {
            control(Control::Overview(
                visible && v.filter.page == Page::Overview,
            ));
        }
        v.ticket += 1;
        v.pending = false;
        if v.filter.page == Page::Settings {
            v.startup = !v.data.demo && system::enabled();
            v.db_label =
                crate::storage::database().map_or(String::new(), |p| p.display().to_string());
            return;
        }
        if v.filter.page == Page::Overview {
            return;
        }
        if v.data.demo {
            v.details = v
                .filter
                .fetch(&crate::app::queries::demo_db(&v.data.rows), &v.data.latest)
                .unwrap();
        } else if v.data.ready {
            QUERIES.with_borrow_mut(|q| {
                let worker = q.get_or_insert_with(|| Queries::new(wake(h, DETAILS)));
                v.pending = worker
                    .send
                    .send((v.ticket, v.filter, v.data.latest.clone()))
                    .is_ok();
            })
        }
    })
}
pub(super) fn reply(h: HWND) {
    let mut error = None;
    QUERIES.with_borrow(|q| {
        let Some(q) = q else { return };
        VIEW.with_borrow_mut(|v| {
            for (ticket, result) in q.results.try_iter() {
                if v.ticket != ticket {
                    continue;
                }
                v.pending = false;
                match result {
                    Ok(data) => {
                        v.filter.index = v.filter.index.min(data.count.saturating_sub(1) / SIZE);
                        v.details = data;
                    }
                    Err(e) => error = Some(e),
                }
            }
        });
    });
    if let Some(e) = error {
        message(h, &format!("Не удалось прочитать историю. {e}"))
    }
    redraw(h)
}
fn save(h: HWND) {
    let options = VIEW.with_borrow(|v| {
        let Some(Dialog::Export(o)) = &v.dialog else {
            return None;
        };
        if v.saving || !matches!(o.count, Some(Ok(1..))) {
            return None;
        }
        Some((o.selection(v), v.data.demo.then(|| v.data.rows.clone())))
    });
    let Some((selection, demo)) = options else {
        return;
    };
    let selection = match selection {
        Ok(s) => s,
        Err(e) => return message(h, &e),
    };
    let path = match system::save_path(h, selection.csv) {
        Ok(Some(path)) => path,
        Ok(None) => return,
        Err(e) => return message(h, &e.to_string()),
    };
    let (tx, rx) = channel();
    OUTPUT.set(Some(rx));
    VIEW.with_borrow_mut(|v| {
        v.saving = true;
        v.dialog = None;
    });
    let notify = wake(h, SAVED);
    std::thread::spawn(move || {
        let result = (|| -> std::result::Result<_, Box<dyn std::error::Error>> {
            let db = if let Some(rows) = demo {
                crate::app::queries::demo_db(&rows)
            } else {
                History::reader()?
            };
            selection.save(&db, &path)?;
            Ok(path)
        })();
        let _ = tx.send(result.map_err(|e| e.to_string()));
        notify()
    });
}
pub(super) fn saved(h: HWND) {
    let Some(result) = OUTPUT.with_borrow(|slot| slot.as_ref()?.try_recv().ok()) else {
        return;
    };
    OUTPUT.set(None);
    VIEW.with_borrow_mut(|v| v.saving = false);
    match result {
        Ok(path) => message(h, &format!("Отчёт сохранён\n{}", path.display())),
        Err(e) => message(h, &format!("Файл не сохранён. {e}")),
    }
    redraw(h)
}
pub(super) fn action(h: HWND, a: Action) {
    match a {
        Action::Close | Action::Minimize => return hide(h),
        Action::Maximize => return maximize(h),
        Action::Quit => {
            if VIEW.with_borrow(|v| v.saving) {
                return message(h, "Дождитесь сохранения отчёта.");
            }
            // SAFETY: dispatch runs on the thread that owns the window.
            unsafe {
                let _ = DestroyWindow(h);
            }
            return;
        }
        Action::Folder => {
            if let Some(path) = crate::storage::database()
                && let Some(dir) = path.parent()
                && let Err(e) = std::process::Command::new("explorer.exe").arg(dir).spawn()
            {
                message(h, &e.to_string())
            }
        }
        Action::Startup => {
            let on = VIEW.with_borrow(|v| !v.startup);
            if let Err(e) = system::startup(on) {
                message(h, &format!("Не удалось изменить автозапуск. {e}"))
            }
            refresh(h)
        }
        Action::Clear => {
            // SAFETY: explicit destructive confirmation defaults to No. No shared borrow spans it.
            if unsafe {
                MessageBoxW(
                    Some(h),
                    w!(
                        "Удалить все замеры, сеансы и рекорды без возможности восстановления?\n\nОтчёты сохранятся. Новая запись начнётся через минуту."
                    ),
                    w!("Очистить историю?"),
                    MB_YESNO | MB_DEFBUTTON2 | MB_ICONWARNING,
                )
            } == IDYES
            {
                control(Control::Clear)
            }
        }
        Action::Save => save(h),
        _ => {
            if VIEW.with_borrow_mut(|v| v.change(a)) {
                refresh(h)
            } else if matches!(a, Action::Export | Action::Span(_) | Action::Toggle(_)) {
                count(h)
            }
        }
    }
    redraw(h)
}
