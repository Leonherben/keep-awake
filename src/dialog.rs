//! Native, zero-dependency input dialog for setting a custom keep-awake duration.

use crate::cli::parse_duration_opt;
use crate::i18n;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

static DIALOG_OPEN: AtomicBool = AtomicBool::new(false);

struct DialogGuard;

impl DialogGuard {
    fn acquire() -> Option<Self> {
        DIALOG_OPEN
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .ok()
            .map(|_| Self)
    }
}

impl Drop for DialogGuard {
    fn drop(&mut self) {
        DIALOG_OPEN.store(false, Ordering::SeqCst);
    }
}

/// Prompts the user for a custom duration string (e.g. `"45"`, `"30m"`, `"1h30m"`, `"inf"`).
///
/// Returns `None` if cancelled or if another dialog is already open.
/// Returns `Some(None)` if the user entered `"inf"` / indefinite, or `Some(Some(dur))`.
pub fn prompt_custom_duration(default_input: &str) -> Option<Option<Duration>> {
    let _guard = DialogGuard::acquire()?;
    let s = i18n::tr();
    let mut prompt = s.dialog_prompt;
    let mut current = default_input.to_string();

    loop {
        let raw = prompt_text(s.dialog_title, prompt, &current)?;
        match parse_duration_opt(&raw) {
            Ok(parsed) => return Some(parsed),
            Err(_) => {
                prompt = s.dialog_invalid;
                current = raw;
            }
        }
    }
}

#[cfg(target_os = "linux")]
fn prompt_text(title: &str, prompt: &str, default_text: &str) -> Option<String> {
    use std::io::ErrorKind;
    use std::process::{Command, Stdio};

    let candidates: [(&str, Vec<String>); 3] = [
        (
            "zenity",
            vec![
                "--entry".into(),
                format!("--title={title}"),
                format!("--text={prompt}"),
                format!("--entry-text={default_text}"),
            ],
        ),
        (
            "kdialog",
            vec![
                "--title".into(),
                title.into(),
                "--inputbox".into(),
                prompt.into(),
                default_text.into(),
            ],
        ),
        (
            "yad",
            vec![
                "--entry".into(),
                format!("--title={title}"),
                format!("--text={prompt}"),
                format!("--entry-text={default_text}"),
            ],
        ),
    ];

    for (prog, args) in candidates {
        match Command::new(prog)
            .args(&args)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
        {
            Ok(out) => {
                if out.status.success() {
                    return Some(String::from_utf8_lossy(&out.stdout).trim().to_string());
                }
                return None;
            }
            Err(err) if err.kind() == ErrorKind::NotFound => continue,
            Err(_) => return None,
        }
    }
    None
}

#[cfg(target_os = "windows")]
fn prompt_text(title: &str, prompt: &str, default_text: &str) -> Option<String> {
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{
        COLOR_BTNFACE, DEFAULT_GUI_FONT, GetStockObject, HBRUSH,
    };
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        BS_DEFPUSHBUTTON, BS_PUSHBUTTON, CreateWindowExW, DefWindowProcW, DestroyWindow,
        DispatchMessageW, ES_AUTOHSCROLL, GWLP_USERDATA, GetMessageW, GetSystemMetrics,
        GetWindowLongPtrW, GetWindowTextW, IDCANCEL, IDOK, IsDialogMessageW, MSG, PostQuitMessage,
        RegisterClassW, SM_CXSCREEN, SM_CYSCREEN, SW_SHOW, SendMessageW, SetForegroundWindow,
        SetWindowLongPtrW, ShowWindow, TranslateMessage, WM_CLOSE, WM_COMMAND, WM_DESTROY,
        WM_SETFONT, WNDCLASSW, WS_BORDER, WS_CAPTION, WS_CHILD, WS_EX_DLGMODALFRAME,
        WS_EX_TOPMOST, WS_POPUP, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE,
    };

    const EM_SETSEL: u32 = 0x00B1;

    struct DialogState {
        edit: HWND,
        result: Option<String>,
    }

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    unsafe extern "system" fn dlg_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut DialogState;
        if !ptr.is_null() {
            let st = unsafe { &mut *ptr };
            match msg {
                WM_COMMAND => {
                    let id = (wparam & 0xFFFF) as i32;
                    if id == IDOK {
                        let mut buf = [0u16; 128];
                        let len =
                            unsafe { GetWindowTextW(st.edit, buf.as_mut_ptr(), buf.len() as i32) };
                        let text = String::from_utf16_lossy(&buf[..len.max(0) as usize]);
                        st.result = Some(text.trim().to_string());
                        unsafe { DestroyWindow(hwnd) };
                        return 0;
                    }
                    if id == IDCANCEL {
                        st.result = None;
                        unsafe { DestroyWindow(hwnd) };
                        return 0;
                    }
                }
                WM_CLOSE => {
                    st.result = None;
                    unsafe { DestroyWindow(hwnd) };
                    return 0;
                }
                WM_DESTROY => {
                    unsafe { PostQuitMessage(0) };
                    return 0;
                }
                _ => {}
            }
        }
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    unsafe {
        let hinst = GetModuleHandleW(std::ptr::null());
        let class_w = to_wide("KeepAwakeCustomDurationDlg");
        let wc = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(dlg_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: std::ptr::null_mut(),
            hCursor: std::ptr::null_mut(),
            hbrBackground: (COLOR_BTNFACE + 1) as usize as HBRUSH,
            lpszMenuName: std::ptr::null(),
            lpszClassName: class_w.as_ptr(),
        };
        RegisterClassW(&wc);

        let width = 380;
        let height = 155;
        let x = (GetSystemMetrics(SM_CXSCREEN) - width) / 2;
        let y = (GetSystemMetrics(SM_CYSCREEN) - height) / 2;

        let title_w = to_wide(title);
        let hwnd = CreateWindowExW(
            WS_EX_DLGMODALFRAME | WS_EX_TOPMOST,
            class_w.as_ptr(),
            title_w.as_ptr(),
            WS_POPUP | WS_CAPTION | WS_SYSMENU,
            x,
            y,
            width,
            height,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinst,
            std::ptr::null(),
        );
        if hwnd.is_null() {
            return None;
        }

        let font = GetStockObject(DEFAULT_GUI_FONT);
        let static_w = to_wide("STATIC");
        let edit_w = to_wide("EDIT");
        let button_w = to_wide("BUTTON");
        let prompt_w = to_wide(prompt);
        let default_w = to_wide(default_text);
        let s = i18n::tr();
        let ok_w = to_wide(s.dialog_ok);
        let cancel_w = to_wide(s.dialog_cancel);

        let label = CreateWindowExW(
            0,
            static_w.as_ptr(),
            prompt_w.as_ptr(),
            WS_CHILD | WS_VISIBLE,
            16,
            14,
            340,
            32,
            hwnd,
            std::ptr::null_mut(),
            hinst,
            std::ptr::null(),
        );
        let edit = CreateWindowExW(
            0,
            edit_w.as_ptr(),
            default_w.as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_BORDER | WS_TABSTOP | (ES_AUTOHSCROLL as u32),
            16,
            50,
            340,
            24,
            hwnd,
            std::ptr::null_mut(),
            hinst,
            std::ptr::null(),
        );
        let ok_btn = CreateWindowExW(
            0,
            button_w.as_ptr(),
            ok_w.as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | (BS_DEFPUSHBUTTON as u32),
            188,
            86,
            80,
            26,
            hwnd,
            IDOK as usize as _,
            hinst,
            std::ptr::null(),
        );
        let cancel_btn = CreateWindowExW(
            0,
            button_w.as_ptr(),
            cancel_w.as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | (BS_PUSHBUTTON as u32),
            276,
            86,
            80,
            26,
            hwnd,
            IDCANCEL as usize as _,
            hinst,
            std::ptr::null(),
        );

        for ctrl in [label, edit, ok_btn, cancel_btn] {
            if !ctrl.is_null() {
                SendMessageW(ctrl, WM_SETFONT, font as usize, 1);
            }
        }

        let mut state = DialogState { edit, result: None };
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, &mut state as *mut DialogState as isize);

        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
        SetFocus(edit);
        SendMessageW(edit, EM_SETSEL, 0, -1);

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            if IsDialogMessageW(hwnd, &msg) == 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }

        state.result
    }
}

#[cfg(target_os = "macos")]
fn prompt_text(title: &str, prompt: &str, default_text: &str) -> Option<String> {
    use std::ffi::{CStr, CString, c_char, c_void};

    type Id = *mut c_void;
    type Sel = *const c_void;
    type Class = *const c_void;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct NSPoint {
        x: f64,
        y: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct NSSize {
        width: f64,
        height: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct NSRect {
        origin: NSPoint,
        size: NSSize,
    }

    #[link(name = "objc")]
    unsafe extern "C" {
        fn objc_getClass(name: *const c_char) -> Class;
        fn sel_registerName(name: *const c_char) -> Sel;
        fn objc_msgSend();
    }

    fn sel(name: &str) -> Sel {
        let c = CString::new(name).unwrap();
        unsafe { sel_registerName(c.as_ptr()) }
    }
    fn cls(name: &str) -> Class {
        let c = CString::new(name).unwrap();
        unsafe { objc_getClass(c.as_ptr()) }
    }
    unsafe fn nsstring(text: &str) -> Id {
        let c = CString::new(text).unwrap_or_else(|_| CString::new("").unwrap());
        let f: unsafe extern "C" fn(Class, Sel, *const c_char) -> Id =
            unsafe { std::mem::transmute(objc_msgSend as *const ()) };
        unsafe { f(cls("NSString"), sel("stringWithUTF8String:"), c.as_ptr()) }
    }

    unsafe {
        let alloc: unsafe extern "C" fn(Class, Sel) -> Id =
            std::mem::transmute(objc_msgSend as *const ());
        let init: unsafe extern "C" fn(Id, Sel) -> Id =
            std::mem::transmute(objc_msgSend as *const ());
        let set_id: unsafe extern "C" fn(Id, Sel, Id) =
            std::mem::transmute(objc_msgSend as *const ());
        let add_btn: unsafe extern "C" fn(Id, Sel, Id) -> Id =
            std::mem::transmute(objc_msgSend as *const ());

        let alert = init(alloc(cls("NSAlert"), sel("alloc")), sel("init"));
        set_id(alert, sel("setMessageText:"), nsstring(title));
        set_id(alert, sel("setInformativeText:"), nsstring(prompt));

        let s = i18n::tr();
        let _ = add_btn(alert, sel("addButtonWithTitle:"), nsstring(s.dialog_ok));
        let _ = add_btn(alert, sel("addButtonWithTitle:"), nsstring(s.dialog_cancel));

        let init_frame: unsafe extern "C" fn(Id, Sel, NSRect) -> Id =
            std::mem::transmute(objc_msgSend as *const ());
        let field = init_frame(
            alloc(cls("NSTextField"), sel("alloc")),
            sel("initWithFrame:"),
            NSRect {
                origin: NSPoint { x: 0.0, y: 0.0 },
                size: NSSize {
                    width: 240.0,
                    height: 24.0,
                },
            },
        );
        set_id(field, sel("setStringValue:"), nsstring(default_text));
        set_id(alert, sel("setAccessoryView:"), field);

        // Bring app to front so the dialog gets keyboard focus
        let shared_app: unsafe extern "C" fn(Class, Sel) -> Id =
            std::mem::transmute(objc_msgSend as *const ());
        let app = shared_app(cls("NSApplication"), sel("sharedApplication"));
        let activate: unsafe extern "C" fn(Id, Sel, i8) =
            std::mem::transmute(objc_msgSend as *const ());
        activate(app, sel("activateIgnoringOtherApps:"), 1);

        let run_modal: unsafe extern "C" fn(Id, Sel) -> isize =
            std::mem::transmute(objc_msgSend as *const ());
        // NSAlertFirstButtonReturn == 1000
        let resp = run_modal(alert, sel("runModal"));
        if resp != 1000 {
            return None;
        }

        let str_val: unsafe extern "C" fn(Id, Sel) -> Id =
            std::mem::transmute(objc_msgSend as *const ());
        let utf8: unsafe extern "C" fn(Id, Sel) -> *const c_char =
            std::mem::transmute(objc_msgSend as *const ());
        let ns_val = str_val(field, sel("stringValue"));
        let ptr = utf8(ns_val, sel("UTF8String"));
        if ptr.is_null() {
            return None;
        }
        Some(CStr::from_ptr(ptr).to_string_lossy().trim().to_string())
    }
}
