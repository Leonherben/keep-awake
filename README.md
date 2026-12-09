# Keep-Awake

<p align="center">
  <b>Ultra-compact, native cross-platform sleep & display inhibitor (Linux · Windows · macOS)</b>
</p>

<p align="center">
  <img src="https://img.shields.io/badge/Language-Rust-orange.svg" alt="Rust" />
  <img src="https://img.shields.io/badge/Platform-Linux%20%7C%20Windows%20%7C%20macOS-blue.svg" alt="Platform" />
  <img src="https://img.shields.io/badge/License-MIT-green.svg" alt="MIT License" />
</p>

---

## Features

* **Ultra-Compact & Zero Heavy Runtimes**: No Electron, no Python, no `tokio`, no `clap`, and zero external asset files. Icons are generated procedurally in ~1 KB of code.
* **Native OS Sleep Locks with Guaranteed RAII Cleanup**:
  * **Linux**: 4-layer D-Bus locking (`org.gnome.SessionManager`, `org.freedesktop.ScreenSaver`, `org.freedesktop.portal.Inhibit`, `org.freedesktop.login1`) with automatic pure-X11 fallback.
  * **Windows**: Thread-pinned Win32 `SetThreadExecutionState` (with `ES_AWAYMODE_REQUIRED`) and a clean zero-console GUI subsystem.
  * **macOS**: Native `IOKit` power assertions (`IOPMAssertionCreateWithName`) with an `AppKit` menu bar item.
* **Polished Dual-State System Tray**:
  * Distinct **Active** (sun) and **Paused** (moon) icons.
  * Left-click to pause or resume instantly without quitting.
  * Built-in duration presets (*Indefinite*, *30m*, *1h*, *2h*, *4h*, *Custom...*) and *Keep Display On* toggle.
  * One-click **Turn Display Off** and **Sleep Computer** actions right from the tray menu or CLI.
  * Native notifications (D-Bus on Linux, Win32 tray notifications on Windows) — zero shell-outs to `powershell` or `notify-send`.
* **Rich CLI & Local IPC**:
  * Query status in plain text or JSON (`keep-awake status --json`) for Waybar, Polybar, and scripts.
  * Control a running daemon (`toggle`, `pause`, `resume`, `set --for 1h`, `stop`) over a local Unix socket or Windows Named Pipe.
  * Wrap any command (`keep-awake -- cargo build --release`) to stay awake only while it runs.
  * Auto-detects English or Chinese UI from system locale (override with `KEEP_AWAKE_LANG=en` or `zh`).

---

## Usage

```bash
# Start with system tray icon (default: Display + System awake, indefinite)
keep-awake

# Stay awake for 1 hour 30 minutes, then auto-pause
keep-awake --for 1h30m

# Keep system awake while allowing the display to turn off
keep-awake --system-only

# Run headless without a tray icon
keep-awake --no-tray

# Control a running daemon
keep-awake status
keep-awake status --json
keep-awake toggle
keep-awake pause
keep-awake resume
keep-awake set --for 30m
keep-awake display-off
keep-awake sleep
keep-awake stop

# Stay awake only while a command runs (like caffeinate on every OS)
keep-awake -- cargo build --release
```

---

## Build from Source

Requires Rust 1.88+ (`edition = "2024"`):

```bash
git clone https://github.com/LeonHerben/keep-awake.git
cd keep-awake
cargo build --release
```

Install locally on Linux/macOS:

```bash
cp target/release/keep-awake ~/.local/bin/
```

On Windows, double-click `keep-awake.exe` to launch silently in the system tray (no console window), or run CLI commands (`keep-awake status`, `keep-awake stop`) directly from PowerShell or CMD.

---

## License

[MIT License](LICENSE)
