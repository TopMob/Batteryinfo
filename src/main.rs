#![windows_subsystem = "windows"]
mod analytics;
mod app;
mod domain;
mod export;
mod graphics;
mod monitoring;
mod platform;
mod storage;
mod ui;
fn main() -> windows::core::Result<()> {
    let has = |name: &str| std::env::args().any(|a| a == name);
    if has("--snapshots") || has("--live-snapshot") {
        platform::snapshots(has("--live-snapshot"))
    } else {
        platform::run(has("--tray"), has("--bench"), has("--demo"))
    }
}
