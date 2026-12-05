use crate::inhibitor::SleepInhibitor;
use crate::state::InhibitMode;
use std::thread::ThreadId;
use windows_sys::Win32::System::Power::{
    ES_AWAYMODE_REQUIRED, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED,
    SetThreadExecutionState,
};

/// Win32 sleep inhibitor pinned to the thread that constructs it.
///
/// `SetThreadExecutionState` is thread-local in Windows, so all `apply()` and `Drop`
/// calls MUST run on the same OS thread.
pub struct WindowsInhibitor {
    owner_thread: ThreadId,
    active_mode: Option<InhibitMode>,
}

impl WindowsInhibitor {
    pub fn new() -> Self {
        Self {
            owner_thread: std::thread::current().id(),
            active_mode: None,
        }
    }

    fn clear(&mut self) {
        debug_assert_eq!(
            self.owner_thread,
            std::thread::current().id(),
            "WindowsInhibitor must be cleared on its owner thread"
        );
        if self.active_mode.is_some() {
            unsafe {
                SetThreadExecutionState(ES_CONTINUOUS);
            }
            self.active_mode = None;
        }
    }
}

impl SleepInhibitor for WindowsInhibitor {
    fn apply(&mut self, active: bool, mode: InhibitMode) {
        debug_assert_eq!(
            self.owner_thread,
            std::thread::current().id(),
            "WindowsInhibitor::apply must run on its owner thread"
        );
        if !active {
            self.clear();
            return;
        }
        if self.active_mode == Some(mode) {
            return;
        }

        let flags = match mode {
            InhibitMode::DisplayAndSystem => {
                ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED | ES_AWAYMODE_REQUIRED
            }
            InhibitMode::SystemOnly => ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_AWAYMODE_REQUIRED,
        };

        let prev = unsafe { SetThreadExecutionState(flags) };
        if prev != 0 {
            self.active_mode = Some(mode);
        }
    }

    fn is_active(&self) -> bool {
        self.active_mode.is_some()
    }

    fn backend_summary(&self) -> String {
        if self.active_mode.is_some() {
            "win32".into()
        } else {
            String::new()
        }
    }
}

impl Drop for WindowsInhibitor {
    fn drop(&mut self) {
        self.clear();
    }
}
