use crate::ipc::{IpcRequest, IpcResponse, StartError};
use std::ffi::CString;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

pub fn socket_path() -> PathBuf {
    if let Ok(runtime_dir) = std::env::var("XDG_RUNTIME_DIR")
        && !runtime_dir.is_empty()
    {
        return PathBuf::from(runtime_dir).join("keep-awake.sock");
    }
    let uid = unsafe { libc::getuid() };
    std::env::temp_dir().join(format!("keep-awake-{uid}.sock"))
}

pub struct IpcServerGuard {
    path: PathBuf,
    stop: Arc<AtomicBool>,
}

impl Drop for IpcServerGuard {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Poke the listener so accept() exits promptly
        let _ = UnixStream::connect(&self.path);
        let _ = fs::remove_file(&self.path);
    }
}

pub fn start_server<F>(handler: F) -> Result<IpcServerGuard, StartError>
where
    F: Fn(IpcRequest) -> IpcResponse + Send + Sync + 'static,
{
    let path = socket_path();

    // If another live instance answers on the socket, bail out cleanly.
    if UnixStream::connect(&path).is_ok() {
        return Err(StartError::AlreadyRunning);
    }

    // Remove stale socket file left over from an unexpected crash.
    let _ = fs::remove_file(&path);

    let listener = UnixListener::bind(&path).map_err(|e| StartError::Io(e.to_string()))?;

    // Restrict socket to current user (0600)
    if let Ok(c_path) = CString::new(path.as_os_str().as_bytes()) {
        unsafe {
            libc::chmod(c_path.as_ptr(), 0o600);
        }
    }

    let stop = Arc::new(AtomicBool::new(false));
    let stop_flag = Arc::clone(&stop);

    thread::Builder::new()
        .name("ipc-server".into())
        .spawn(move || {
            for incoming in listener.incoming() {
                if stop_flag.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(mut stream) = incoming else {
                    continue;
                };
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));

                let mut line = String::new();
                let read_ok = {
                    let mut reader = BufReader::new(&stream);
                    reader.read_line(&mut line).is_ok()
                };
                if !read_ok || line.trim().is_empty() {
                    continue;
                }

                let response = match IpcRequest::from_wire(&line) {
                    Ok(req) => handler(req),
                    Err(msg) => IpcResponse::Err(msg),
                };
                let _ = stream.write_all(response.to_wire().as_bytes());
                let _ = stream.flush();
            }
        })
        .map_err(|e| StartError::Io(e.to_string()))?;

    Ok(IpcServerGuard { path, stop })
}

pub fn send_request(req: &IpcRequest) -> Result<IpcResponse, String> {
    let path = socket_path();
    let mut stream = UnixStream::connect(&path).map_err(|_| "not running".to_string())?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));

    let wire = format!("{}\n", req.to_wire());
    stream
        .write_all(wire.as_bytes())
        .map_err(|e| e.to_string())?;
    stream.flush().map_err(|e| e.to_string())?;

    let mut line = String::new();
    let mut reader = BufReader::new(&stream);
    reader.read_line(&mut line).map_err(|e| e.to_string())?;
    IpcResponse::from_wire(&line)
}
