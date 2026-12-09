use crate::state::{InhibitMode, StatusSnapshot};
use std::time::Duration;

#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub use unix::{send_request, start_server};

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{send_request, start_server};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IpcRequest {
    Status,
    Toggle,
    Pause,
    Resume,
    Stop,
    SetDuration(Option<Duration>),
    SetMode(InhibitMode),
    DisplayOff,
    Sleep,
}

impl IpcRequest {
    pub fn to_wire(&self) -> String {
        match self {
            Self::Status => "STATUS".into(),
            Self::Toggle => "TOGGLE".into(),
            Self::Pause => "PAUSE".into(),
            Self::Resume => "RESUME".into(),
            Self::Stop => "STOP".into(),
            Self::SetDuration(None) => "SET_DURATION inf".into(),
            Self::SetDuration(Some(d)) => format!("SET_DURATION {}", d.as_secs()),
            Self::SetMode(m) => format!("SET_MODE {}", m.as_str()),
            Self::DisplayOff => "DISPLAY_OFF".into(),
            Self::Sleep => "SLEEP".into(),
        }
    }

    pub fn from_wire(line: &str) -> Result<Self, String> {
        let trimmed = line.trim();
        let mut parts = trimmed.split_whitespace();
        match parts.next() {
            Some("STATUS") => Ok(Self::Status),
            Some("TOGGLE") => Ok(Self::Toggle),
            Some("PAUSE") => Ok(Self::Pause),
            Some("RESUME") => Ok(Self::Resume),
            Some("STOP") => Ok(Self::Stop),
            Some("DISPLAY_OFF") => Ok(Self::DisplayOff),
            Some("SLEEP") => Ok(Self::Sleep),
            Some("SET_DURATION") => match parts.next() {
                Some("inf") => Ok(Self::SetDuration(None)),
                Some(secs) => secs
                    .parse::<u64>()
                    .map(|s| Self::SetDuration(Some(Duration::from_secs(s))))
                    .map_err(|_| format!("invalid duration `{secs}`")),
                None => Err("missing duration argument".into()),
            },
            Some("SET_MODE") => match parts.next().and_then(InhibitMode::from_wire) {
                Some(m) => Ok(Self::SetMode(m)),
                None => Err("invalid mode argument".into()),
            },
            other => Err(format!("unknown IPC command `{}`", other.unwrap_or(""))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IpcResponse {
    Ok(StatusSnapshot),
    Err(String),
}

impl IpcResponse {
    pub fn to_wire(&self) -> String {
        match self {
            Self::Ok(s) => format!(
                "OK {} {} {} {} {} {} {}\n",
                u8::from(s.running),
                u8::from(s.active),
                s.mode.as_str(),
                s.elapsed_secs,
                s.remaining_secs
                    .map(|v| v.to_string())
                    .unwrap_or_else(|| "-".into()),
                s.pid,
                s.backend.replace(' ', "_"),
            ),
            Self::Err(msg) => format!("ERR {}\n", msg.replace('\n', " ")),
        }
    }

    pub fn from_wire(line: &str) -> Result<Self, String> {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("ERR ") {
            return Ok(Self::Err(rest.to_string()));
        }
        let Some(rest) = trimmed.strip_prefix("OK ") else {
            return Err(format!("malformed IPC response: `{trimmed}`"));
        };
        let mut parts = rest.splitn(7, ' ');
        let running = parts.next() == Some("1");
        let active = parts.next() == Some("1");
        let mode = parts
            .next()
            .and_then(InhibitMode::from_wire)
            .unwrap_or(InhibitMode::DisplayAndSystem);
        let elapsed_secs = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0);
        let remaining_secs = match parts.next() {
            Some("-") | None => None,
            Some(v) => v.parse().ok(),
        };
        let pid = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0);
        let backend = parts.next().unwrap_or("").to_string();

        Ok(Self::Ok(StatusSnapshot {
            running,
            active,
            mode,
            elapsed_secs,
            remaining_secs,
            pid,
            backend,
        }))
    }
}

#[derive(Debug)]
pub enum StartError {
    AlreadyRunning,
    Io(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ipc_wire_roundtrip() {
        for req in [
            IpcRequest::Status,
            IpcRequest::Toggle,
            IpcRequest::Pause,
            IpcRequest::Resume,
            IpcRequest::Stop,
            IpcRequest::SetDuration(None),
            IpcRequest::SetDuration(Some(Duration::from_secs(3600))),
            IpcRequest::SetMode(InhibitMode::SystemOnly),
            IpcRequest::DisplayOff,
            IpcRequest::Sleep,
        ] {
            let wire = req.to_wire();
            assert_eq!(IpcRequest::from_wire(&wire).unwrap(), req);
        }

        let snap = StatusSnapshot {
            running: true,
            active: true,
            mode: InhibitMode::DisplayAndSystem,
            elapsed_secs: 120,
            remaining_secs: Some(600),
            pid: 999,
            backend: "logind+portal".into(),
        };
        let resp = IpcResponse::Ok(snap.clone());
        assert_eq!(IpcResponse::from_wire(&resp.to_wire()).unwrap(), resp);
    }
}
