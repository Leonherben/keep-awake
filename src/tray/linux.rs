use crate::dialog;
use crate::i18n;
use crate::icon::{ICON_SIZE, render_argb};
use crate::state::{DurationPreset, InhibitMode, TrayView};
use crate::tray::TrayCommand;
use ksni::blocking::TrayMethods;
use ksni::menu::{CheckmarkItem, MenuItem, RadioGroup, RadioItem, StandardItem, SubMenu};
use ksni::{Icon, ToolTip, Tray};
use std::sync::mpsc::Sender;

struct KeepAwakeTray {
    view: TrayView,
    tx: Sender<TrayCommand>,
    active_icon: Icon,
    paused_icon: Icon,
}

impl KeepAwakeTray {
    fn new(initial: TrayView, tx: Sender<TrayCommand>) -> Self {
        let active_icon = Icon {
            width: ICON_SIZE as i32,
            height: ICON_SIZE as i32,
            data: render_argb(true),
        };
        let paused_icon = Icon {
            width: ICON_SIZE as i32,
            height: ICON_SIZE as i32,
            data: render_argb(false),
        };
        Self {
            view: initial,
            tx,
            active_icon,
            paused_icon,
        }
    }
}

impl Tray for KeepAwakeTray {
    fn id(&self) -> String {
        "io.github.leonherben.keep-awake".into()
    }

    fn title(&self) -> String {
        i18n::tr().app_name.into()
    }

    fn icon_name(&self) -> String {
        String::new()
    }

    fn icon_pixmap(&self) -> Vec<Icon> {
        if self.view.active {
            vec![self.active_icon.clone()]
        } else {
            vec![self.paused_icon.clone()]
        }
    }

    fn tool_tip(&self) -> ToolTip {
        ToolTip {
            title: i18n::tr().app_name.into(),
            description: self.view.tooltip.clone(),
            ..Default::default()
        }
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        let _ = self.tx.send(TrayCommand::Toggle);
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let s = i18n::tr();
        let tx_toggle = self.tx.clone();
        let tx_dur = self.tx.clone();
        let tx_custom = self.tx.clone();
        let tx_mode = self.tx.clone();
        let tx_display_off = self.tx.clone();
        let tx_sleep = self.tx.clone();
        let tx_quit = self.tx.clone();

        let toggle_label = if self.view.active {
            s.menu_pause
        } else {
            s.menu_resume
        };

        let duration_options = DurationPreset::MENU_OPTIONS
            .iter()
            .map(|p| RadioItem {
                label: p.label().into(),
                ..Default::default()
            })
            .collect();

        vec![
            StandardItem {
                label: self.view.status_line.clone(),
                enabled: false,
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: toggle_label.into(),
                activate: Box::new(move |_| {
                    let _ = tx_toggle.send(TrayCommand::Toggle);
                }),
                ..Default::default()
            }
            .into(),
            SubMenu {
                label: s.menu_duration.into(),
                submenu: vec![
                    RadioGroup {
                        selected: self.view.preset.menu_index().unwrap_or(usize::MAX),
                        select: Box::new(move |_, idx| {
                            let dur = DurationPreset::from_menu_index(idx).to_duration();
                            let _ = tx_dur.send(TrayCommand::SetDuration(dur));
                        }),
                        options: duration_options,
                    }
                    .into(),
                    MenuItem::Separator,
                    CheckmarkItem {
                        label: self.view.custom_label.clone(),
                        checked: self.view.preset == DurationPreset::Custom,
                        activate: Box::new(move |_| {
                            let tx = tx_custom.clone();
                            let _ = std::thread::Builder::new()
                                .name("custom-duration-dialog".into())
                                .spawn(move || {
                                    if let Some(dur) = dialog::prompt_custom_duration("45m") {
                                        let _ = tx.send(TrayCommand::SetDuration(dur));
                                    }
                                });
                        }),
                        ..Default::default()
                    }
                    .into(),
                ],
                ..Default::default()
            }
            .into(),
            CheckmarkItem {
                label: s.menu_keep_display.into(),
                checked: self.view.mode == InhibitMode::DisplayAndSystem,
                activate: Box::new(move |this: &mut Self| {
                    let next = if this.view.mode == InhibitMode::DisplayAndSystem {
                        InhibitMode::SystemOnly
                    } else {
                        InhibitMode::DisplayAndSystem
                    };
                    let _ = tx_mode.send(TrayCommand::SetMode(next));
                }),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: s.menu_display_off.into(),
                icon_name: "preferences-desktop-display".into(),
                activate: Box::new(move |_| {
                    let _ = tx_display_off.send(TrayCommand::DisplayOff);
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: s.menu_sleep.into(),
                icon_name: "system-suspend".into(),
                activate: Box::new(move |_| {
                    let _ = tx_sleep.send(TrayCommand::Sleep);
                }),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: s.menu_quit.into(),
                icon_name: "application-exit".into(),
                activate: Box::new(move |_| {
                    let _ = tx_quit.send(TrayCommand::Quit);
                }),
                ..Default::default()
            }
            .into(),
        ]
    }
}

pub struct TrayHandle {
    inner: ksni::blocking::Handle<KeepAwakeTray>,
}

impl TrayHandle {
    pub fn update(&self, view: TrayView) {
        self.inner.update(|tray| {
            tray.view = view;
        });
    }

    pub fn notify(&self, _title: &str, _body: &str) {
        // Linux notifications are delivered natively via `LinuxInhibitor::notify` over D-Bus.
    }
}

impl Drop for TrayHandle {
    fn drop(&mut self) {
        self.inner.shutdown().wait();
    }
}

pub fn spawn_tray(initial: TrayView, tx: Sender<TrayCommand>) -> Result<TrayHandle, String> {
    let tray = KeepAwakeTray::new(initial, tx);
    let handle = tray.spawn().map_err(|e| e.to_string())?;
    Ok(TrayHandle { inner: handle })
}
