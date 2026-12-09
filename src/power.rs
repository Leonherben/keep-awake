//! Cross-platform native power actions: turn display off & put computer to sleep.

use std::thread;
use std::time::Duration;

/// Turns off the monitor(s) after a short delay on a background thread so mouse/key release
/// events do not immediately wake the display back up.
pub fn turn_display_off_async(delay: Duration) {
    let _ = thread::Builder::new()
        .name("display-off".into())
        .spawn(move || {
            if !delay.is_zero() {
                thread::sleep(delay);
            }
            turn_display_off_now();
        });
}

/// Puts the computer to sleep after a short delay on a background thread so released
/// inhibit locks have finished propagating to the OS power manager.
pub fn sleep_computer_async(delay: Duration) {
    let _ = thread::Builder::new()
        .name("system-sleep".into())
        .spawn(move || {
            if !delay.is_zero() {
                thread::sleep(delay);
            }
            if let Err(err) = sleep_computer_now() {
                eprintln!("warning: sleep failed: {err}");
            }
        });
}

pub fn turn_display_off_now() {
    #[cfg(target_os = "linux")]
    linux::turn_display_off();

    #[cfg(target_os = "windows")]
    windows::turn_display_off();

    #[cfg(target_os = "macos")]
    macos::turn_display_off();
}

pub fn sleep_computer_now() -> Result<(), String> {
    #[cfg(target_os = "linux")]
    return linux::sleep_computer();

    #[cfg(target_os = "windows")]
    return windows::sleep_computer();

    #[cfg(target_os = "macos")]
    return macos::sleep_computer();
}

#[cfg(target_os = "linux")]
mod linux {
    use std::process::{Command, Stdio};
    use zbus::blocking::Connection;

    pub fn turn_display_off() {
        let is_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();

        if !is_wayland && std::env::var_os("DISPLAY").is_some() {
            let ok = Command::new("xset")
                .args(["dpms", "force", "off"])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if ok {
                return;
            }
        }

        // Wayland compositor fallbacks (KDE Plasma, wlroots/Sway/Hyprland)
        for (prog, args) in [
            ("kscreen-doctor", &["--dpms", "off"][..]),
            ("wlopm", &["--off", "*"][..]),
        ] {
            let ok = Command::new(prog)
                .args(args)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if ok {
                return;
            }
        }

        // GNOME / Freedesktop fallback: activate screensaver blanking via D-Bus
        if let Ok(conn) = Connection::session() {
            let _ = conn.call_method(
                Some("org.freedesktop.ScreenSaver"),
                "/org/freedesktop/ScreenSaver",
                Some("org.freedesktop.ScreenSaver"),
                "SetActive",
                &(true,),
            );
        }
    }

    pub fn sleep_computer() -> Result<(), String> {
        if let Ok(conn) = Connection::system()
            && conn
                .call_method(
                    Some("org.freedesktop.login1"),
                    "/org/freedesktop/login1",
                    Some("org.freedesktop.login1.Manager"),
                    "Suspend",
                    &(true,),
                )
                .is_ok()
        {
            return Ok(());
        }

        Command::new("systemctl")
            .arg("suspend")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|e| e.to_string())
            .and_then(|s| {
                if s.success() {
                    Ok(())
                } else {
                    Err("systemctl suspend exited with non-zero status".into())
                }
            })
    }
}

#[cfg(target_os = "windows")]
mod windows {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        HWND_BROADCAST, PostMessageW, SC_MONITORPOWER, WM_SYSCOMMAND,
    };

    #[link(name = "powrprof")]
    unsafe extern "system" {
        fn SetSuspendState(
            b_hibernate: u8,
            b_force: u8,
            b_wakeup_events_disabled: u8,
        ) -> u8;
    }

    pub fn turn_display_off() {
        // lParam = 2 powers off the display; PostMessageW avoids blocking on hung windows.
        unsafe {
            PostMessageW(
                HWND_BROADCAST as HWND,
                WM_SYSCOMMAND,
                SC_MONITORPOWER as usize,
                2,
            );
        }
    }

    pub fn sleep_computer() -> Result<(), String> {
        let ok = unsafe { SetSuspendState(0, 0, 0) };
        if ok != 0 {
            Ok(())
        } else {
            Err("SetSuspendState returned 0".into())
        }
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use std::process::{Command, Stdio};

    pub fn turn_display_off() {
        let _ = Command::new("pmset")
            .arg("displaysleepnow")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }

    pub fn sleep_computer() -> Result<(), String> {
        Command::new("pmset")
            .arg("sleepnow")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|e| e.to_string())
            .and_then(|s| {
                if s.success() {
                    Ok(())
                } else {
                    Err("pmset sleepnow exited with non-zero status".into())
                }
            })
    }
}
