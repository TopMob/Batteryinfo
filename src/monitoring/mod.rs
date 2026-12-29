mod sampling;
use crate::{
    analytics::adaptive::{Estimate, Predictor, Profile},
    domain::Reading,
    storage::History,
};
use sampling::Plan;
use std::{
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
    thread,
    time::{Duration, Instant},
};

pub enum Control {
    Overview(bool),
    Seed(Box<Profile>),
    Power,
    Devices,
    Suspend,
    Resume,
    Clear,
    Stop,
}
pub enum Update {
    History(Vec<Reading>),
    Poll {
        reading: Reading,
        saved: bool,
        eta: Estimate,
    },
    HistoryFailed(String),
    Failed(String),
    Cleared(Result<(), String>),
}
pub struct Monitor {
    pub commands: Sender<Control>,
    pub updates: Receiver<Update>,
    worker: Option<thread::JoinHandle<()>>,
}
impl Drop for Monitor {
    fn drop(&mut self) {
        let _ = self.commands.send(Control::Stop);
        if let Some(h) = self.worker.take() {
            let _ = h.join();
        }
    }
}
fn open() -> Result<History, Box<dyn std::error::Error>> {
    let path = crate::storage::database().ok_or("LOCALAPPDATA недоступен")?;
    std::fs::create_dir_all(path.parent().unwrap())?;
    Ok(History::open(&path)?)
}
pub fn start(
    read: impl FnMut(bool) -> Reading + Send + 'static,
    notify: impl Fn() + Send + 'static,
) -> Monitor {
    let through = chrono::Local::now().fixed_offset();
    let monitor = start_with(open, read, notify);
    let commands = monitor.commands.clone();
    // Read a consistent snapshot off both the writer and window threads.
    thread::spawn(move || {
        let Ok(db) = History::reader() else { return };
        let mut replay = Predictor::default();
        if db
            .visit::<rusqlite::Error>(
                Some(through - chrono::Duration::days(90)),
                Some(through),
                |r| {
                    replay.update(&r, true);
                    Ok(())
                },
            )
            .is_ok()
        {
            let _ = commands.send(Control::Seed(Box::new(replay.profile())));
        }
    });
    monitor
}
fn start_with(
    open: impl Fn() -> Result<History, Box<dyn std::error::Error>> + Send + 'static,
    mut read: impl FnMut(bool) -> Reading + Send + 'static,
    notify: impl Fn() + Send + 'static,
) -> Monitor {
    let (commands, rx) = mpsc::channel();
    let (tx, updates) = mpsc::channel();
    let worker = thread::spawn(move || {
        let send = |update| {
            if tx.send(update).is_ok() {
                notify();
            }
        };
        let epoch = Instant::now();
        let tick = || epoch.elapsed().as_millis() as u64;
        let mut plan = Plan::start(0);
        let mut forecast = Predictor::default();
        let mut accept_seed = true;
        let mut history: Option<History> = None;
        let mut retry_week = None;
        let mut suspended = false;
        let mut preview: Option<u64> = None;
        let mut invalidate = true;
        let mut resumed: Option<u64> = None;
        loop {
            let command = if suspended {
                rx.recv().map_err(|_| RecvTimeoutError::Disconnected)
            } else {
                let due = plan.due().min(preview.unwrap_or(u64::MAX));
                rx.recv_timeout(Duration::from_millis(due.saturating_sub(tick())))
            };
            let now = tick();
            match command {
                Ok(Control::Stop) | Err(RecvTimeoutError::Disconnected) => break,
                Ok(Control::Seed(profile)) => {
                    if accept_seed {
                        forecast.seed(*profile);
                    }
                }
                Ok(Control::Clear) => {
                    let result = history
                        .as_ref()
                        .ok_or("Хранилище недоступно".to_string())
                        .and_then(|db| db.clear().map_err(|e| e.to_string()));
                    if result.is_ok() {
                        retry_week = None;
                        plan = Plan::start(now + 60000);
                        forecast = Predictor::default();
                        accept_seed = false;
                    }
                    send(Update::Cleared(result));
                    continue;
                }
                Ok(Control::Overview(visible)) => preview = visible.then_some(now),
                Ok(Control::Suspend) => suspended = true,
                Ok(Control::Resume) => {
                    if suspended || resumed.is_none_or(|t| now - t >= 5000) {
                        invalidate = true;
                        plan = Plan::start(now);
                        suspended = false;
                        resumed = Some(now);
                        forecast.interrupt();
                    }
                }
                Ok(Control::Devices) => {
                    invalidate = true;
                    plan.signal(now);
                }
                Ok(Control::Power) => plan.signal(now),
                Err(RecvTimeoutError::Timeout) => {}
            }
            let scheduled = now >= plan.due();
            if suspended || (!scheduled && preview.is_none_or(|due| now < due)) {
                continue;
            }
            let mut r = read(std::mem::take(&mut invalidate));
            if preview.is_some() {
                preview = Some(tick() + 1000);
            }
            // Extra panel samples must not advance recording deadlines, clear
            // pending power notifications, or open SQLite during retry backoff.
            if !scheduled {
                let eta = forecast.update(&r, false);
                send(Update::Poll {
                    reading: r,
                    saved: false,
                    eta,
                });
                continue;
            }
            let save = plan.observe(now, &mut r);
            let write = (|| -> Result<(), Box<dyn std::error::Error>> {
                if history.is_none() {
                    history = Some(open()?);
                    retry_week = Some(now);
                }
                if let Some(db) = history.as_ref() {
                    if retry_week.is_some_and(|due| now >= due) {
                        match db.week(r.time) {
                            Ok(rows) => {
                                send(Update::History(rows));
                                retry_week = None;
                            }
                            Err(e) => {
                                send(Update::HistoryFailed(e.to_string()));
                                retry_week = Some(now + 300_000);
                            }
                        }
                    }
                    if save {
                        db.add(&r)?;
                    }
                }
                Ok(())
            })();
            let eta = forecast.update(&r, save && write.is_ok());
            let failed = write.err();
            send(Update::Poll {
                reading: r,
                saved: save && failed.is_none(),
                eta,
            });
            if let Some(err) = failed {
                send(Update::Failed(err.to_string()));
                history = None;
                plan = Plan::start(tick() + 15000);
                forecast.interrupt();
            }
        }
    });
    Monitor {
        commands,
        updates,
        worker: Some(worker),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn db() -> Result<History, Box<dyn std::error::Error>> {
        Ok(History::open(std::path::Path::new(":memory:"))?)
    }
    fn next(m: &Monitor) -> Update {
        m.updates.recv_timeout(Duration::from_secs(3)).unwrap()
    }
    #[test]
    fn suspend_resume_reopens_devices_once_and_breaks_session() {
        let m = start_with(
            db,
            |refresh| {
                assert!(refresh);
                Reading::default()
            },
            || {},
        );
        assert!(matches!(next(&m), Update::History(_)));
        assert!(matches!(next(&m), Update::Poll { saved: true, .. }));
        for c in [Control::Suspend, Control::Power, Control::Devices] {
            m.commands.send(c).unwrap();
        }
        assert!(matches!(
            m.updates.recv_timeout(Duration::from_millis(400)),
            Err(RecvTimeoutError::Timeout)
        ));
        for _ in 0..2 {
            m.commands.send(Control::Resume).unwrap();
        }
        assert!(matches!(next(&m),Update::Poll{saved:true,reading,..} if reading.break_before));
        assert!(matches!(
            m.updates.recv_timeout(Duration::from_millis(100)),
            Err(RecvTimeoutError::Timeout)
        ));
    }
    #[test]
    fn invalid_history_row_does_not_block_insert() {
        let m = start_with(
            || {
                let h = db()?;
                h.add(&Reading::default())?;
                h.test_sql("UPDATE readings SET offset_minutes=99999");
                Ok(h)
            },
            |_| Reading::default(),
            || {},
        );
        assert!(matches!(next(&m), Update::HistoryFailed(_)));
        assert!(matches!(next(&m), Update::Poll { saved: true, .. }));
    }
    #[test]
    fn failed_insert_is_not_counted_and_resume_recovers() {
        let first = std::sync::atomic::AtomicBool::new(true);
        let m = start_with(
            move || {
                let h = db()?;
                if first.swap(false, std::sync::atomic::Ordering::Relaxed) {
                    h.test_sql("PRAGMA query_only=ON");
                }
                Ok(h)
            },
            |_| Reading::default(),
            || {},
        );
        assert!(matches!(next(&m), Update::History(_)));
        assert!(matches!(next(&m), Update::Poll { saved: false, .. }));
        assert!(matches!(next(&m), Update::Failed(_)));
        m.commands.send(Control::Suspend).unwrap();
        m.commands.send(Control::Resume).unwrap();
        assert!(matches!(next(&m), Update::History(_)));
        assert!(matches!(next(&m), Update::Poll { saved: true, .. }));
    }

    #[test]
    fn overview_immediate_then_each_second_without_extra_writes() {
        let m = start_with(db, |_| Reading::default(), || {});
        assert!(matches!(next(&m), Update::History(_)));
        assert!(matches!(next(&m), Update::Poll { saved: true, .. }));
        m.commands.send(Control::Overview(true)).unwrap();
        assert!(matches!(
            m.updates.recv_timeout(Duration::from_millis(750)),
            Ok(Update::Poll { saved: false, .. })
        ));
        let start = Instant::now();
        assert!(matches!(next(&m), Update::Poll { saved: false, .. }));
        assert!(start.elapsed() >= Duration::from_millis(900));
        m.commands.send(Control::Overview(false)).unwrap();
        assert!(matches!(
            m.updates.recv_timeout(Duration::from_millis(1150)),
            Err(RecvTimeoutError::Timeout)
        ));
        m.commands.send(Control::Suspend).unwrap();
        m.commands.send(Control::Overview(true)).unwrap();
        assert!(matches!(
            m.updates.recv_timeout(Duration::from_millis(150)),
            Err(RecvTimeoutError::Timeout)
        ));
        m.commands.send(Control::Resume).unwrap();
        assert!(matches!(next(&m), Update::Poll { saved: true, .. }));
    }
}
