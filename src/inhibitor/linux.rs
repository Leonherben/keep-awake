use crate::i18n;
use crate::inhibitor::SleepInhibitor;
use crate::state::InhibitMode;
use std::collections::HashMap;
use std::os::fd::OwnedFd;
use std::process::{Command, Stdio};
use zbus::blocking::Connection;
use zbus::zvariant::{OwnedObjectPath, Value};

pub struct LinuxInhibitor {
    session_conn: Option<Connection>,
    system_conn: Option<Connection>,
    session_cookie: Option<u32>,
    screensaver_cookie: Option<u32>,
    portal_handle: Option<OwnedObjectPath>,
    systemd_fd: Option<OwnedFd>,
    active_mode: Option<InhibitMode>,
    x11_fallback_ok: Option<bool>,
}

impl LinuxInhibitor {
    pub fn new() -> Self {
        Self {
            session_conn: Connection::session().ok(),
            system_conn: Connection::system().ok(),
            session_cookie: None,
            screensaver_cookie: None,
            portal_handle: None,
            systemd_fd: None,
            active_mode: None,
            x11_fallback_ok: None,
        }
    }

    fn inhibit(&mut self, mode: InhibitMode) {
        let display_and_system = mode == InhibitMode::DisplayAndSystem;
        let session_flags: u32 = if display_and_system { 12 } else { 4 }; // 4 = suspend, 8 = idle

        if let Some(ref conn) = self.session_conn {
            // 1. GNOME / Cinnamon / MATE SessionManager
            if self.session_cookie.is_none()
                && let Ok(reply) = conn.call_method(
                    Some("org.gnome.SessionManager"),
                    "/org/gnome/SessionManager",
                    Some("org.gnome.SessionManager"),
                    "Inhibit",
                    &("keep-awake", 0u32, "Keep-Awake active", session_flags),
                )
            {
                self.session_cookie = reply.body().deserialize().ok();
            }

            // 2. Freedesktop ScreenSaver (display mode only)
            if display_and_system
                && self.screensaver_cookie.is_none()
                && let Ok(reply) = conn.call_method(
                    Some("org.freedesktop.ScreenSaver"),
                    "/org/freedesktop/ScreenSaver",
                    Some("org.freedesktop.ScreenSaver"),
                    "Inhibit",
                    &("keep-awake", "Keep-Awake active"),
                )
            {
                self.screensaver_cookie = reply.body().deserialize().ok();
            }

            // 3. XDG Desktop Portal (Wayland / KDE / wlroots / sandboxed desktops)
            if self.portal_handle.is_none() {
                let mut opts: HashMap<&str, Value<'_>> = HashMap::new();
                opts.insert("reason", Value::from("Keep-Awake active"));
                if let Ok(reply) = conn.call_method(
                    Some("org.freedesktop.portal.Desktop"),
                    "/org/freedesktop/portal/desktop",
                    Some("org.freedesktop.portal.Inhibit"),
                    "Inhibit",
                    &("", session_flags, opts),
                ) {
                    self.portal_handle = reply.body().deserialize().ok();
                }
            }
        }

        // 4. systemd-logind kernel/power inhibitor (blocks sleep & lid close via held FD)
        if let Some(ref conn) = self.system_conn
            && self.systemd_fd.is_none()
        {
            let what = if display_and_system {
                "sleep:idle:handle-lid-switch"
            } else {
                "sleep:handle-lid-switch"
            };
            if let Ok(reply) = conn.call_method(
                Some("org.freedesktop.login1"),
                "/org/freedesktop/login1",
                Some("org.freedesktop.login1.Manager"),
                "Inhibit",
                &(what, "KeepAwake", "Keep-Awake active", "block"),
            ) && let Ok(fd) = reply.body().deserialize::<zbus::zvariant::OwnedFd>()
            {
                self.systemd_fd = Some(fd.into());
            }
        }

        self.active_mode = Some(mode);
        self.tick_idle();
    }

    fn uninhibit(&mut self) {
        if let Some(ref conn) = self.session_conn {
            if let Some(cookie) = self.session_cookie.take() {
                let _ = conn.call_method(
                    Some("org.gnome.SessionManager"),
                    "/org/gnome/SessionManager",
                    Some("org.gnome.SessionManager"),
                    "Uninhibit",
                    &(cookie,),
                );
            }

            if let Some(cookie) = self.screensaver_cookie.take() {
                let _ = conn.call_method(
                    Some("org.freedesktop.ScreenSaver"),
                    "/org/freedesktop/ScreenSaver",
                    Some("org.freedesktop.ScreenSaver"),
                    "UnInhibit",
                    &(cookie,),
                );
            }

            if let Some(handle) = self.portal_handle.take() {
                let _ = conn.call_method(
                    Some("org.freedesktop.portal.Desktop"),
                    handle.as_ref(),
                    Some("org.freedesktop.portal.Request"),
                    "Close",
                    &(),
                );
            }
        }

        self.systemd_fd = None;
        self.active_mode = None;
    }

    fn has_desktop_display_lock(&self) -> bool {
        self.session_cookie.is_some()
            || self.screensaver_cookie.is_some()
            || self.portal_handle.is_some()
    }
}

impl SleepInhibitor for LinuxInhibitor {
    fn apply(&mut self, active: bool, mode: InhibitMode) {
        if !active {
            if self.active_mode.is_some() {
                self.uninhibit();
            }
            return;
        }
        if self.active_mode == Some(mode) {
            return;
        }
        if self.active_mode.is_some() {
            self.uninhibit();
        }
        self.inhibit(mode);
    }

    fn is_active(&self) -> bool {
        self.session_cookie.is_some()
            || self.screensaver_cookie.is_some()
            || self.portal_handle.is_some()
            || self.systemd_fd.is_some()
            || (self.active_mode.is_some() && self.x11_fallback_ok == Some(true))
    }

    fn backend_summary(&self) -> String {
        let mut parts = Vec::with_capacity(4);
        if self.session_cookie.is_some() {
            parts.push("session");
        }
        if self.screensaver_cookie.is_some() {
            parts.push("screensaver");
        }
        if self.portal_handle.is_some() {
            parts.push("portal");
        }
        if self.systemd_fd.is_some() {
            parts.push("logind");
        }
        if parts.is_empty() && self.x11_fallback_ok == Some(true) {
            parts.push("xset");
        }
        parts.join("+")
    }

    /// Only invokes `xset s reset` on pure X11 sessions where no D-Bus display inhibitor succeeded.
    fn tick_idle(&mut self) {
        if self.active_mode != Some(InhibitMode::DisplayAndSystem) {
            return;
        }
        if self.has_desktop_display_lock() {
            return;
        }

        let is_pure_x11 =
            std::env::var_os("DISPLAY").is_some() && std::env::var_os("WAYLAND_DISPLAY").is_none();
        if !is_pure_x11 {
            return;
        }
        if self.x11_fallback_ok == Some(false) {
            return;
        }

        let ok = Command::new("xset")
            .args(["s", "reset"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        self.x11_fallback_ok = Some(ok);
    }

    /// Sends a native desktop notification directly over our existing D-Bus session connection.
    fn notify(&self, summary: &str, body: &str) {
        let Some(ref conn) = self.session_conn else {
            return;
        };
        let actions: Vec<&str> = Vec::new();
        let hints: HashMap<&str, Value<'_>> = HashMap::new();
        let _ = conn.call_method(
            Some("org.freedesktop.Notifications"),
            "/org/freedesktop/Notifications",
            Some("org.freedesktop.Notifications"),
            "Notify",
            &(
                i18n::tr().app_name,
                0u32,
                "display-brightness-symbolic",
                summary,
                body,
                actions,
                hints,
                4000i32,
            ),
        );
    }
}

impl Drop for LinuxInhibitor {
    fn drop(&mut self) {
        self.uninhibit();
    }
}
