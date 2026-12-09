use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    En,
    Zh,
}

static DETECTED_LANG: OnceLock<Lang> = OnceLock::new();

pub fn lang() -> Lang {
    *DETECTED_LANG.get_or_init(detect_lang)
}

fn detect_lang() -> Lang {
    if let Ok(val) = std::env::var("KEEP_AWAKE_LANG") {
        let lower = val.to_ascii_lowercase();
        if lower.starts_with("zh") {
            return Lang::Zh;
        }
        if lower.starts_with("en") {
            return Lang::En;
        }
    }

    #[cfg(unix)]
    {
        for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
            if let Ok(val) = std::env::var(key)
                && !val.is_empty()
            {
                return if val.to_ascii_lowercase().starts_with("zh") {
                    Lang::Zh
                } else {
                    Lang::En
                };
            }
        }
    }

    #[cfg(windows)]
    {
        // Primary language ID 0x04 == LANG_CHINESE
        let lang_id = unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() };
        if (lang_id & 0x03FF) == 0x04 {
            return Lang::Zh;
        }
    }

    Lang::En
}

pub struct Strings {
    pub app_name: &'static str,
    pub active: &'static str,
    pub paused: &'static str,
    pub mode_display: &'static str,
    pub mode_system: &'static str,
    pub indefinite: &'static str,
    pub left_suffix: &'static str,
    pub menu_pause: &'static str,
    pub menu_resume: &'static str,
    pub menu_duration: &'static str,
    pub menu_keep_display: &'static str,
    pub menu_display_off: &'static str,
    pub menu_sleep: &'static str,
    pub menu_quit: &'static str,
    pub preset_30m: &'static str,
    pub preset_1h: &'static str,
    pub preset_2h: &'static str,
    pub preset_4h: &'static str,
    pub menu_custom: &'static str,
    pub dialog_title: &'static str,
    pub dialog_prompt: &'static str,
    pub dialog_invalid: &'static str,
    #[cfg(not(target_os = "linux"))]
    pub dialog_ok: &'static str,
    #[cfg(not(target_os = "linux"))]
    pub dialog_cancel: &'static str,
    pub already_running: &'static str,
    pub not_running: &'static str,
    pub stopped_ok: &'static str,
    pub notif_started_title: &'static str,
    pub notif_started_body: &'static str,
    pub notif_stopped_title: &'static str,
    pub notif_stopped_body: &'static str,
    pub notif_expired_title: &'static str,
    pub notif_expired_body: &'static str,
}

const EN: Strings = Strings {
    app_name: "Keep-Awake",
    active: "Active",
    paused: "Paused",
    mode_display: "Display + System",
    mode_system: "System Only",
    indefinite: "Indefinite",
    left_suffix: "left",
    menu_pause: "Pause Keep-Awake",
    menu_resume: "Resume Keep-Awake",
    menu_duration: "Duration",
    menu_keep_display: "Keep Display On",
    menu_display_off: "Turn Display Off",
    menu_sleep: "Sleep Computer",
    menu_quit: "Quit",
    preset_30m: "30 minutes",
    preset_1h: "1 hour",
    preset_2h: "2 hours",
    preset_4h: "4 hours",
    menu_custom: "Custom...",
    dialog_title: "Custom Duration",
    dialog_prompt: "Enter duration (e.g. 45, 30m, 1h30m, 90s, inf):",
    dialog_invalid: "Invalid duration. Examples: 45 (min), 30m, 1h30m, 90s, inf.",
    #[cfg(not(target_os = "linux"))]
    dialog_ok: "OK",
    #[cfg(not(target_os = "linux"))]
    dialog_cancel: "Cancel",
    already_running: "keep-awake is already running (use `keep-awake status` or `keep-awake stop`).",
    not_running: "keep-awake is not running.",
    stopped_ok: "keep-awake stopped cleanly; normal sleep settings restored.",
    notif_started_title: "Keep-Awake Active",
    notif_started_body: "System sleep is prevented until paused or exited.",
    notif_stopped_title: "Keep-Awake Stopped",
    notif_stopped_body: "Normal display and sleep settings have been restored.",
    notif_expired_title: "Keep-Awake Timer Finished",
    notif_expired_body: "Paused automatically; normal sleep settings are active again.",
};

const ZH: Strings = Strings {
    app_name: "保持常亮助手",
    active: "常亮中",
    paused: "已暂停",
    mode_display: "屏幕 + 系统",
    mode_system: "仅系统防休眠",
    indefinite: "无限期",
    left_suffix: "剩余",
    menu_pause: "暂停常亮",
    menu_resume: "恢复常亮",
    menu_duration: "定时设置",
    menu_keep_display: "保持屏幕常亮",
    menu_display_off: "立即熄屏",
    menu_sleep: "立即休眠",
    menu_quit: "恢复原样并退出",
    preset_30m: "30 分钟",
    preset_1h: "1 小时",
    preset_2h: "2 小时",
    preset_4h: "4 小时",
    menu_custom: "自定义...",
    dialog_title: "自定义常亮时长",
    dialog_prompt: "请输入常亮时长（例如 45、30m、1h30m、90s、inf）：",
    dialog_invalid: "格式无效。示例：45（分钟）、30m、1h30m、90s、inf。",
    #[cfg(not(target_os = "linux"))]
    dialog_ok: "确定",
    #[cfg(not(target_os = "linux"))]
    dialog_cancel: "取消",
    already_running: "常亮助手已在运行中（可执行 `keep-awake status` 或 `keep-awake stop`）。",
    not_running: "keep-awake 当前未运行。",
    stopped_ok: "常亮助手已安全退出，系统默认休眠设置已恢复。",
    notif_started_title: "保持常亮已激活",
    notif_started_body: "已阻止系统休眠，暂停或退出后立即恢复原样。",
    notif_stopped_title: "已恢复默认设置",
    notif_stopped_body: "常亮模式已结束，屏幕熄屏与休眠保护已生效。",
    notif_expired_title: "常亮定时已结束",
    notif_expired_body: "已自动暂停，系统默认熄屏与休眠设置已恢复。",
};

pub fn tr() -> &'static Strings {
    match lang() {
        Lang::En => &EN,
        Lang::Zh => &ZH,
    }
}
