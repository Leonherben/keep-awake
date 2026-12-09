use crate::state::InhibitMode;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    RunDaemon(DaemonOptions),
    RunCommand {
        mode: InhibitMode,
        program: String,
        args: Vec<String>,
    },
    Status {
        json: bool,
    },
    Stop,
    Toggle,
    Pause,
    Resume,
    SetDuration(Option<Duration>),
    SetMode(InhibitMode),
    DisplayOff,
    Sleep,
    Help,
    Version,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DaemonOptions {
    pub tray: bool,
    pub mode: InhibitMode,
    pub duration: Option<Duration>,
    pub notify: bool,
}

impl Default for DaemonOptions {
    fn default() -> Self {
        Self {
            tray: true,
            mode: InhibitMode::DisplayAndSystem,
            duration: None,
            notify: false,
        }
    }
}

pub fn parse_env() -> Result<Action, String> {
    parse_args(std::env::args().skip(1))
}

pub fn parse_args<I, S>(iter: I) -> Result<Action, String>
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    let raw: Vec<String> = iter.into_iter().map(Into::into).collect();
    let mut opts = DaemonOptions::default();
    let mut subcmd: Option<&'static str> = None;
    let mut json = false;
    let mut explicit_duration = false;
    let mut explicit_mode = false;
    let mut i = 0;

    while i < raw.len() {
        let arg = raw[i].as_str();
        match arg {
            "--" => {
                let rest = &raw[i + 1..];
                if rest.is_empty() {
                    return Err("expected a command after `--`".into());
                }
                return Ok(Action::RunCommand {
                    mode: opts.mode,
                    program: rest[0].clone(),
                    args: rest[1..].to_vec(),
                });
            }
            "-h" | "--help" => return Ok(Action::Help),
            "-V" | "--version" => return Ok(Action::Version),
            "--status" | "status" => subcmd = Some("status"),
            "--stop" | "stop" => subcmd = Some("stop"),
            "--toggle" | "toggle" => subcmd = Some("toggle"),
            "--pause" | "pause" => subcmd = Some("pause"),
            "--resume" | "resume" => subcmd = Some("resume"),
            "--display-off" | "display-off" => subcmd = Some("display-off"),
            "--sleep" | "sleep" => subcmd = Some("sleep"),
            "--json" => json = true,
            "--tray" => opts.tray = true,
            "-n" | "--no-tray" => opts.tray = false,
            "--notify" => opts.notify = true,
            "-s" | "--system-only" => {
                opts.mode = InhibitMode::SystemOnly;
                explicit_mode = true;
            }
            "--display" => {
                opts.mode = InhibitMode::DisplayAndSystem;
                explicit_mode = true;
            }
            "-f" | "--for" => {
                i += 1;
                let val = raw
                    .get(i)
                    .ok_or_else(|| format!("missing duration value after `{arg}`"))?;
                opts.duration = parse_duration_opt(val)?;
                explicit_duration = true;
            }
            _ if arg.starts_with("--for=") => {
                let val = &arg["--for=".len()..];
                opts.duration = parse_duration_opt(val)?;
                explicit_duration = true;
            }
            _ if subcmd.is_none() && arg == "set" => {
                subcmd = Some("set");
            }
            other => {
                return Err(format!(
                    "unknown argument `{other}` (run `keep-awake --help` for usage)"
                ));
            }
        }
        i += 1;
    }

    match subcmd {
        Some("status") => Ok(Action::Status { json }),
        Some("stop") => Ok(Action::Stop),
        Some("toggle") => Ok(Action::Toggle),
        Some("pause") => Ok(Action::Pause),
        Some("resume") => Ok(Action::Resume),
        Some("display-off") => Ok(Action::DisplayOff),
        Some("sleep") => Ok(Action::Sleep),
        Some("set") => {
            if explicit_duration {
                Ok(Action::SetDuration(opts.duration))
            } else if explicit_mode {
                Ok(Action::SetMode(opts.mode))
            } else {
                Err("`set` requires `--for <DURATION>`, `--system-only`, or `--display`".into())
            }
        }
        _ => Ok(Action::RunDaemon(opts)),
    }
}

pub fn parse_duration_opt(input: &str) -> Result<Option<Duration>, String> {
    let s = input.trim().to_ascii_lowercase();
    if matches!(s.as_str(), "inf" | "indefinite" | "forever" | "none" | "0") {
        return Ok(None);
    }
    parse_duration(&s).map(Some)
}

/// Parses human-friendly durations like `"30m"`, `"2h"`, `"1h30m"`, `"90s"`, or plain minutes `"45"`.
pub fn parse_duration(input: &str) -> Result<Duration, String> {
    let s = input.trim().to_ascii_lowercase();
    if s.is_empty() {
        return Err("duration cannot be empty".into());
    }

    // Plain integer defaults to minutes (e.g. "30" -> 30 minutes)
    if s.bytes().all(|b| b.is_ascii_digit()) {
        let mins: u64 = s
            .parse()
            .map_err(|_| format!("invalid duration `{input}`"))?;
        if mins == 0 {
            return Err("duration must be greater than zero".into());
        }
        return Ok(Duration::from_secs(mins.saturating_mul(60)));
    }

    let mut total_secs: u64 = 0;
    let mut num_start: Option<usize> = None;
    let bytes = s.as_bytes();
    let mut idx = 0;

    while idx < bytes.len() {
        if bytes[idx].is_ascii_digit() {
            if num_start.is_none() {
                num_start = Some(idx);
            }
            idx += 1;
            continue;
        }

        let start = num_start.take().ok_or_else(|| {
            format!("invalid duration `{input}` (expected e.g. 30m, 1h30m, 90s)")
        })?;
        let value: u64 = s[start..idx]
            .parse()
            .map_err(|_| format!("invalid number in duration `{input}`"))?;

        let unit_start = idx;
        while idx < bytes.len() && bytes[idx].is_ascii_alphabetic() {
            idx += 1;
        }
        let multiplier = match &s[unit_start..idx] {
            "s" | "sec" | "secs" => 1u64,
            "m" | "min" | "mins" => 60u64,
            "h" | "hr" | "hrs" => 3600u64,
            "d" | "day" | "days" => 86_400u64,
            unit => return Err(format!("unknown time unit `{unit}` in `{input}`")),
        };
        total_secs = total_secs.saturating_add(value.saturating_mul(multiplier));
    }

    if num_start.is_some() {
        return Err(format!(
            "missing unit at end of duration `{input}` (use s, m, h, or d)"
        ));
    }
    if total_secs == 0 {
        return Err("duration must be greater than zero".into());
    }
    Ok(Duration::from_secs(total_secs))
}

pub fn help_text() -> &'static str {
    concat!(
        "keep-awake ",
        env!("CARGO_PKG_VERSION"),
        " — Ultra-compact cross-platform sleep & display inhibitor\n\n",
        "USAGE:\n",
        "  keep-awake [OPTIONS]                 Start daemon (with tray icon by default)\n",
        "  keep-awake status [--json]           Query running daemon status\n",
        "  keep-awake toggle | pause | resume   Control active state on running daemon\n",
        "  keep-awake set --for <DURATION>      Update timer on running daemon\n",
        "  keep-awake display-off               Turn monitor(s) off immediately\n",
        "  keep-awake sleep                     Release locks and put computer to sleep\n",
        "  keep-awake stop                      Gracefully stop running daemon\n",
        "  keep-awake [OPTIONS] -- <CMD> [...]  Stay awake while <CMD> runs\n\n",
        "OPTIONS:\n",
        "  -f, --for <DURATION>   Auto-pause after duration (e.g. 30m, 1h30m, 90s, inf)\n",
        "  -s, --system-only      Keep system awake while allowing display to sleep\n",
        "      --display          Keep both display and system awake (default)\n",
        "  -n, --no-tray          Run headless without a system tray icon\n",
        "      --notify           Show desktop notifications on start and stop\n",
        "      --json             Output status as JSON (for Waybar/Polybar/scripts)\n",
        "  -h, --help             Print this help message\n",
        "  -V, --version          Print version\n"
    )
}

pub fn needs_console(action: &Action) -> bool {
    match action {
        Action::RunDaemon(opts) => !opts.tray,
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_durations() {
        assert_eq!(parse_duration("45s").unwrap(), Duration::from_secs(45));
        assert_eq!(parse_duration("30m").unwrap(), Duration::from_secs(1800));
        assert_eq!(parse_duration("2h").unwrap(), Duration::from_secs(7200));
        assert_eq!(parse_duration("1h30m").unwrap(), Duration::from_secs(5400));
        assert_eq!(parse_duration("1h2m3s").unwrap(), Duration::from_secs(3723));
        assert_eq!(parse_duration("20").unwrap(), Duration::from_secs(1200));
        assert_eq!(parse_duration_opt("inf").unwrap(), None);
        assert!(parse_duration("0m").is_err());
        assert!(parse_duration("10x").is_err());
        assert!(parse_duration("1h30").is_err());
    }

    #[test]
    fn parses_cli_actions() {
        assert_eq!(
            parse_args(Vec::<String>::new()).unwrap(),
            Action::RunDaemon(DaemonOptions::default())
        );
        assert_eq!(
            parse_args(["--status", "--json"]).unwrap(),
            Action::Status { json: true }
        );
        assert_eq!(parse_args(["--stop"]).unwrap(), Action::Stop);
        assert_eq!(parse_args(["toggle"]).unwrap(), Action::Toggle);
        assert_eq!(parse_args(["display-off"]).unwrap(), Action::DisplayOff);
        assert_eq!(parse_args(["sleep"]).unwrap(), Action::Sleep);
        assert_eq!(
            parse_args(["-s", "--for=1h30m", "--no-tray"]).unwrap(),
            Action::RunDaemon(DaemonOptions {
                tray: false,
                mode: InhibitMode::SystemOnly,
                duration: Some(Duration::from_secs(5400)),
                notify: false,
            })
        );
        assert_eq!(
            parse_args(["-s", "--", "cargo", "build", "--release"]).unwrap(),
            Action::RunCommand {
                mode: InhibitMode::SystemOnly,
                program: "cargo".into(),
                args: vec!["build".into(), "--release".into()],
            }
        );
    }
}
