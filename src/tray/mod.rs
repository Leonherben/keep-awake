use crate::state::InhibitMode;
use std::time::Duration;

#[derive(Debug, Clone)]
pub enum TrayCommand {
    Toggle,
    SetDuration(Option<Duration>),
    SetMode(InhibitMode),
    DisplayOff,
    Sleep,
    Quit,
}

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::{TrayHandle, spawn_tray};

#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
pub use windows::{TrayHandle, spawn_tray};

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::{TrayHandle, run_with_tray};
