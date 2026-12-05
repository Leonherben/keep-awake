use crate::ipc::{IpcRequest, IpcResponse, StartError};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, ERROR_PIPE_CONNECTED, GENERIC_READ, GENERIC_WRITE,
    GetLastError, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FlushFileBuffers, OPEN_EXISTING, PIPE_ACCESS_DUPLEX, ReadFile, WriteFile,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE,
    PIPE_WAIT, WaitNamedPipeW,
};
use windows_sys::Win32::System::Threading::{CreateMutexW, ReleaseMutex};

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn pipe_name() -> String {
    let user: String = std::env::var("USERNAME")
        .unwrap_or_else(|_| "user".into())
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    format!(r"\\.\pipe\keep-awake-{user}")
}

fn mutex_name() -> String {
    r"Local\keep-awake-single-instance".into()
}

pub struct IpcServerGuard {
    mutex: HANDLE,
    pipe: String,
    stop: Arc<AtomicBool>,
}

// Win32 HANDLE is safe to close on drop from the owner thread.
unsafe impl Send for IpcServerGuard {}

impl Drop for IpcServerGuard {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Unblock ConnectNamedPipe by briefly connecting as client
        let wide = to_wide(&self.pipe);
        unsafe {
            let h = CreateFileW(
                wide.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                0,
                std::ptr::null(),
                OPEN_EXISTING,
                0,
                std::ptr::null_mut(),
            );
            if h != INVALID_HANDLE_VALUE {
                CloseHandle(h);
            }
            if !self.mutex.is_null() {
                ReleaseMutex(self.mutex);
                CloseHandle(self.mutex);
            }
        }
    }
}

pub fn start_server<F>(handler: F) -> Result<IpcServerGuard, StartError>
where
    F: Fn(IpcRequest) -> IpcResponse + Send + Sync + 'static,
{
    let mname = to_wide(&mutex_name());
    let mutex = unsafe { CreateMutexW(std::ptr::null(), 1, mname.as_ptr()) };
    if mutex.is_null() {
        return Err(StartError::Io("CreateMutexW failed".into()));
    }
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        unsafe { CloseHandle(mutex) };
        return Err(StartError::AlreadyRunning);
    }

    let pipe = pipe_name();
    let pipe_thread = pipe.clone();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_flag = Arc::clone(&stop);

    thread::Builder::new()
        .name("ipc-server".into())
        .spawn(move || {
            let wide_pipe = to_wide(&pipe_thread);
            while !stop_flag.load(Ordering::SeqCst) {
                let handle = unsafe {
                    CreateNamedPipeW(
                        wide_pipe.as_ptr(),
                        PIPE_ACCESS_DUPLEX,
                        PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                        4,
                        4096,
                        4096,
                        0,
                        std::ptr::null(),
                    )
                };
                if handle == INVALID_HANDLE_VALUE {
                    break;
                }

                let connected = unsafe {
                    ConnectNamedPipe(handle, std::ptr::null_mut()) != 0
                        || GetLastError() == ERROR_PIPE_CONNECTED
                };

                if connected && !stop_flag.load(Ordering::SeqCst) {
                    let mut buf = [0u8; 1024];
                    let mut read_bytes: u32 = 0;
                    let ok = unsafe {
                        ReadFile(
                            handle,
                            buf.as_mut_ptr(),
                            buf.len() as u32,
                            &mut read_bytes,
                            std::ptr::null_mut(),
                        ) != 0
                    };
                    if ok && read_bytes > 0 {
                        let line = String::from_utf8_lossy(&buf[..read_bytes as usize]);
                        let resp = match IpcRequest::from_wire(&line) {
                            Ok(req) => handler(req),
                            Err(msg) => IpcResponse::Err(msg),
                        };
                        let bytes = resp.to_wire();
                        let mut written: u32 = 0;
                        unsafe {
                            WriteFile(
                                handle,
                                bytes.as_ptr(),
                                bytes.len() as u32,
                                &mut written,
                                std::ptr::null_mut(),
                            );
                            FlushFileBuffers(handle);
                        }
                    }
                }

                unsafe {
                    DisconnectNamedPipe(handle);
                    CloseHandle(handle);
                }
            }
        })
        .map_err(|e| {
            unsafe {
                ReleaseMutex(mutex);
                CloseHandle(mutex);
            }
            StartError::Io(e.to_string())
        })?;

    Ok(IpcServerGuard { mutex, pipe, stop })
}

pub fn send_request(req: &IpcRequest) -> Result<IpcResponse, String> {
    let wide_pipe = to_wide(&pipe_name());
    unsafe {
        WaitNamedPipeW(wide_pipe.as_ptr(), 1500);
        let handle = CreateFileW(
            wide_pipe.as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            0,
            std::ptr::null(),
            OPEN_EXISTING,
            0,
            std::ptr::null_mut(),
        );
        if handle == INVALID_HANDLE_VALUE {
            return Err("not running".into());
        }

        let wire = format!("{}\n", req.to_wire());
        let mut written: u32 = 0;
        let write_ok = WriteFile(
            handle,
            wire.as_ptr(),
            wire.len() as u32,
            &mut written,
            std::ptr::null_mut(),
        ) != 0;
        if !write_ok {
            CloseHandle(handle);
            return Err("failed to write IPC request".into());
        }

        let mut buf = [0u8; 2048];
        let mut read_bytes: u32 = 0;
        let read_ok = ReadFile(
            handle,
            buf.as_mut_ptr(),
            buf.len() as u32,
            &mut read_bytes,
            std::ptr::null_mut(),
        ) != 0;
        CloseHandle(handle);

        if !read_ok || read_bytes == 0 {
            return Err("empty IPC response".into());
        }
        let line = String::from_utf8_lossy(&buf[..read_bytes as usize]);
        IpcResponse::from_wire(&line)
    }
}
