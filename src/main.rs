#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod cli;
mod dialog;
mod i18n;
mod icon;
mod inhibitor;
mod ipc;
mod power;
mod state;
mod tray;

use cli::{Action, DaemonOptions};
use inhibitor::{PlatformInhibitor, SleepInhibitor};
use ipc::{IpcRequest, IpcResponse, StartError};
use state::{AppState, InhibitMode, StatusSnapshot};
use std::process::{Command, ExitCode};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};
use tray::{TrayCommand, TrayHandle};

enum DaemonEvent {
    Tray(TrayCommand),
    Ipc(IpcRequest, Sender<IpcResponse>),
    Quit,
}

fn main() -> ExitCode {
    let action = match cli::parse_env() {
        Ok(a) => a,
        Err(err) => {
            attach_parent_console_if_windows();
            eprintln!("error: {err}");
            return ExitCode::from(2);
        }
    };

    if cli::needs_console(&action) {
        attach_parent_console_if_windows();
    }

    match action {
        Action::Help => {
            print!("{}", cli::help_text());
            ExitCode::SUCCESS
        }
        Action::Version => {
            println!("keep-awake {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Action::Status { json } => handle_status(json),
        Action::Stop => handle_remote(IpcRequest::Stop, true),
        Action::Toggle => handle_remote(IpcRequest::Toggle, false),
        Action::Pause => handle_remote(IpcRequest::Pause, false),
        Action::Resume => handle_remote(IpcRequest::Resume, false),
        Action::SetDuration(dur) => handle_remote(IpcRequest::SetDuration(dur), false),
        Action::SetMode(mode) => handle_remote(IpcRequest::SetMode(mode), false),
        Action::DisplayOff => handle_power_cli(IpcRequest::DisplayOff),
        Action::Sleep => handle_power_cli(IpcRequest::Sleep),
        Action::RunCommand {
            mode,
            program,
            args,
        } => run_wrapped_command(mode, &program, &args),
        Action::RunDaemon(opts) => run_daemon(opts),
    }
}

fn handle_status(json: bool) -> ExitCode {
    let snap = match ipc::send_request(&IpcRequest::Status) {
        Ok(IpcResponse::Ok(s)) => s,
        _ => StatusSnapshot::stopped(),
    };
    if json {
        println!("{}", snap.to_json());
    } else {
        println!("{}", snap.to_human());
    }
    if snap.running {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

fn handle_remote(req: IpcRequest, is_stop: bool) -> ExitCode {
    let s = i18n::tr();
    match ipc::send_request(&req) {
        Ok(IpcResponse::Ok(snap)) => {
            if is_stop {
                println!("{}", s.stopped_ok);
            } else {
                println!("{}", snap.to_human());
            }
            ExitCode::SUCCESS
        }
        Ok(IpcResponse::Err(msg)) => {
            eprintln!("error: {msg}");
            ExitCode::from(1)
        }
        Err(_) => {
            println!("○ {}", s.not_running);
            ExitCode::from(1)
        }
    }
}

fn handle_power_cli(req: IpcRequest) -> ExitCode {
    if let Ok(IpcResponse::Ok(_)) = ipc::send_request(&req) {
        return ExitCode::SUCCESS;
    }
    // No daemon running: execute the OS power action directly.
    match req {
        IpcRequest::DisplayOff => {
            std::thread::sleep(Duration::from_millis(200));
            power::turn_display_off_now();
            ExitCode::SUCCESS
        }
        IpcRequest::Sleep => match power::sleep_computer_now() {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("error: {err}");
                ExitCode::from(1)
            }
        },
        _ => ExitCode::from(1),
    }
}

fn run_wrapped_command(mode: InhibitMode, program: &str, args: &[String]) -> ExitCode {
    let mut inhibitor = PlatformInhibitor::new();
    inhibitor.apply(true, mode);

    let status = Command::new(program).args(args).status();
    drop(inhibitor);

    match status {
        Ok(st) => ExitCode::from(st.code().unwrap_or(1) as u8),
        Err(err) => {
            eprintln!("error: failed to launch `{program}`: {err}");
            ExitCode::from(127)
        }
    }
}

fn run_daemon(opts: DaemonOptions) -> ExitCode {
    let (event_tx, event_rx) = mpsc::channel::<DaemonEvent>();

    let ipc_tx = event_tx.clone();
    let _ipc_guard = match ipc::start_server(move |req| {
        let (reply_tx, reply_rx) = mpsc::channel();
        if ipc_tx.send(DaemonEvent::Ipc(req, reply_tx)).is_err() {
            return IpcResponse::Err("daemon shutting down".into());
        }
        reply_rx
            .recv_timeout(Duration::from_secs(2))
            .unwrap_or_else(|_| IpcResponse::Err("daemon timeout".into()))
    }) {
        Ok(guard) => guard,
        Err(StartError::AlreadyRunning) => {
            attach_parent_console_if_windows();
            println!("{}", i18n::tr().already_running);
            return ExitCode::SUCCESS;
        }
        Err(StartError::Io(msg)) => {
            attach_parent_console_if_windows();
            eprintln!("error: IPC initialization failed: {msg}");
            return ExitCode::from(1);
        }
    };

    install_shutdown_signals(event_tx.clone());

    #[cfg(target_os = "macos")]
    {
        if opts.tray {
            let now = Instant::now();
            let initial_state = AppState::new(true, opts.mode, opts.duration, now);
            let initial_view = initial_state.tray_view(now);
            let (tray_tx, tray_rx) = mpsc::channel::<TrayCommand>();
            forward_tray_commands(tray_rx, event_tx.clone());

            tray::run_with_tray(initial_view, tray_tx, move |tray_handle| {
                std::thread::spawn(move || {
                    let terminate_handle = tray_handle;
                    let tray_opt = Some(terminate_handle);
                    run_controller_loop(opts, event_rx, tray_opt, true);
                });
            });
            return ExitCode::SUCCESS;
        }
        run_controller_loop(opts, event_rx, None, false);
        return ExitCode::SUCCESS;
    }

    #[cfg(not(target_os = "macos"))]
    {
        let tray_handle = if opts.tray {
            let now = Instant::now();
            let initial_view = AppState::new(true, opts.mode, opts.duration, now).tray_view(now);
            let (tray_tx, tray_rx) = mpsc::channel::<TrayCommand>();
            forward_tray_commands(tray_rx, event_tx.clone());
            match tray::spawn_tray(initial_view, tray_tx) {
                Ok(h) => Some(h),
                Err(e) => {
                    eprintln!("warning: tray unavailable ({e}); running headless");
                    None
                }
            }
        } else {
            None
        };

        run_controller_loop(opts, event_rx, tray_handle, false);
        ExitCode::SUCCESS
    }
}

fn forward_tray_commands(tray_rx: Receiver<TrayCommand>, event_tx: Sender<DaemonEvent>) {
    let _ = std::thread::Builder::new()
        .name("tray-bridge".into())
        .spawn(move || {
            while let Ok(cmd) = tray_rx.recv() {
                if event_tx.send(DaemonEvent::Tray(cmd)).is_err() {
                    break;
                }
            }
        });
}

fn run_controller_loop(
    opts: DaemonOptions,
    event_rx: Receiver<DaemonEvent>,
    tray: Option<TrayHandle>,
    #[allow(unused_variables)] terminate_macos_app: bool,
) {
    let pid = std::process::id();
    let now = Instant::now();
    let mut state = AppState::new(true, opts.mode, opts.duration, now);
    let mut inhibitor = PlatformInhibitor::new();
    inhibitor.apply(state.active, state.mode);
    if state.active && !inhibitor.is_active() {
        eprintln!("warning: no native sleep inhibitor backend responded");
    }

    if let Some(ref t) = tray {
        t.update(state.tray_view(now));
    }

    let s = i18n::tr();
    if opts.notify {
        send_notification(&inhibitor, tray.as_ref(), s.notif_started_title, s.notif_started_body);
    }

    loop {
        let now = Instant::now();

        if state.check_expiry(now) {
            inhibitor.apply(false, state.mode);
            if let Some(ref t) = tray {
                t.update(state.tray_view(now));
            }
            send_notification(
                &inhibitor,
                tray.as_ref(),
                s.notif_expired_title,
                s.notif_expired_body,
            );
        }

        let wait = next_wake_interval(&state, now);
        let received = match wait {
            Some(dur) => match event_rx.recv_timeout(dur) {
                Ok(ev) => Some(ev),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => break,
            },
            None => match event_rx.recv() {
                Ok(ev) => Some(ev),
                Err(_) => break,
            },
        };

        let now = Instant::now();
        let Some(event) = received else {
            // Periodic minute wakeup: refresh elapsed/remaining display & X11 fallback if needed.
            if state.active {
                inhibitor.tick_idle();
                if let Some(ref t) = tray {
                    t.update(state.tray_view(now));
                }
            }
            continue;
        };

        match event {
            DaemonEvent::Quit | DaemonEvent::Tray(TrayCommand::Quit) => break,
            DaemonEvent::Tray(cmd) => match cmd {
                TrayCommand::DisplayOff => {
                    trigger_display_off(&mut state, &mut inhibitor, tray.as_ref(), now);
                }
                TrayCommand::Sleep => {
                    trigger_sleep(&mut state, &mut inhibitor, tray.as_ref(), now);
                }
                other => {
                    let changed = match other {
                        TrayCommand::Toggle => state.toggle(now),
                        TrayCommand::SetDuration(dur) => state.set_duration(dur, now),
                        TrayCommand::SetMode(mode) => state.set_mode(mode),
                        TrayCommand::DisplayOff | TrayCommand::Sleep | TrayCommand::Quit => {
                            unreachable!()
                        }
                    };
                    if changed {
                        inhibitor.apply(state.active, state.mode);
                        if let Some(ref t) = tray {
                            t.update(state.tray_view(now));
                        }
                    }
                }
            },
            DaemonEvent::Ipc(req, reply_tx) => {
                let mut should_quit = false;
                let mut changed = false;
                let mut do_display_off = false;
                let mut do_sleep = false;
                match req {
                    IpcRequest::Status => {}
                    IpcRequest::Toggle => changed = state.toggle(now),
                    IpcRequest::Pause => changed = state.set_active(false, now),
                    IpcRequest::Resume => changed = state.set_active(true, now),
                    IpcRequest::SetDuration(dur) => changed = state.set_duration(dur, now),
                    IpcRequest::SetMode(mode) => changed = state.set_mode(mode),
                    IpcRequest::DisplayOff => do_display_off = true,
                    IpcRequest::Sleep => do_sleep = true,
                    IpcRequest::Stop => should_quit = true,
                }
                if do_display_off {
                    trigger_display_off(&mut state, &mut inhibitor, tray.as_ref(), now);
                } else if do_sleep {
                    trigger_sleep(&mut state, &mut inhibitor, tray.as_ref(), now);
                } else if changed {
                    inhibitor.apply(state.active, state.mode);
                    if let Some(ref t) = tray {
                        t.update(state.tray_view(now));
                    }
                }
                let snap = state.snapshot(now, pid, &inhibitor.backend_summary());
                let _ = reply_tx.send(IpcResponse::Ok(snap));
                if should_quit {
                    break;
                }
            }
        }
    }

    inhibitor.apply(false, state.mode);
    if opts.notify {
        send_notification(&inhibitor, tray.as_ref(), s.notif_stopped_title, s.notif_stopped_body);
    }

    #[cfg(target_os = "macos")]
    if terminate_macos_app
        && let Some(ref t) = tray
    {
        t.terminate_app();
    }
}

fn trigger_display_off(
    state: &mut AppState,
    inhibitor: &mut PlatformInhibitor,
    tray: Option<&TrayHandle>,
    now: Instant,
) {
    // Keep the computer awake if active, but release display-wake locks so the screen stays off.
    if state.active && state.mode == InhibitMode::DisplayAndSystem {
        state.set_mode(InhibitMode::SystemOnly);
        inhibitor.apply(true, InhibitMode::SystemOnly);
        if let Some(t) = tray {
            t.update(state.tray_view(now));
        }
    }
    power::turn_display_off_async(Duration::from_millis(400));
}

fn trigger_sleep(
    state: &mut AppState,
    inhibitor: &mut PlatformInhibitor,
    tray: Option<&TrayHandle>,
    now: Instant,
) {
    // Pause and release all sleep locks first so the OS accepts the suspend request cleanly.
    if state.set_active(false, now) {
        inhibitor.apply(false, state.mode);
        if let Some(t) = tray {
            t.update(state.tray_view(now));
        }
    }
    power::sleep_computer_async(Duration::from_millis(200));
}

fn next_wake_interval(state: &AppState, now: Instant) -> Option<Duration> {
    if !state.active {
        return None; // Zero CPU wakeups while paused!
    }
    let minute = Duration::from_secs(60);
    match state.remaining(now) {
        Some(rem) if rem < minute => Some(rem.max(Duration::from_millis(200))),
        _ => Some(minute),
    }
}

fn send_notification(
    inhibitor: &PlatformInhibitor,
    tray: Option<&TrayHandle>,
    title: &str,
    body: &str,
) {
    inhibitor.notify(title, body);
    if let Some(t) = tray {
        t.notify(title, body);
    }
}

#[cfg(windows)]
fn attach_parent_console_if_windows() {
    use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
    unsafe {
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

#[cfg(not(windows))]
fn attach_parent_console_if_windows() {}

#[cfg(unix)]
fn install_shutdown_signals(tx: Sender<DaemonEvent>) {
    use std::sync::atomic::{AtomicI32, Ordering};

    static SIGNAL_WRITE_FD: AtomicI32 = AtomicI32::new(-1);

    extern "C" fn handle_signal(_sig: libc::c_int) {
        let fd = SIGNAL_WRITE_FD.load(Ordering::Relaxed);
        if fd >= 0 {
            let byte: u8 = 1;
            unsafe {
                libc::write(fd, &byte as *const u8 as *const libc::c_void, 1);
            }
        }
    }

    let mut fds = [0i32; 2];
    if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
        return;
    }
    let (read_fd, write_fd) = (fds[0], fds[1]);
    SIGNAL_WRITE_FD.store(write_fd, Ordering::SeqCst);

    unsafe {
        let mut sa: libc::sigaction = std::mem::zeroed();
        sa.sa_sigaction = handle_signal as *const () as usize;
        libc::sigemptyset(&mut sa.sa_mask);
        sa.sa_flags = libc::SA_RESTART;
        libc::sigaction(libc::SIGINT, &sa, std::ptr::null_mut());
        libc::sigaction(libc::SIGTERM, &sa, std::ptr::null_mut());
    }

    let _ = std::thread::Builder::new()
        .name("signal-watcher".into())
        .spawn(move || {
            let mut buf = [0u8; 1];
            loop {
                let n = unsafe {
                    libc::read(read_fd, buf.as_mut_ptr() as *mut libc::c_void, 1)
                };
                if n > 0 {
                    let _ = tx.send(DaemonEvent::Quit);
                    break;
                }
                if n == 0 {
                    break;
                }
            }
            unsafe {
                libc::close(read_fd);
                libc::close(write_fd);
            }
        });
}

#[cfg(windows)]
fn install_shutdown_signals(tx: Sender<DaemonEvent>) {
    use std::sync::{Mutex, OnceLock};
    use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;

    static CTRL_TX: OnceLock<Mutex<Sender<DaemonEvent>>> = OnceLock::new();
    let _ = CTRL_TX.set(Mutex::new(tx));

    unsafe extern "system" fn handler(_ctrl_type: u32) -> i32 {
        if let Some(lock) = CTRL_TX.get()
            && let Ok(sender) = lock.lock()
        {
            let _ = sender.send(DaemonEvent::Quit);
        }
        1
    }

    unsafe {
        SetConsoleCtrlHandler(Some(handler), 1);
    }
}
