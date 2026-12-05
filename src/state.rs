use crate::i18n;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InhibitMode {
    DisplayAndSystem,
    SystemOnly,
}

impl InhibitMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::DisplayAndSystem => "display",
            Self::SystemOnly => "system",
        }
    }

    pub fn from_wire(s: &str) -> Option<Self> {
        match s.trim() {
            "display" => Some(Self::DisplayAndSystem),
            "system" => Some(Self::SystemOnly),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        let s = i18n::tr();
        match self {
            Self::DisplayAndSystem => s.mode_display,
            Self::SystemOnly => s.mode_system,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DurationPreset {
    Indefinite,
    Min30,
    Hour1,
    Hour2,
    Hour4,
    Custom,
}

impl DurationPreset {
    pub const MENU_OPTIONS: [Self; 5] = [
        Self::Indefinite,
        Self::Min30,
        Self::Hour1,
        Self::Hour2,
        Self::Hour4,
    ];

    pub fn from_duration(dur: Option<Duration>) -> Self {
        match dur.map(|d| d.as_secs()) {
            None => Self::Indefinite,
            Some(1800) => Self::Min30,
            Some(3600) => Self::Hour1,
            Some(7200) => Self::Hour2,
            Some(14400) => Self::Hour4,
            Some(_) => Self::Custom,
        }
    }

    pub fn to_duration(self) -> Option<Duration> {
        match self {
            Self::Indefinite | Self::Custom => None,
            Self::Min30 => Some(Duration::from_secs(1800)),
            Self::Hour1 => Some(Duration::from_secs(3600)),
            Self::Hour2 => Some(Duration::from_secs(7200)),
            Self::Hour4 => Some(Duration::from_secs(14400)),
        }
    }

    pub fn menu_index(self) -> Option<usize> {
        match self {
            Self::Indefinite => Some(0),
            Self::Min30 => Some(1),
            Self::Hour1 => Some(2),
            Self::Hour2 => Some(3),
            Self::Hour4 => Some(4),
            Self::Custom => None,
        }
    }

    pub fn from_menu_index(idx: usize) -> Self {
        Self::MENU_OPTIONS.get(idx).copied().unwrap_or(Self::Indefinite)
    }

    pub fn label(self) -> &'static str {
        let s = i18n::tr();
        match self {
            Self::Indefinite | Self::Custom => s.indefinite,
            Self::Min30 => s.preset_30m,
            Self::Hour1 => s.preset_1h,
            Self::Hour2 => s.preset_2h,
            Self::Hour4 => s.preset_4h,
        }
    }
}

#[derive(Debug, Clone)]
pub struct AppState {
    pub active: bool,
    pub mode: InhibitMode,
    pub preset: DurationPreset,
    pub configured_duration: Option<Duration>,
    pub started_at: Instant,
    pub deadline: Option<Instant>,
}

impl AppState {
    pub fn new(
        active: bool,
        mode: InhibitMode,
        duration: Option<Duration>,
        now: Instant,
    ) -> Self {
        Self {
            active,
            mode,
            preset: DurationPreset::from_duration(duration),
            configured_duration: duration,
            started_at: now,
            deadline: if active { duration.map(|d| now + d) } else { None },
        }
    }

    pub fn toggle(&mut self, now: Instant) -> bool {
        self.set_active(!self.active, now)
    }

    pub fn set_active(&mut self, active: bool, now: Instant) -> bool {
        if self.active == active {
            return false;
        }
        self.active = active;
        if active {
            self.started_at = now;
            self.deadline = self.configured_duration.map(|d| now + d);
        } else {
            self.deadline = None;
        }
        true
    }

    pub fn set_duration(&mut self, duration: Option<Duration>, now: Instant) -> bool {
        self.preset = DurationPreset::from_duration(duration);
        self.configured_duration = duration;
        self.active = true;
        self.started_at = now;
        self.deadline = duration.map(|d| now + d);
        true
    }

    pub fn set_mode(&mut self, mode: InhibitMode) -> bool {
        if self.mode == mode {
            return false;
        }
        self.mode = mode;
        true
    }

    /// Returns `true` if a countdown timer just expired and auto-paused the session.
    pub fn check_expiry(&mut self, now: Instant) -> bool {
        if self.active
            && let Some(deadline) = self.deadline
            && now >= deadline
        {
            self.active = false;
            self.deadline = None;
            return true;
        }
        false
    }

    pub fn elapsed(&self, now: Instant) -> Duration {
        if self.active {
            now.saturating_duration_since(self.started_at)
        } else {
            Duration::ZERO
        }
    }

    pub fn remaining(&self, now: Instant) -> Option<Duration> {
        if !self.active {
            return None;
        }
        self.deadline.map(|d| d.saturating_duration_since(now))
    }

    pub fn tray_view(&self, now: Instant) -> TrayView {
        let s = i18n::tr();
        let status_line = if !self.active {
            format!("○ {}", s.paused)
        } else if let Some(rem) = self.remaining(now) {
            format!(
                "● {} · {} {}",
                s.active,
                format_compact_duration(rem),
                s.left_suffix
            )
        } else {
            format!(
                "● {} · {}",
                s.active,
                format_compact_duration(self.elapsed(now))
            )
        };

        let tooltip = if self.active {
            format!("{} — {}\n{}", s.app_name, status_line, self.mode.label())
        } else {
            format!("{} — {}", s.app_name, s.paused)
        };

        let custom_label = if self.preset == DurationPreset::Custom
            && let Some(dur) = self.configured_duration
        {
            format!("{} ({})", s.menu_custom.trim_end_matches("..."), format_compact_duration(dur))
        } else {
            s.menu_custom.to_string()
        };

        TrayView {
            active: self.active,
            mode: self.mode,
            preset: self.preset,
            custom_label,
            status_line,
            tooltip,
        }
    }

    pub fn snapshot(&self, now: Instant, pid: u32, backend: &str) -> StatusSnapshot {
        StatusSnapshot {
            running: true,
            active: self.active,
            mode: self.mode,
            elapsed_secs: self.elapsed(now).as_secs(),
            remaining_secs: self.remaining(now).map(|d| d.as_secs()),
            pid,
            backend: backend.to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayView {
    pub active: bool,
    pub mode: InhibitMode,
    pub preset: DurationPreset,
    pub custom_label: String,
    pub status_line: String,
    pub tooltip: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusSnapshot {
    pub running: bool,
    pub active: bool,
    pub mode: InhibitMode,
    pub elapsed_secs: u64,
    pub remaining_secs: Option<u64>,
    pub pid: u32,
    pub backend: String,
}

impl StatusSnapshot {
    pub fn stopped() -> Self {
        Self {
            running: false,
            active: false,
            mode: InhibitMode::DisplayAndSystem,
            elapsed_secs: 0,
            remaining_secs: None,
            pid: 0,
            backend: String::new(),
        }
    }

    pub fn to_json(&self) -> String {
        let rem = match self.remaining_secs {
            Some(v) => v.to_string(),
            None => "null".to_string(),
        };
        format!(
            "{{\"running\":{},\"active\":{},\"mode\":\"{}\",\"elapsed_secs\":{},\"remaining_secs\":{},\"pid\":{},\"backend\":\"{}\"}}",
            self.running,
            self.active,
            self.mode.as_str(),
            self.elapsed_secs,
            rem,
            self.pid,
            escape_json(&self.backend),
        )
    }

    pub fn to_human(&self) -> String {
        let s = i18n::tr();
        if !self.running {
            return format!("○ {}", s.not_running);
        }
        if !self.active {
            return format!("○ {} (PID: {})", s.paused, self.pid);
        }
        let timing = match self.remaining_secs {
            Some(r) => format!(
                "{} {}",
                format_compact_duration(Duration::from_secs(r)),
                s.left_suffix
            ),
            None => format_compact_duration(Duration::from_secs(self.elapsed_secs)),
        };
        if self.backend.is_empty() {
            format!(
                "● {} | {} | {} | PID {}",
                s.active,
                self.mode.label(),
                timing,
                self.pid
            )
        } else {
            format!(
                "● {} | {} | {} | PID {} ({})",
                s.active,
                self.mode.label(),
                timing,
                self.pid,
                self.backend
            )
        }
    }
}

pub fn format_compact_duration(dur: Duration) -> String {
    let secs = dur.as_secs();
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    if h > 0 {
        format!("{h}h {m:02}m")
    } else if m > 0 {
        format!("{m}m")
    } else {
        format!("{s}s")
    }
}

fn escape_json(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_transitions_and_expiry() {
        let t0 = Instant::now();
        let mut st = AppState::new(
            true,
            InhibitMode::DisplayAndSystem,
            Some(Duration::from_secs(1800)),
            t0,
        );
        assert!(st.active);
        assert_eq!(st.preset, DurationPreset::Min30);
        assert!(!st.check_expiry(t0 + Duration::from_secs(1799)));
        assert!(st.check_expiry(t0 + Duration::from_secs(1800)));
        assert!(!st.active);
        assert!(st.remaining(t0 + Duration::from_secs(1800)).is_none());

        // Resuming reapplies the preset countdown
        assert!(st.toggle(t0 + Duration::from_secs(2000)));
        assert!(st.active);
        assert_eq!(
            st.remaining(t0 + Duration::from_secs(2000)),
            Some(Duration::from_secs(1800))
        );

        // Custom duration is preserved across pause/resume and hides preset checkmark
        let custom = Duration::from_secs(45 * 60);
        st.set_duration(Some(custom), t0 + Duration::from_secs(2100));
        assert_eq!(st.preset, DurationPreset::Custom);
        assert_eq!(st.preset.menu_index(), None);
        let view = st.tray_view(t0 + Duration::from_secs(2100));
        assert!(view.custom_label.contains("45m"));
        st.set_active(false, t0 + Duration::from_secs(2200));
        st.set_active(true, t0 + Duration::from_secs(2300));
        assert_eq!(st.remaining(t0 + Duration::from_secs(2300)), Some(custom));
    }

    #[test]
    fn json_snapshot_format() {
        let snap = StatusSnapshot {
            running: true,
            active: true,
            mode: InhibitMode::SystemOnly,
            elapsed_secs: 90,
            remaining_secs: Some(1710),
            pid: 4242,
            backend: "login1+portal".into(),
        };
        assert_eq!(
            snap.to_json(),
            r#"{"running":true,"active":true,"mode":"system","elapsed_secs":90,"remaining_secs":1710,"pid":4242,"backend":"login1+portal"}"#
        );
    }

    #[test]
    fn formats_compact_durations() {
        assert_eq!(format_compact_duration(Duration::from_secs(42)), "42s");
        assert_eq!(format_compact_duration(Duration::from_secs(600)), "10m");
        assert_eq!(format_compact_duration(Duration::from_secs(5400)), "1h 30m");
    }
}
