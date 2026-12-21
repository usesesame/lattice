use super::{ShellError, validate_app_id};
use std::path::Path;
#[cfg(unix)]
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActivationKind {
    Show,
    QuickAccess,
}

impl ActivationKind {
    #[cfg_attr(not(unix), allow(dead_code))]
    fn as_wire(self) -> &'static [u8] {
        match self {
            ActivationKind::Show => b"SHOW\n",
            ActivationKind::QuickAccess => b"QUICK\n",
        }
    }

    #[cfg_attr(not(unix), allow(dead_code))]
    fn from_wire(bytes: &[u8]) -> Option<Self> {
        match bytes {
            b"SHOW\n" | b"SHOW" => Some(ActivationKind::Show),
            b"QUICK\n" | b"QUICK" => Some(ActivationKind::QuickAccess),
            _ => None,
        }
    }

    #[cfg(target_os = "windows")]
    fn as_wparam(self) -> usize {
        match self {
            ActivationKind::Show => 1,
            ActivationKind::QuickAccess => 2,
        }
    }

    #[cfg(target_os = "windows")]
    fn from_wparam(w: usize) -> Option<Self> {
        match w {
            1 => Some(ActivationKind::Show),
            2 => Some(ActivationKind::QuickAccess),
            _ => None,
        }
    }
}

pub enum SingleInstanceRole {
    Primary(SingleInstanceGuard),
    Secondary,
}

pub struct SingleInstance;

impl SingleInstance {
    pub fn acquire_default<F>(
        app_id: &str,
        activation: ActivationKind,
        on_activate: F,
    ) -> Result<SingleInstanceRole, ShellError>
    where
        F: Fn(ActivationKind) + Send + Sync + 'static,
    {
        Self::acquire(app_id, None, activation, on_activate)
    }

    pub fn acquire<F>(
        app_id: &str,
        dir_override: Option<&Path>,
        activation: ActivationKind,
        on_activate: F,
    ) -> Result<SingleInstanceRole, ShellError>
    where
        F: Fn(ActivationKind) + Send + Sync + 'static,
    {
        let id = validate_app_id(app_id)?;
        acquire_platform(id, dir_override, activation, on_activate)
    }
}

#[cfg(unix)]
pub struct SingleInstanceGuard {
    socket_path: PathBuf,
    _lock_file: std::fs::File,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

#[cfg(unix)]
impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Release);
        let _ = std::os::unix::net::UnixStream::connect(&self.socket_path);
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
        let _ = std::fs::remove_file(&self.socket_path);
    }
}

#[cfg(unix)]
fn socket_stem(app_id: &str) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in app_id.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

#[cfg(unix)]
fn socket_path_in(dir: &Path, app_id: &str) -> PathBuf {
    dir.join(format!("s-{}.sock", socket_stem(app_id)))
}

#[cfg(unix)]
fn lock_path_in(dir: &Path, app_id: &str) -> PathBuf {
    dir.join(format!("l-{}.lock", socket_stem(app_id)))
}

#[cfg(unix)]
fn current_uid(fallback_dir: &Path) -> u32 {
    #[cfg(target_os = "linux")]
    {
        let _ = fallback_dir;
        rustix::process::getuid().as_raw()
    }
    #[cfg(not(target_os = "linux"))]
    {
        use std::os::unix::fs::MetadataExt;
        std::env::var_os("HOME")
            .and_then(|home| std::fs::metadata(home).ok())
            .or_else(|| std::fs::metadata(fallback_dir).ok())
            .map_or(0, |meta| meta.uid())
    }
}

#[cfg(unix)]
fn default_runtime_dir(app_id: &str) -> Result<PathBuf, ShellError> {
    let stem = socket_stem(app_id);
    if let Some(xdg) = std::env::var_os("XDG_RUNTIME_DIR")
        && !xdg.is_empty()
    {
        let candidate = PathBuf::from(xdg).join(format!("lsi-{stem}"));
        if socket_path_in(&candidate, app_id).as_os_str().len() <= 100 {
            return Ok(candidate);
        }
    }
    let base = if let Some(tmp) = std::env::var_os("TMPDIR")
        && !tmp.is_empty()
    {
        PathBuf::from(tmp)
    } else {
        std::env::temp_dir()
    };
    let uid = current_uid(&base);
    let candidate = base.join(format!("lsi-{uid}-{stem}"));
    if socket_path_in(&candidate, app_id).as_os_str().len() <= 100 {
        Ok(candidate)
    } else {
        Ok(PathBuf::from("/tmp").join(format!("lsi-{uid}-{stem}")))
    }
}

#[cfg(unix)]
fn ensure_private_dir(dir: &Path) -> Result<(), ShellError> {
    #[cfg(target_os = "linux")]
    use std::os::unix::fs::MetadataExt;
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};

    match std::fs::symlink_metadata(dir) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(ShellError::Rejected(
                    "single-instance directory is a symlink",
                ));
            }
            if !meta.is_dir() {
                return Err(ShellError::InvalidInput(
                    "single-instance path exists and is not a directory",
                ));
            }
            #[cfg(target_os = "linux")]
            if meta.uid() != rustix::process::getuid().as_raw() {
                return Err(ShellError::Rejected(
                    "single-instance directory is not owned by the current user",
                ));
            }
            if meta.permissions().mode() & 0o077 != 0 {
                std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).map_err(
                    |e| {
                        ShellError::Io(format!(
                            "could not tighten single-instance directory permissions: {e}"
                        ))
                    },
                )?;
            }
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let mut builder = std::fs::DirBuilder::new();
            builder.recursive(true).mode(0o700);
            builder.create(dir).map_err(|e| {
                ShellError::Io(format!("could not create single-instance directory: {e}"))
            })?;
            Ok(())
        }
        Err(e) => Err(ShellError::Io(format!(
            "could not inspect single-instance directory: {e}"
        ))),
    }
}

#[cfg(unix)]
fn send_activation(socket_path: &Path, activation: ActivationKind) -> Result<(), ShellError> {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;
    use std::time::Duration;

    if let Ok(meta) = std::fs::symlink_metadata(socket_path)
        && meta.file_type().is_symlink()
    {
        return Err(ShellError::Rejected("single-instance socket is a symlink"));
    }
    let mut stream = UnixStream::connect(socket_path)
        .map_err(|e| ShellError::Io(format!("could not connect to primary instance: {e}")))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
    stream
        .write_all(activation.as_wire())
        .map_err(|e| ShellError::Io(format!("could not send activation signal: {e}")))?;
    let _ = stream.shutdown(std::net::Shutdown::Write);
    let mut reply = [0u8; 8];
    let n = stream
        .read(&mut reply)
        .map_err(|e| ShellError::Io(format!("primary instance did not acknowledge: {e}")))?;
    if &reply[..n] == b"OK\n" {
        Ok(())
    } else {
        Err(ShellError::Rejected("primary instance rejected activation"))
    }
}

#[cfg(unix)]
fn handle_unix_peer(
    mut stream: std::os::unix::net::UnixStream,
    on_activate: &(dyn Fn(ActivationKind) + Send + Sync),
) {
    use std::io::{Read, Write};
    use std::time::Duration;

    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
    let mut buf = [0u8; 32];
    let Ok(n) = stream.read(&mut buf) else {
        return;
    };
    if n == 0 || n == buf.len() {
        let _ = stream.write_all(b"ERR\n");
        return;
    }
    match ActivationKind::from_wire(&buf[..n]) {
        Some(kind) => {
            on_activate(kind);
            let _ = stream.write_all(b"OK\n");
        }
        None => {
            let _ = stream.write_all(b"ERR\n");
        }
    }
}

#[cfg(unix)]
fn try_lock_exclusive(file: &std::fs::File) -> Result<bool, ShellError> {
    match file.try_lock() {
        Ok(()) => Ok(true),
        Err(std::fs::TryLockError::WouldBlock) => Ok(false),
        Err(std::fs::TryLockError::Error(e)) => Err(ShellError::Io(format!(
            "could not lock single-instance file: {e}"
        ))),
    }
}

#[cfg(unix)]
fn acquire_platform<F>(
    app_id: &str,
    dir_override: Option<&Path>,
    activation: ActivationKind,
    on_activate: F,
) -> Result<SingleInstanceRole, ShellError>
where
    F: Fn(ActivationKind) + Send + Sync + 'static,
{
    use std::os::unix::fs::{FileTypeExt, OpenOptionsExt, PermissionsExt};
    use std::os::unix::net::UnixListener;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    let dir = match dir_override {
        Some(d) => d.to_path_buf(),
        None => default_runtime_dir(app_id)?,
    };
    ensure_private_dir(&dir)?;

    let lock_path = lock_path_in(&dir, app_id);
    if let Ok(meta) = std::fs::symlink_metadata(&lock_path)
        && meta.file_type().is_symlink()
    {
        return Err(ShellError::Rejected(
            "single-instance lock file is a symlink",
        ));
    }
    let lock_file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(&lock_path)
        .map_err(|e| ShellError::Io(format!("could not open single-instance lock: {e}")))?;

    let socket_path = socket_path_in(&dir, app_id);
    let locked = try_lock_exclusive(&lock_file)?;
    if !locked {
        for _ in 0..10 {
            if send_activation(&socket_path, activation).is_ok() {
                return Ok(SingleInstanceRole::Secondary);
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        return Err(ShellError::Io(
            "primary instance is running but unreachable".into(),
        ));
    }

    if let Ok(meta) = std::fs::symlink_metadata(&socket_path) {
        if meta.file_type().is_symlink() {
            return Err(ShellError::Rejected("single-instance socket is a symlink"));
        }
        if meta.file_type().is_socket() {
            std::fs::remove_file(&socket_path).map_err(|e| {
                ShellError::Io(format!(
                    "could not remove stale single-instance socket: {e}"
                ))
            })?;
        } else {
            return Err(ShellError::Rejected(
                "non-socket file occupies single-instance socket path",
            ));
        }
    }

    let listener = UnixListener::bind(&socket_path)
        .map_err(|e| ShellError::Io(format!("could not bind single-instance socket: {e}")))?;
    std::fs::set_permissions(&socket_path, std::fs::Permissions::from_mode(0o600)).map_err(
        |e| {
            let _ = std::fs::remove_file(&socket_path);
            ShellError::Io(format!("could not protect single-instance socket: {e}"))
        },
    )?;

    let stop = Arc::new(AtomicBool::new(false));
    let thread_stop = Arc::clone(&stop);
    let callback = Arc::new(on_activate);
    let thread = std::thread::Builder::new()
        .name("lattice-single-instance".into())
        .spawn(move || {
            for incoming in listener.incoming() {
                if thread_stop.load(Ordering::Acquire) {
                    break;
                }
                if let Ok(stream) = incoming {
                    handle_unix_peer(stream, callback.as_ref());
                }
            }
        })
        .map_err(|e| {
            let _ = std::fs::remove_file(&socket_path);
            ShellError::Io(format!("could not spawn single-instance thread: {e}"))
        })?;

    Ok(SingleInstanceRole::Primary(SingleInstanceGuard {
        socket_path,
        _lock_file: lock_file,
        stop,
        thread: Some(thread),
    }))
}

#[cfg(target_os = "windows")]
pub struct SingleInstanceGuard {
    mutex: windows_sys::Win32::Foundation::HANDLE,
    hwnd: std::sync::Arc<std::sync::atomic::AtomicIsize>,
    thread: Option<std::thread::JoinHandle<()>>,
}

#[cfg(target_os = "windows")]
impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        use windows_sys::Win32::{
            Foundation::{CloseHandle, HWND},
            UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE},
        };
        let raw = self.hwnd.load(std::sync::atomic::Ordering::Acquire);
        if raw != 0 {
            unsafe {
                PostMessageW(raw as HWND, WM_CLOSE, 0, 0);
            }
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
        if !self.mutex.is_null() {
            unsafe {
                CloseHandle(self.mutex);
            }
        }
    }
}

#[cfg(target_os = "windows")]
fn wide_null(s: &str) -> Vec<u16> {
    let mut out: Vec<u16> = s.encode_utf16().collect();
    out.push(0);
    out
}

#[cfg(target_os = "windows")]
struct WinCallbackState {
    msg_id: u32,
    callback: Box<dyn Fn(ActivationKind) + Send + Sync>,
}

#[cfg(target_os = "windows")]
unsafe extern "system" fn win_single_instance_proc(
    hwnd: windows_sys::Win32::Foundation::HWND,
    msg: u32,
    wparam: windows_sys::Win32::Foundation::WPARAM,
    lparam: windows_sys::Win32::Foundation::LPARAM,
) -> windows_sys::Win32::Foundation::LRESULT {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DefWindowProcW, DestroyWindow, GWLP_USERDATA, GetWindowLongPtrW, PostQuitMessage,
        SetWindowLongPtrW, WM_CLOSE, WM_DESTROY,
    };

    if msg == WM_CLOSE {
        unsafe { DestroyWindow(hwnd) };
        return 0;
    }
    if msg == WM_DESTROY {
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            PostQuitMessage(0);
        }
        return 0;
    }
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const WinCallbackState;
    if !ptr.is_null() {
        let state = unsafe { &*ptr };
        if msg == state.msg_id
            && let Some(kind) = ActivationKind::from_wparam(wparam)
        {
            (state.callback)(kind);
            return 1;
        }
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

#[cfg(target_os = "windows")]
fn acquire_platform<F>(
    app_id: &str,
    _dir_override: Option<&Path>,
    activation: ActivationKind,
    on_activate: F,
) -> Result<SingleInstanceRole, ShellError>
where
    F: Fn(ActivationKind) + Send + Sync + 'static,
{
    use std::sync::Arc;
    use std::sync::atomic::{AtomicIsize, Ordering};
    use windows_sys::Win32::{
        Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError},
        System::Threading::CreateMutexW,
        UI::WindowsAndMessaging::{
            CreateWindowExW, DispatchMessageW, FindWindowExW, GWLP_USERDATA, GetMessageW,
            HWND_MESSAGE, MSG, PostMessageW, RegisterClassExW, RegisterWindowMessageW,
            SetWindowLongPtrW, TranslateMessage, UnregisterClassW, WNDCLASSEXW,
        },
    };

    let mutex_name = wide_null(&format!("Local\\LatticeSingleInstance_{app_id}"));
    let class_name = wide_null(&format!("LatticeSingleInstanceClass_{app_id}"));
    let msg_name = wide_null(&format!("LatticeSingleInstanceActivate_{app_id}"));
    let msg_id = unsafe { RegisterWindowMessageW(msg_name.as_ptr()) };
    if msg_id == 0 {
        return Err(ShellError::Io(
            "could not register single-instance window message".into(),
        ));
    }

    let mutex = unsafe { CreateMutexW(std::ptr::null(), 1, mutex_name.as_ptr()) };
    if mutex.is_null() {
        return Err(ShellError::Io(
            "could not create single-instance mutex".into(),
        ));
    }
    let already_exists = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    if already_exists {
        unsafe { CloseHandle(mutex) };
        let existing = unsafe {
            FindWindowExW(
                HWND_MESSAGE,
                std::ptr::null_mut(),
                class_name.as_ptr(),
                std::ptr::null(),
            )
        };
        if !existing.is_null() {
            unsafe { PostMessageW(existing, msg_id, activation.as_wparam(), 0) };
        }
        return Ok(SingleInstanceRole::Secondary);
    }

    let hwnd_slot = Arc::new(AtomicIsize::new(0));
    let thread_hwnd = Arc::clone(&hwnd_slot);
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    let thread = std::thread::Builder::new()
        .name("lattice-single-instance".into())
        .spawn(move || {
            let wc = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(win_single_instance_proc),
                lpszClassName: class_name.as_ptr(),
                ..Default::default()
            };
            unsafe { RegisterClassExW(&wc) };
            let hwnd = unsafe {
                CreateWindowExW(
                    0,
                    class_name.as_ptr(),
                    std::ptr::null(),
                    0,
                    0,
                    0,
                    0,
                    0,
                    HWND_MESSAGE,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null(),
                )
            };
            if hwnd.is_null() {
                let _ = ready_tx.send(false);
                unsafe { UnregisterClassW(class_name.as_ptr(), std::ptr::null_mut()) };
                return;
            }
            let state = Box::new(WinCallbackState {
                msg_id,
                callback: Box::new(on_activate),
            });
            let state_ptr = Box::into_raw(state);
            unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize) };
            thread_hwnd.store(hwnd as isize, Ordering::Release);
            let _ = ready_tx.send(true);
            let mut msg = MSG::default();
            while unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) } > 0 {
                unsafe {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            unsafe {
                drop(Box::from_raw(state_ptr));
                UnregisterClassW(class_name.as_ptr(), std::ptr::null_mut());
            }
        })
        .map_err(|e| {
            unsafe { CloseHandle(mutex) };
            ShellError::Io(format!("could not spawn single-instance thread: {e}"))
        })?;

    if ready_rx.recv().unwrap_or(false) {
        Ok(SingleInstanceRole::Primary(SingleInstanceGuard {
            mutex,
            hwnd: hwnd_slot,
            thread: Some(thread),
        }))
    } else {
        let _ = thread.join();
        unsafe { CloseHandle(mutex) };
        Err(ShellError::Io(
            "could not initialize Windows single-instance window".into(),
        ))
    }
}

#[cfg(not(any(unix, target_os = "windows")))]
pub struct SingleInstanceGuard;

#[cfg(not(any(unix, target_os = "windows")))]
fn acquire_platform<F>(
    _app_id: &str,
    _dir_override: Option<&Path>,
    _activation: ActivationKind,
    _on_activate: F,
) -> Result<SingleInstanceRole, ShellError>
where
    F: Fn(ActivationKind) + Send + Sync + 'static,
{
    Err(ShellError::Unavailable(
        "single-instance handoff is unsupported on this platform".into(),
    ))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::os::unix::fs::symlink;
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::sync::mpsc;
    use std::time::Duration;

    fn temp_dir(label: &str) -> PathBuf {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SEQ: AtomicU64 = AtomicU64::new(1);
        let base = std::env::temp_dir();
        let root = if base.as_os_str().len() <= 24 {
            base
        } else {
            PathBuf::from("/tmp")
        };
        let dir = root.join(format!(
            "lsi-{label}-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn primary_and_secondary_handoff_delivers_activation_and_recovers_after_drop() {
        let dir = temp_dir("handoff");
        let (tx, rx) = mpsc::channel();
        let role1 = SingleInstance::acquire(
            "dev.sesame.test",
            Some(&dir),
            ActivationKind::Show,
            move |kind| {
                let _ = tx.send(kind);
            },
        )
        .unwrap();
        let SingleInstanceRole::Primary(guard) = role1 else {
            panic!("first caller must be primary");
        };

        let role2 = SingleInstance::acquire(
            "dev.sesame.test",
            Some(&dir),
            ActivationKind::QuickAccess,
            |_| {},
        )
        .unwrap();
        assert!(matches!(role2, SingleInstanceRole::Secondary));
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(2)).unwrap(),
            ActivationKind::QuickAccess
        );

        drop(guard);

        let role3 =
            SingleInstance::acquire("dev.sesame.test", Some(&dir), ActivationKind::Show, |_| {})
                .unwrap();
        assert!(matches!(role3, SingleInstanceRole::Primary(_)));
        drop(role3);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stale_socket_recovery_symlink_rejection_and_malformed_ipc_are_safe() {
        let dir = temp_dir("adv");
        let sock = socket_path_in(&dir, "dev.sesame.stale");
        let dead = UnixListener::bind(&sock).unwrap();
        drop(dead);
        assert!(sock.exists());

        let (tx, rx) = mpsc::channel();
        let role = SingleInstance::acquire(
            "dev.sesame.stale",
            Some(&dir),
            ActivationKind::Show,
            move |kind| {
                let _ = tx.send(kind);
            },
        )
        .unwrap();
        let SingleInstanceRole::Primary(guard) = role else {
            panic!("must recover stale socket");
        };

        for bad_payload in [&b"EVIL\n"[..], &b"A".repeat(64)] {
            let mut stream = UnixStream::connect(&sock).unwrap();
            let _ = stream.write_all(bad_payload);
            let _ = stream.shutdown(std::net::Shutdown::Write);
            let mut resp = [0u8; 8];
            let n = stream.read(&mut resp).unwrap();
            assert_eq!(&resp[..n], b"ERR\n");
        }
        assert!(rx.try_recv().is_err());
        drop(guard);

        let sym_dir = temp_dir("sym");
        let link_sock = socket_path_in(&sym_dir, "dev.sesame.link");
        symlink("/tmp/target", &link_sock).unwrap();
        assert!(
            SingleInstance::acquire(
                "dev.sesame.link",
                Some(&sym_dir),
                ActivationKind::Show,
                |_| {}
            )
            .is_err()
        );

        let link_dir = dir.join("dirlink");
        symlink(&sym_dir, &link_dir).unwrap();
        assert!(
            SingleInstance::acquire(
                "dev.sesame.dirlink",
                Some(&link_dir),
                ActivationKind::Show,
                |_| {}
            )
            .is_err()
        );

        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&sym_dir);
    }
}
