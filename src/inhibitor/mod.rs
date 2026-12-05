use crate::state::InhibitMode;

pub trait SleepInhibitor {
    fn apply(&mut self, active: bool, mode: InhibitMode);
    fn is_active(&self) -> bool;
    fn backend_summary(&self) -> String;
    fn tick_idle(&mut self) {}
    fn notify(&self, _summary: &str, _body: &str) {}
}

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::LinuxInhibitor as PlatformInhibitor;

#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
pub use windows::WindowsInhibitor as PlatformInhibitor;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::MacOsInhibitor as PlatformInhibitor;
