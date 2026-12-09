//! Native macOS menu bar tray built directly on AppKit & Objective-C runtime FFI
//! (zero external crates; ARM64 & x86_64 ABI safe via typed `objc_msgSend` casts).

use crate::dialog;
use crate::i18n;
use crate::icon::{ICON_SIZE, render_rgba};
use crate::state::{DurationPreset, InhibitMode, TrayView};
use crate::tray::TrayCommand;
use std::ffi::{CString, c_char, c_void};
use std::sync::mpsc::Sender;
use std::sync::{Mutex, OnceLock};

type Id = *mut c_void;
type Sel = *const c_void;
type Class = *const c_void;
type Bool = i8;

#[repr(C)]
#[derive(Clone, Copy)]
struct NSSize {
    width: f64,
    height: f64,
}

#[link(name = "objc")]
unsafe extern "C" {
    fn objc_getClass(name: *const c_char) -> Class;
    fn objc_allocateClassPair(superclass: Class, name: *const c_char, extra_bytes: usize) -> Class;
    fn objc_registerClassPair(cls: Class);
    fn class_addMethod(cls: Class, name: Sel, imp: *const c_void, types: *const c_char) -> Bool;
    fn sel_registerName(name: *const c_char) -> Sel;
    fn objc_msgSend();
}

#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {}

#[link(name = "Foundation", kind = "framework")]
unsafe extern "C" {}

static TRAY_TX: OnceLock<Mutex<Sender<TrayCommand>>> = OnceLock::new();
static TRAY_VIEW: OnceLock<Mutex<TrayView>> = OnceLock::new();
static UI_OBJECTS: OnceLock<Mutex<MacUiObjects>> = OnceLock::new();

struct MacUiObjects {
    app: usize,
    status_item: usize,
    status_menu_item: usize,
    toggle_menu_item: usize,
    display_menu_item: usize,
    duration_items: [usize; 5],
    custom_duration_item: usize,
    icon_active: usize,
    icon_paused: usize,
}

fn sel(name: &str) -> Sel {
    let c = CString::new(name).unwrap();
    unsafe { sel_registerName(c.as_ptr()) }
}

fn cls(name: &str) -> Class {
    let c = CString::new(name).unwrap();
    unsafe { objc_getClass(c.as_ptr()) }
}

unsafe fn msg_id(obj: Id, s: Sel) -> Id {
    let f: unsafe extern "C" fn(Id, Sel) -> Id = unsafe { std::mem::transmute(objc_msgSend as *const ()) };
    unsafe { f(obj, s) }
}

unsafe fn msg_void(obj: Id, s: Sel) {
    let f: unsafe extern "C" fn(Id, Sel) = unsafe { std::mem::transmute(objc_msgSend as *const ()) };
    unsafe { f(obj, s) }
}

unsafe fn msg_set_id(obj: Id, s: Sel, arg: Id) {
    let f: unsafe extern "C" fn(Id, Sel, Id) = unsafe { std::mem::transmute(objc_msgSend as *const ()) };
    unsafe { f(obj, s, arg) }
}

unsafe fn msg_set_isize(obj: Id, s: Sel, arg: isize) {
    let f: unsafe extern "C" fn(Id, Sel, isize) = unsafe { std::mem::transmute(objc_msgSend as *const ()) };
    unsafe { f(obj, s, arg) }
}

unsafe fn msg_set_bool(obj: Id, s: Sel, arg: Bool) {
    let f: unsafe extern "C" fn(Id, Sel, Bool) = unsafe { std::mem::transmute(objc_msgSend as *const ()) };
    unsafe { f(obj, s, arg) }
}

unsafe fn nsstring(text: &str) -> Id {
    let c = CString::new(text).unwrap_or_else(|_| CString::new("").unwrap());
    let f: unsafe extern "C" fn(Class, Sel, *const c_char) -> Id =
        unsafe { std::mem::transmute(objc_msgSend as *const ()) };
    unsafe { f(cls("NSString"), sel("stringWithUTF8String:"), c.as_ptr()) }
}

unsafe fn create_nsimage(active: bool) -> Id {
    let rgba = render_rgba(active);
    let size = ICON_SIZE as isize;
    let alloc: unsafe extern "C" fn(Class, Sel) -> Id =
        unsafe { std::mem::transmute(objc_msgSend as *const ()) };
    let rep_raw = unsafe { alloc(cls("NSBitmapImageRep"), sel("alloc")) };

    type InitRepFn = unsafe extern "C" fn(
        Id,
        Sel,
        *mut *mut u8,
        isize,
        isize,
        isize,
        isize,
        Bool,
        Bool,
        Id,
        isize,
        isize,
    ) -> Id;
    let init_rep: InitRepFn = unsafe { std::mem::transmute(objc_msgSend as *const ()) };
    let cs = unsafe { nsstring("NSDeviceRGBColorSpace") };
    let rep = unsafe {
        init_rep(
            rep_raw,
            sel("initWithBitmapDataPlanes:pixelsWide:pixelsHigh:bitsPerSample:samplesPerPixel:hasAlpha:isPlanar:colorSpaceName:bytesPerRow:bitsPerPixel:"),
            std::ptr::null_mut(),
            size,
            size,
            8,
            4,
            1,
            0,
            cs,
            size * 4,
            32,
        )
    };
    if rep.is_null() {
        return std::ptr::null_mut();
    }

    let get_data: unsafe extern "C" fn(Id, Sel) -> *mut u8 =
        unsafe { std::mem::transmute(objc_msgSend as *const ()) };
    let dst = unsafe { get_data(rep, sel("bitmapData")) };
    if !dst.is_null() {
        unsafe { std::ptr::copy_nonoverlapping(rgba.as_ptr(), dst, rgba.len()) };
    }

    let img_raw = unsafe { alloc(cls("NSImage"), sel("alloc")) };
    let init_size: unsafe extern "C" fn(Id, Sel, NSSize) -> Id =
        unsafe { std::mem::transmute(objc_msgSend as *const ()) };
    let img = unsafe {
        init_size(
            img_raw,
            sel("initWithSize:"),
            NSSize {
                width: 18.0,
                height: 18.0,
            },
        )
    };
    unsafe { msg_set_id(img, sel("addRepresentation:"), rep) };
    img
}

unsafe fn make_menu_item(title: &str, action: Option<Sel>, target: Id, tag: isize) -> Id {
    let alloc: unsafe extern "C" fn(Class, Sel) -> Id =
        unsafe { std::mem::transmute(objc_msgSend as *const ()) };
    let raw = unsafe { alloc(cls("NSMenuItem"), sel("alloc")) };
    let init: unsafe extern "C" fn(Id, Sel, Id, Sel, Id) -> Id =
        unsafe { std::mem::transmute(objc_msgSend as *const ()) };
    let item = unsafe {
        init(
            raw,
            sel("initWithTitle:action:keyEquivalent:"),
            nsstring(title),
            action.unwrap_or(std::ptr::null()),
            nsstring(""),
        )
    };
    if !target.is_null() {
        unsafe { msg_set_id(item, sel("setTarget:"), target) };
    }
    unsafe { msg_set_isize(item, sel("setTag:"), tag) };
    item
}

extern "C" fn on_toggle(_this: Id, _cmd: Sel, _sender: Id) {
    if let Some(lock) = TRAY_TX.get()
        && let Ok(tx) = lock.lock()
    {
        let _ = tx.send(TrayCommand::Toggle);
    }
}

extern "C" fn on_toggle_display(_this: Id, _cmd: Sel, _sender: Id) {
    let next = TRAY_VIEW
        .get()
        .and_then(|v| v.lock().ok())
        .map(|v| {
            if v.mode == InhibitMode::DisplayAndSystem {
                InhibitMode::SystemOnly
            } else {
                InhibitMode::DisplayAndSystem
            }
        })
        .unwrap_or(InhibitMode::DisplayAndSystem);
    if let Some(lock) = TRAY_TX.get()
        && let Ok(tx) = lock.lock()
    {
        let _ = tx.send(TrayCommand::SetMode(next));
    }
}

extern "C" fn on_select_duration(_this: Id, _cmd: Sel, sender: Id) {
    let get_tag: unsafe extern "C" fn(Id, Sel) -> isize =
        unsafe { std::mem::transmute(objc_msgSend as *const ()) };
    let tag = unsafe { get_tag(sender, sel("tag")) } as usize;
    let dur = DurationPreset::from_menu_index(tag).to_duration();
    if let Some(lock) = TRAY_TX.get()
        && let Ok(tx) = lock.lock()
    {
        let _ = tx.send(TrayCommand::SetDuration(dur));
    }
}

extern "C" fn on_custom_duration(_this: Id, _cmd: Sel, _sender: Id) {
    if let Some(dur) = dialog::prompt_custom_duration("45m")
        && let Some(lock) = TRAY_TX.get()
        && let Ok(tx) = lock.lock()
    {
        let _ = tx.send(TrayCommand::SetDuration(dur));
    }
}

extern "C" fn on_display_off(_this: Id, _cmd: Sel, _sender: Id) {
    if let Some(lock) = TRAY_TX.get()
        && let Ok(tx) = lock.lock()
    {
        let _ = tx.send(TrayCommand::DisplayOff);
    }
}

extern "C" fn on_sleep(_this: Id, _cmd: Sel, _sender: Id) {
    if let Some(lock) = TRAY_TX.get()
        && let Ok(tx) = lock.lock()
    {
        let _ = tx.send(TrayCommand::Sleep);
    }
}

extern "C" fn on_quit(_this: Id, _cmd: Sel, _sender: Id) {
    if let Some(lock) = TRAY_TX.get()
        && let Ok(tx) = lock.lock()
    {
        let _ = tx.send(TrayCommand::Quit);
    }
}

extern "C" fn on_refresh_main(_this: Id, _cmd: Sel, _sender: Id) {
    apply_view_on_main();
}

fn apply_view_on_main() {
    let Some(view) = TRAY_VIEW.get().and_then(|v| v.lock().ok()).map(|v| v.clone()) else {
        return;
    };
    let Some(ui) = UI_OBJECTS.get().and_then(|u| u.lock().ok()) else {
        return;
    };
    let s = i18n::tr();
    unsafe {
        let status_item = ui.status_item as Id;
        let button = msg_id(status_item, sel("button"));
        if !button.is_null() {
            let icon = if view.active {
                ui.icon_active as Id
            } else {
                ui.icon_paused as Id
            };
            if !icon.is_null() {
                msg_set_id(button, sel("setImage:"), icon);
            }
            msg_set_id(button, sel("setToolTip:"), nsstring(&view.tooltip));
        }

        msg_set_id(
            ui.status_menu_item as Id,
            sel("setTitle:"),
            nsstring(&view.status_line),
        );
        msg_set_id(
            ui.toggle_menu_item as Id,
            sel("setTitle:"),
            nsstring(if view.active {
                s.menu_pause
            } else {
                s.menu_resume
            }),
        );
        msg_set_isize(
            ui.display_menu_item as Id,
            sel("setState:"),
            if view.mode == InhibitMode::DisplayAndSystem {
                1
            } else {
                0
            },
        );
        let selected = view.preset.menu_index();
        for (idx, item_ptr) in ui.duration_items.iter().enumerate() {
            msg_set_isize(
                *item_ptr as Id,
                sel("setState:"),
                if selected == Some(idx) { 1 } else { 0 },
            );
        }
        msg_set_id(
            ui.custom_duration_item as Id,
            sel("setTitle:"),
            nsstring(&view.custom_label),
        );
        msg_set_isize(
            ui.custom_duration_item as Id,
            sel("setState:"),
            if view.preset == DurationPreset::Custom {
                1
            } else {
                0
            },
        );
    }
}

pub struct TrayHandle {
    delegate: usize,
}

impl TrayHandle {
    pub fn update(&self, view: TrayView) {
        if let Some(lock) = TRAY_VIEW.get()
            && let Ok(mut guard) = lock.lock()
        {
            *guard = view;
        }
        unsafe {
            let perform: unsafe extern "C" fn(Id, Sel, Sel, Id, Bool) =
                std::mem::transmute(objc_msgSend as *const ());
            perform(
                self.delegate as Id,
                sel("performSelectorOnMainThread:withObject:waitUntilDone:"),
                sel("refreshMenu:"),
                std::ptr::null_mut(),
                0,
            );
        }
    }

    pub fn notify(&self, _title: &str, _body: &str) {}

    pub fn terminate_app(&self) {
        if let Some(ui) = UI_OBJECTS.get().and_then(|u| u.lock().ok()) {
            unsafe {
                let perform: unsafe extern "C" fn(Id, Sel, Sel, Id, Bool) =
                    std::mem::transmute(objc_msgSend as *const ());
                perform(
                    ui.app as Id,
                    sel("performSelectorOnMainThread:withObject:waitUntilDone:"),
                    sel("terminate:"),
                    std::ptr::null_mut(),
                    0,
                );
            }
        }
    }
}

/// Initializes the macOS `NSStatusBar` menu bar item on the main thread, starts the
/// background controller via `spawn_controller`, and runs `[NSApp run]`.
pub fn run_with_tray<F>(initial: TrayView, tx: Sender<TrayCommand>, spawn_controller: F)
where
    F: FnOnce(TrayHandle),
{
    let _ = TRAY_TX.set(Mutex::new(tx));
    let _ = TRAY_VIEW.set(Mutex::new(initial.clone()));

    unsafe {
        let shared_app: unsafe extern "C" fn(Class, Sel) -> Id =
            std::mem::transmute(objc_msgSend as *const ());
        let app = shared_app(cls("NSApplication"), sel("sharedApplication"));
        // NSApplicationActivationPolicyAccessory (1) = menu bar only, no Dock icon
        msg_set_isize(app, sel("setActivationPolicy:"), 1);

        // Register custom Objective-C handler class
        let class_name = CString::new("KeepAwakeTrayTarget").unwrap();
        let target_cls = objc_allocateClassPair(cls("NSObject"), class_name.as_ptr(), 0);
        let sig = CString::new("v@:@").unwrap();
        class_addMethod(target_cls, sel("onToggle:"), on_toggle as *const c_void, sig.as_ptr());
        class_addMethod(
            target_cls,
            sel("onToggleDisplay:"),
            on_toggle_display as *const c_void,
            sig.as_ptr(),
        );
        class_addMethod(
            target_cls,
            sel("onSelectDuration:"),
            on_select_duration as *const c_void,
            sig.as_ptr(),
        );
        class_addMethod(
            target_cls,
            sel("onCustomDuration:"),
            on_custom_duration as *const c_void,
            sig.as_ptr(),
        );
        class_addMethod(
            target_cls,
            sel("onDisplayOff:"),
            on_display_off as *const c_void,
            sig.as_ptr(),
        );
        class_addMethod(
            target_cls,
            sel("onSleep:"),
            on_sleep as *const c_void,
            sig.as_ptr(),
        );
        class_addMethod(target_cls, sel("onQuit:"), on_quit as *const c_void, sig.as_ptr());
        class_addMethod(
            target_cls,
            sel("refreshMenu:"),
            on_refresh_main as *const c_void,
            sig.as_ptr(),
        );
        objc_registerClassPair(target_cls);

        let alloc: unsafe extern "C" fn(Class, Sel) -> Id =
            std::mem::transmute(objc_msgSend as *const ());
        let delegate = msg_id(alloc(target_cls, sel("alloc")), sel("init"));

        let status_bar = shared_app(cls("NSStatusBar"), sel("systemStatusBar"));
        let item_with_len: unsafe extern "C" fn(Id, Sel, f64) -> Id =
            std::mem::transmute(objc_msgSend as *const ());
        let status_item = item_with_len(status_bar, sel("statusItemWithLength:"), -1.0);

        let menu = msg_id(alloc(cls("NSMenu"), sel("alloc")), sel("init"));
        msg_set_bool(menu, sel("setAutoenablesItems:"), 0);

        let s = i18n::tr();
        let status_menu_item = make_menu_item(&initial.status_line, None, std::ptr::null_mut(), 0);
        msg_set_bool(status_menu_item, sel("setEnabled:"), 0);
        msg_set_id(menu, sel("addItem:"), status_menu_item);

        let sep1 = shared_app(cls("NSMenuItem"), sel("separatorItem"));
        msg_set_id(menu, sel("addItem:"), sep1);

        let toggle_menu_item =
            make_menu_item(s.menu_pause, Some(sel("onToggle:")), delegate, 0);
        msg_set_id(menu, sel("addItem:"), toggle_menu_item);

        let dur_parent = make_menu_item(s.menu_duration, None, std::ptr::null_mut(), 0);
        let dur_submenu = msg_id(alloc(cls("NSMenu"), sel("alloc")), sel("init"));
        let mut duration_items = [0usize; 5];
        for (idx, preset) in DurationPreset::MENU_OPTIONS.iter().enumerate() {
            let item = make_menu_item(
                preset.label(),
                Some(sel("onSelectDuration:")),
                delegate,
                idx as isize,
            );
            msg_set_id(dur_submenu, sel("addItem:"), item);
            duration_items[idx] = item as usize;
        }
        let dur_sep = shared_app(cls("NSMenuItem"), sel("separatorItem"));
        msg_set_id(dur_submenu, sel("addItem:"), dur_sep);
        let custom_duration_item = make_menu_item(
            &initial.custom_label,
            Some(sel("onCustomDuration:")),
            delegate,
            0,
        );
        msg_set_id(dur_submenu, sel("addItem:"), custom_duration_item);
        msg_set_id(dur_parent, sel("setSubmenu:"), dur_submenu);
        msg_set_id(menu, sel("addItem:"), dur_parent);

        let display_menu_item = make_menu_item(
            s.menu_keep_display,
            Some(sel("onToggleDisplay:")),
            delegate,
            0,
        );
        msg_set_id(menu, sel("addItem:"), display_menu_item);

        let sep2 = shared_app(cls("NSMenuItem"), sel("separatorItem"));
        msg_set_id(menu, sel("addItem:"), sep2);

        let display_off_item = make_menu_item(
            s.menu_display_off,
            Some(sel("onDisplayOff:")),
            delegate,
            0,
        );
        msg_set_id(menu, sel("addItem:"), display_off_item);

        let sleep_item = make_menu_item(s.menu_sleep, Some(sel("onSleep:")), delegate, 0);
        msg_set_id(menu, sel("addItem:"), sleep_item);

        let sep3 = shared_app(cls("NSMenuItem"), sel("separatorItem"));
        msg_set_id(menu, sel("addItem:"), sep3);

        let quit_item = make_menu_item(s.menu_quit, Some(sel("onQuit:")), delegate, 0);
        msg_set_id(menu, sel("addItem:"), quit_item);

        msg_set_id(status_item, sel("setMenu:"), menu);

        let icon_active = create_nsimage(true);
        let icon_paused = create_nsimage(false);

        let _ = UI_OBJECTS.set(Mutex::new(MacUiObjects {
            app: app as usize,
            status_item: status_item as usize,
            status_menu_item: status_menu_item as usize,
            toggle_menu_item: toggle_menu_item as usize,
            display_menu_item: display_menu_item as usize,
            duration_items,
            custom_duration_item: custom_duration_item as usize,
            icon_active: icon_active as usize,
            icon_paused: icon_paused as usize,
        }));

        apply_view_on_main();

        let handle = TrayHandle {
            delegate: delegate as usize,
        };
        spawn_controller(handle);

        msg_void(app, sel("run"));
    }
}
