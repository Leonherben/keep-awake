use crate::dialog;
use crate::i18n;
use crate::icon::{ICON_SIZE, render_bgra};
use crate::state::{DurationPreset, InhibitMode, TrayView};
use crate::tray::TrayCommand;
use std::ffi::c_void;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS,
    DeleteObject,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
    DestroyIcon, DestroyMenu, DestroyWindow, DispatchMessageW, GWLP_USERDATA, GetCursorPos,
    GetMessageW, GetWindowLongPtrW, HICON, ICONINFO, MF_CHECKED, MF_DISABLED, MF_GRAYED, MF_POPUP,
    MF_SEPARATOR, MF_STRING, MF_UNCHECKED, MSG, PostMessageW, PostQuitMessage, RegisterClassW,
    RegisterWindowMessageW, SetForegroundWindow, SetWindowLongPtrW, TPM_BOTTOMALIGN, TPM_LEFTALIGN,
    TPM_RIGHTBUTTON, TrackPopupMenu, TranslateMessage, WM_APP, WM_CLOSE, WM_COMMAND,
    WM_CONTEXTMENU, WM_DESTROY, WM_LBUTTONUP, WM_RBUTTONUP, WNDCLASSW, WS_OVERLAPPED,
};

const WM_TRAY_CALLBACK: u32 = WM_APP + 1;
const WM_TRAY_UPDATE: u32 = WM_APP + 2;
const WM_TRAY_NOTIFY: u32 = WM_APP + 3;

const ID_TOGGLE: usize = 1001;
const ID_KEEP_DISPLAY: usize = 1002;
const ID_QUIT: usize = 1003;
const ID_DISPLAY_OFF: usize = 1004;
const ID_SLEEP: usize = 1005;
const ID_DURATION_CUSTOM: usize = 1099;
const ID_DURATION_BASE: usize = 1100;

struct SharedState {
    view: TrayView,
    pending_notif: Option<(String, String)>,
}

struct WindowState {
    shared: Arc<Mutex<SharedState>>,
    tx: Sender<TrayCommand>,
    icon_active: HICON,
    icon_paused: HICON,
    taskbar_created_msg: u32,
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn write_wide_fixed<const N: usize>(dst: &mut [u16; N], src: &str) {
    dst.fill(0);
    for (slot, ch) in dst.iter_mut().take(N - 1).zip(src.encode_utf16()) {
        *slot = ch;
    }
}

fn create_hicon_from_bgra(bgra: &[u8]) -> HICON {
    unsafe {
        let mut bmi: BITMAPINFO = std::mem::zeroed();
        bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = ICON_SIZE as i32;
        // Negative height creates a top-down DIB matching row order
        bmi.bmiHeader.biHeight = -(ICON_SIZE as i32);
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB;

        let mut bits: *mut c_void = std::ptr::null_mut();
        let hbm_color = CreateDIBSection(
            std::ptr::null_mut(),
            &bmi,
            DIB_RGB_COLORS,
            &mut bits,
            std::ptr::null_mut(),
            0,
        );
        if hbm_color.is_null() || bits.is_null() {
            return std::ptr::null_mut();
        }
        std::ptr::copy_nonoverlapping(bgra.as_ptr(), bits as *mut u8, bgra.len());

        let hbm_mask = CreateBitmap(ICON_SIZE as i32, ICON_SIZE as i32, 1, 1, std::ptr::null());
        let icon_info = ICONINFO {
            fIcon: 1,
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: hbm_mask,
            hbmColor: hbm_color,
        };
        let hicon = CreateIconIndirect(&icon_info);
        DeleteObject(hbm_color);
        if !hbm_mask.is_null() {
            DeleteObject(hbm_mask);
        }
        hicon
    }
}

unsafe fn add_or_modify_tray(hwnd: HWND, st: &WindowState, cmd: u32) {
    let view = st.shared.lock().unwrap().view.clone();
    let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = 1;
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    nid.uCallbackMessage = WM_TRAY_CALLBACK;
    nid.hIcon = if view.active {
        st.icon_active
    } else {
        st.icon_paused
    };
    write_wide_fixed(&mut nid.szTip, &view.tooltip);
    unsafe {
        Shell_NotifyIconW(cmd, &nid);
    }
}

unsafe fn show_balloon(hwnd: HWND, title: &str, body: &str) {
    let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = 1;
    nid.uFlags = NIF_INFO;
    nid.dwInfoFlags = NIIF_INFO;
    write_wide_fixed(&mut nid.szInfoTitle, title);
    write_wide_fixed(&mut nid.szInfo, body);
    unsafe {
        Shell_NotifyIconW(NIM_MODIFY, &nid);
    }
}

unsafe fn show_context_menu(hwnd: HWND, st: &WindowState) {
    let view = st.shared.lock().unwrap().view.clone();
    let s = i18n::tr();

    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }

        let status_w = to_wide(&view.status_line);
        AppendMenuW(menu, MF_STRING | MF_DISABLED | MF_GRAYED, 0, status_w.as_ptr());
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());

        let toggle_w = to_wide(if view.active {
            s.menu_pause
        } else {
            s.menu_resume
        });
        AppendMenuW(menu, MF_STRING, ID_TOGGLE, toggle_w.as_ptr());

        // Duration submenu
        let dur_menu = CreatePopupMenu();
        if !dur_menu.is_null() {
            let selected_idx = view.preset.menu_index();
            for (idx, preset) in DurationPreset::MENU_OPTIONS.iter().enumerate() {
                let label_w = to_wide(preset.label());
                let flag = if selected_idx == Some(idx) {
                    MF_STRING | MF_CHECKED
                } else {
                    MF_STRING | MF_UNCHECKED
                };
                AppendMenuW(dur_menu, flag, ID_DURATION_BASE + idx, label_w.as_ptr());
            }
            AppendMenuW(dur_menu, MF_SEPARATOR, 0, std::ptr::null());
            let custom_w = to_wide(&view.custom_label);
            let custom_flag = if view.preset == DurationPreset::Custom {
                MF_STRING | MF_CHECKED
            } else {
                MF_STRING | MF_UNCHECKED
            };
            AppendMenuW(dur_menu, custom_flag, ID_DURATION_CUSTOM, custom_w.as_ptr());
            let dur_title_w = to_wide(s.menu_duration);
            AppendMenuW(menu, MF_POPUP, dur_menu as usize, dur_title_w.as_ptr());
        }

        let display_w = to_wide(s.menu_keep_display);
        let display_flag = if view.mode == InhibitMode::DisplayAndSystem {
            MF_STRING | MF_CHECKED
        } else {
            MF_STRING | MF_UNCHECKED
        };
        AppendMenuW(menu, display_flag, ID_KEEP_DISPLAY, display_w.as_ptr());

        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        let display_off_w = to_wide(s.menu_display_off);
        AppendMenuW(menu, MF_STRING, ID_DISPLAY_OFF, display_off_w.as_ptr());
        let sleep_w = to_wide(s.menu_sleep);
        AppendMenuW(menu, MF_STRING, ID_SLEEP, sleep_w.as_ptr());

        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        let quit_w = to_wide(s.menu_quit);
        AppendMenuW(menu, MF_STRING, ID_QUIT, quit_w.as_ptr());

        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        SetForegroundWindow(hwnd);
        TrackPopupMenu(
            menu,
            TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON,
            pt.x,
            pt.y,
            0,
            hwnd,
            std::ptr::null(),
        );
        DestroyMenu(menu);
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut WindowState;
    if !ptr.is_null() {
        let st = unsafe { &*ptr };

        if msg == st.taskbar_created_msg && st.taskbar_created_msg != 0 {
            unsafe { add_or_modify_tray(hwnd, st, NIM_ADD) };
            return 0;
        }

        match msg {
            WM_TRAY_CALLBACK => {
                let event = (lparam & 0xFFFF) as u32;
                if event == WM_LBUTTONUP {
                    let _ = st.tx.send(TrayCommand::Toggle);
                } else if event == WM_RBUTTONUP || event == WM_CONTEXTMENU {
                    unsafe { show_context_menu(hwnd, st) };
                }
                return 0;
            }
            WM_TRAY_UPDATE => {
                unsafe { add_or_modify_tray(hwnd, st, NIM_MODIFY) };
                return 0;
            }
            WM_TRAY_NOTIFY => {
                let notif = st.shared.lock().unwrap().pending_notif.take();
                if let Some((title, body)) = notif {
                    unsafe { show_balloon(hwnd, &title, &body) };
                }
                return 0;
            }
            WM_COMMAND => {
                let id = wparam & 0xFFFF;
                if id == ID_TOGGLE {
                    let _ = st.tx.send(TrayCommand::Toggle);
                } else if id == ID_KEEP_DISPLAY {
                    let current = st.shared.lock().unwrap().view.mode;
                    let next = if current == InhibitMode::DisplayAndSystem {
                        InhibitMode::SystemOnly
                    } else {
                        InhibitMode::DisplayAndSystem
                    };
                    let _ = st.tx.send(TrayCommand::SetMode(next));
                } else if id == ID_DISPLAY_OFF {
                    let _ = st.tx.send(TrayCommand::DisplayOff);
                } else if id == ID_SLEEP {
                    let _ = st.tx.send(TrayCommand::Sleep);
                } else if id == ID_QUIT {
                    let _ = st.tx.send(TrayCommand::Quit);
                } else if id == ID_DURATION_CUSTOM {
                    let tx = st.tx.clone();
                    let _ = thread::Builder::new()
                        .name("custom-duration-dialog".into())
                        .spawn(move || {
                            if let Some(dur) = dialog::prompt_custom_duration("45m") {
                                let _ = tx.send(TrayCommand::SetDuration(dur));
                            }
                        });
                } else if (ID_DURATION_BASE..ID_DURATION_BASE + DurationPreset::MENU_OPTIONS.len())
                    .contains(&id)
                {
                    let idx = id - ID_DURATION_BASE;
                    let dur = DurationPreset::from_menu_index(idx).to_duration();
                    let _ = st.tx.send(TrayCommand::SetDuration(dur));
                }
                return 0;
            }
            WM_CLOSE => {
                unsafe { DestroyWindow(hwnd) };
                return 0;
            }
            WM_DESTROY => {
                let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
                nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
                nid.hWnd = hwnd;
                nid.uID = 1;
                unsafe {
                    Shell_NotifyIconW(NIM_DELETE, &nid);
                    PostQuitMessage(0);
                }
                return 0;
            }
            _ => {}
        }
    }

    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

pub struct TrayHandle {
    hwnd_raw: usize,
    shared: Arc<Mutex<SharedState>>,
    thread: Option<JoinHandle<()>>,
}

impl TrayHandle {
    pub fn update(&self, view: TrayView) {
        if let Ok(mut guard) = self.shared.lock() {
            guard.view = view;
        }
        unsafe {
            PostMessageW(self.hwnd_raw as HWND, WM_TRAY_UPDATE, 0, 0);
        }
    }

    pub fn notify(&self, title: &str, body: &str) {
        if let Ok(mut guard) = self.shared.lock() {
            guard.pending_notif = Some((title.to_string(), body.to_string()));
        }
        unsafe {
            PostMessageW(self.hwnd_raw as HWND, WM_TRAY_NOTIFY, 0, 0);
        }
    }
}

impl Drop for TrayHandle {
    fn drop(&mut self) {
        unsafe {
            PostMessageW(self.hwnd_raw as HWND, WM_CLOSE, 0, 0);
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

pub fn spawn_tray(initial: TrayView, tx: Sender<TrayCommand>) -> Result<TrayHandle, String> {
    let shared = Arc::new(Mutex::new(SharedState {
        view: initial,
        pending_notif: None,
    }));
    let shared_thread = Arc::clone(&shared);
    let (ready_tx, ready_rx) = mpsc::channel::<Result<usize, String>>();

    let thread = thread::Builder::new()
        .name("win32-tray".into())
        .spawn(move || unsafe {
            let hinstance = GetModuleHandleW(std::ptr::null());
            let class_name = to_wide("KeepAwakeTrayWindowClass");
            let wc = WNDCLASSW {
                style: 0,
                lpfnWndProc: Some(wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinstance,
                hIcon: std::ptr::null_mut(),
                hCursor: std::ptr::null_mut(),
                hbrBackground: std::ptr::null_mut(),
                lpszMenuName: std::ptr::null(),
                lpszClassName: class_name.as_ptr(),
            };
            RegisterClassW(&wc);

            let hwnd = CreateWindowExW(
                0,
                class_name.as_ptr(),
                class_name.as_ptr(),
                WS_OVERLAPPED,
                0,
                0,
                0,
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                hinstance,
                std::ptr::null(),
            );
            if hwnd.is_null() {
                let _ = ready_tx.send(Err("CreateWindowExW failed".into()));
                return;
            }

            let icon_active = create_hicon_from_bgra(&render_bgra(true));
            let icon_paused = create_hicon_from_bgra(&render_bgra(false));
            let tb_msg_w = to_wide("TaskbarCreated");
            let taskbar_created_msg = RegisterWindowMessageW(tb_msg_w.as_ptr());

            let state_box = Box::new(WindowState {
                shared: shared_thread,
                tx,
                icon_active,
                icon_paused,
                taskbar_created_msg,
            });
            let state_ptr = Box::into_raw(state_box);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize);

            add_or_modify_tray(hwnd, &*state_ptr, NIM_ADD);
            let _ = ready_tx.send(Ok(hwnd as usize));

            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            let boxed = Box::from_raw(state_ptr);
            if !boxed.icon_active.is_null() {
                DestroyIcon(boxed.icon_active);
            }
            if !boxed.icon_paused.is_null() {
                DestroyIcon(boxed.icon_paused);
            }
        })
        .map_err(|e| e.to_string())?;

    let hwnd_raw = ready_rx
        .recv()
        .map_err(|_| "tray thread exited early".to_string())??;

    Ok(TrayHandle {
        hwnd_raw,
        shared,
        thread: Some(thread),
    })
}
