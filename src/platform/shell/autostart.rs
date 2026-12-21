use super::{ShellError, validate_app_id};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

pub const MINIMIZED_LAUNCH_ARG: &str = "--minimized";

pub fn launched_minimized<I, S>(args: I) -> bool
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    args.into_iter()
        .any(|arg| arg.as_ref() == OsStr::new(MINIMIZED_LAUNCH_ARG))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AutostartSpec {
    pub app_id: String,
    pub name: String,
    pub executable: PathBuf,
    pub args: Vec<String>,
}

impl AutostartSpec {
    fn validate_common(&self) -> Result<&str, ShellError> {
        validate_app_id(&self.app_id)?;
        if self.name.len() > 128
            || self.name.trim().is_empty()
            || self.name.chars().any(|c| c.is_control())
        {
            return Err(ShellError::InvalidInput(
                "autostart name must be 1 to 128 printable characters",
            ));
        }
        let exe_str = self.executable.to_str().ok_or(ShellError::InvalidInput(
            "autostart executable path must be valid UTF-8",
        ))?;
        if exe_str.is_empty() || exe_str.chars().any(|c| c.is_control()) {
            return Err(ShellError::Rejected(
                "autostart executable path contains control characters",
            ));
        }
        for arg in &self.args {
            if arg.is_empty() || arg.len() > 256 || arg.chars().any(|c| c.is_control()) {
                return Err(ShellError::Rejected(
                    "autostart argument contains invalid or control characters",
                ));
            }
        }
        Ok(exe_str)
    }

    pub fn validate(&self) -> Result<(), ShellError> {
        #[cfg(target_os = "windows")]
        {
            self.validate_windows().map(|_| ())
        }
        #[cfg(not(target_os = "windows"))]
        {
            self.validate_posix().map(|_| ())
        }
    }

    fn validate_posix(&self) -> Result<&str, ShellError> {
        let exe = self.validate_common()?;
        if !exe.starts_with('/') {
            return Err(ShellError::InvalidInput(
                "autostart executable path must be absolute",
            ));
        }
        Ok(exe)
    }

    fn validate_windows(&self) -> Result<&str, ShellError> {
        let exe = self.validate_common()?;
        if exe.contains('"') || exe.ends_with('\\') || exe.ends_with('/') {
            return Err(ShellError::Rejected(
                "Windows autostart executable path contains forbidden characters",
            ));
        }
        let bytes = exe.as_bytes();
        let is_drive = bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && matches!(bytes[2], b'\\' | b'/');
        let is_unc = if let Some(rest) = exe.strip_prefix("\\\\") {
            let mut parts = rest.split(['\\', '/']);
            matches!(
                (parts.next(), parts.next(), parts.next()),
                (Some(server), Some(share), Some(file))
                    if !server.is_empty()
                        && !matches!(server, "." | ".." | "?")
                        && !share.is_empty()
                        && !matches!(share, "." | "..")
                        && !file.is_empty()
            )
        } else {
            false
        };
        if !is_drive && !is_unc {
            return Err(ShellError::InvalidInput(
                "Windows autostart executable path must be an absolute local or UNC path",
            ));
        }
        Ok(exe)
    }
}

fn escape_windows_command_arg(arg: &str) -> String {
    let mut out = String::with_capacity(arg.len() + 2);
    out.push('"');
    let mut backslashes = 0usize;
    for ch in arg.chars() {
        match ch {
            '\\' => backslashes += 1,
            '"' => {
                for _ in 0..(backslashes * 2 + 1) {
                    out.push('\\');
                }
                out.push('"');
                backslashes = 0;
            }
            _ => {
                for _ in 0..backslashes {
                    out.push('\\');
                }
                out.push(ch);
                backslashes = 0;
            }
        }
    }
    for _ in 0..(backslashes * 2) {
        out.push('\\');
    }
    out.push('"');
    out
}

pub fn render_windows_run_value(spec: &AutostartSpec) -> Result<String, ShellError> {
    let exe = spec.validate_windows()?;
    let mut parts = Vec::with_capacity(1 + spec.args.len());
    parts.push(format!("\"{exe}\""));
    for arg in &spec.args {
        parts.push(escape_windows_command_arg(arg));
    }
    Ok(parts.join(" "))
}

fn escape_desktop_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            _ => out.push(ch),
        }
    }
    out
}

fn escape_desktop_exec_arg(arg: &str) -> String {
    let mut out = String::with_capacity(arg.len() + 2);
    out.push('"');
    for ch in arg.chars() {
        match ch {
            '\\' => out.push_str("\\\\\\\\"),
            '"' => out.push_str("\\\\\""),
            '`' => out.push_str("\\\\`"),
            '$' => out.push_str("\\\\$"),
            '%' => out.push_str("%%"),
            _ => out.push(ch),
        }
    }
    out.push('"');
    out
}

pub fn render_xdg_desktop_entry(spec: &AutostartSpec) -> Result<String, ShellError> {
    let exe = spec.validate_posix()?;
    let mut exec_parts = Vec::with_capacity(1 + spec.args.len());
    exec_parts.push(escape_desktop_exec_arg(exe));
    for arg in &spec.args {
        exec_parts.push(escape_desktop_exec_arg(arg));
    }
    let name = escape_desktop_string(spec.name.trim());
    Ok(format!(
        "[Desktop Entry]\nType=Application\nVersion=1.0\nName={name}\nExec={}\nTerminal=false\nX-GNOME-Autostart-enabled=true\n",
        exec_parts.join(" ")
    ))
}

fn escape_xml(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

pub fn render_macos_launch_agent(spec: &AutostartSpec) -> Result<String, ShellError> {
    let exe = spec.validate_posix()?;
    let mut program_args = String::new();
    program_args.push_str(&format!("        <string>{}</string>\n", escape_xml(exe)));
    for arg in &spec.args {
        program_args.push_str(&format!("        <string>{}</string>\n", escape_xml(arg)));
    }
    Ok(format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
<plist version=\"1.0\">\n\
<dict>\n\
    <key>Label</key>\n\
    <string>{}</string>\n\
    <key>ProgramArguments</key>\n\
    <array>\n\
{program_args}\
    </array>\n\
    <key>RunAtLoad</key>\n\
    <true/>\n\
</dict>\n\
</plist>\n",
        escape_xml(&spec.app_id)
    ))
}

enum AutostartBackend {
    Directory(PathBuf),
    #[cfg(target_os = "windows")]
    WindowsRegistry(String),
}

pub struct Autostart {
    backend: AutostartBackend,
}

impl Autostart {
    pub fn in_dir(dir: PathBuf) -> Self {
        Self {
            backend: AutostartBackend::Directory(dir),
        }
    }

    #[cfg(all(target_os = "windows", test))]
    fn in_windows_registry_subkey(subkey: String) -> Self {
        Self {
            backend: AutostartBackend::WindowsRegistry(subkey),
        }
    }

    #[cfg(target_os = "linux")]
    pub fn default_for_platform() -> Result<Self, ShellError> {
        let base = if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME")
            && !xdg.is_empty()
        {
            PathBuf::from(xdg)
        } else {
            let home = std::env::var_os("HOME").ok_or_else(|| {
                ShellError::Unavailable("HOME environment variable is unset".into())
            })?;
            PathBuf::from(home).join(".config")
        };
        Ok(Self::in_dir(base.join("autostart")))
    }

    #[cfg(target_os = "macos")]
    pub fn default_for_platform() -> Result<Self, ShellError> {
        let home = std::env::var_os("HOME")
            .ok_or_else(|| ShellError::Unavailable("HOME environment variable is unset".into()))?;
        Ok(Self::in_dir(
            PathBuf::from(home).join("Library").join("LaunchAgents"),
        ))
    }

    #[cfg(target_os = "windows")]
    pub fn default_for_platform() -> Result<Self, ShellError> {
        Ok(Self {
            backend: AutostartBackend::WindowsRegistry(
                r"Software\Microsoft\Windows\CurrentVersion\Run".into(),
            ),
        })
    }

    #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
    pub fn default_for_platform() -> Result<Self, ShellError> {
        Err(ShellError::Unavailable(
            "autostart is unsupported on this platform".into(),
        ))
    }

    fn entry_path(dir: &Path, app_id: &str) -> Result<PathBuf, ShellError> {
        let id = validate_app_id(app_id)?;
        #[cfg(target_os = "macos")]
        let file_name = format!("{id}.plist");
        #[cfg(not(target_os = "macos"))]
        let file_name = format!("{id}.desktop");
        Ok(dir.join(file_name))
    }

    pub fn is_enabled(&self, app_id: &str) -> Result<bool, ShellError> {
        match &self.backend {
            AutostartBackend::Directory(dir) => {
                ensure_safe_dir_if_exists(dir)?;
                let path = Self::entry_path(dir, app_id)?;
                match std::fs::symlink_metadata(&path) {
                    Ok(meta) => {
                        if meta.file_type().is_symlink() {
                            return Err(ShellError::Rejected("autostart entry is a symlink"));
                        }
                        Ok(meta.is_file())
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
                    Err(e) => Err(ShellError::Io(format!(
                        "could not inspect autostart entry: {e}"
                    ))),
                }
            }
            #[cfg(target_os = "windows")]
            AutostartBackend::WindowsRegistry(subkey) => {
                let id = validate_app_id(app_id)?;
                windows_registry_is_enabled(subkey, id)
            }
        }
    }

    pub fn enable(&self, spec: &AutostartSpec) -> Result<PathBuf, ShellError> {
        match &self.backend {
            AutostartBackend::Directory(dir) => {
                #[cfg(target_os = "macos")]
                let contents = render_macos_launch_agent(spec)?;
                #[cfg(not(target_os = "macos"))]
                let contents = render_xdg_desktop_entry(spec)?;

                ensure_safe_dir(dir)?;
                let target = Self::entry_path(dir, &spec.app_id)?;
                if let Ok(meta) = std::fs::symlink_metadata(&target)
                    && meta.file_type().is_symlink()
                {
                    return Err(ShellError::Rejected(
                        "refusing to overwrite symlinked autostart entry",
                    ));
                }
                write_atomic_private(dir, &target, &spec.app_id, contents.as_bytes())?;
                Ok(target)
            }
            #[cfg(target_os = "windows")]
            AutostartBackend::WindowsRegistry(subkey) => windows_registry_enable(subkey, spec),
        }
    }

    pub fn disable(&self, app_id: &str) -> Result<(), ShellError> {
        match &self.backend {
            AutostartBackend::Directory(dir) => {
                ensure_safe_dir_if_exists(dir)?;
                let target = Self::entry_path(dir, app_id)?;
                match std::fs::symlink_metadata(&target) {
                    Ok(meta) => {
                        if meta.file_type().is_symlink() {
                            return Err(ShellError::Rejected(
                                "refusing to remove symlinked autostart entry",
                            ));
                        }
                        std::fs::remove_file(&target).map_err(|e| {
                            ShellError::Io(format!("could not remove autostart entry: {e}"))
                        })?;
                        Ok(())
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                    Err(e) => Err(ShellError::Io(format!(
                        "could not inspect autostart entry: {e}"
                    ))),
                }
            }
            #[cfg(target_os = "windows")]
            AutostartBackend::WindowsRegistry(subkey) => {
                let id = validate_app_id(app_id)?;
                windows_registry_disable(subkey, id)
            }
        }
    }
}

#[cfg(target_os = "windows")]
struct RegKeyGuard(windows_sys::Win32::System::Registry::HKEY);

#[cfg(target_os = "windows")]
impl Drop for RegKeyGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                windows_sys::Win32::System::Registry::RegCloseKey(self.0);
            }
        }
    }
}

#[cfg(target_os = "windows")]
fn wide_null(value: &str) -> Vec<u16> {
    let mut wide: Vec<u16> = value.encode_utf16().collect();
    wide.push(0);
    wide
}

#[cfg(target_os = "windows")]
fn windows_registry_is_enabled(subkey: &str, app_id: &str) -> Result<bool, ShellError> {
    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, REG_SZ, RegOpenKeyExW, RegQueryValueExW,
    };

    let subkey_w = wide_null(subkey);
    let mut key: HKEY = std::ptr::null_mut();
    let status =
        unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, subkey_w.as_ptr(), 0, KEY_READ, &mut key) };
    if status == ERROR_FILE_NOT_FOUND {
        return Ok(false);
    }
    if status != ERROR_SUCCESS {
        return Err(ShellError::Io(format!(
            "could not open Windows autostart registry key: error {status}"
        )));
    }
    let _guard = RegKeyGuard(key);

    let value_w = wide_null(app_id);
    let mut value_type = 0u32;
    let mut byte_len = 0u32;
    let query_status = unsafe {
        RegQueryValueExW(
            key,
            value_w.as_ptr(),
            std::ptr::null(),
            &mut value_type,
            std::ptr::null_mut(),
            &mut byte_len,
        )
    };
    if query_status == ERROR_FILE_NOT_FOUND {
        return Ok(false);
    }
    if query_status != ERROR_SUCCESS {
        return Err(ShellError::Io(format!(
            "could not query Windows autostart registry value: error {query_status}"
        )));
    }
    Ok(value_type == REG_SZ && byte_len > 2)
}

#[cfg(target_os = "windows")]
fn windows_registry_enable(subkey: &str, spec: &AutostartSpec) -> Result<PathBuf, ShellError> {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_SZ, RegCreateKeyExW, RegSetValueExW,
    };

    let command = render_windows_run_value(spec)?;
    let subkey_w = wide_null(subkey);
    let mut key: HKEY = std::ptr::null_mut();
    let status = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            subkey_w.as_ptr(),
            0,
            std::ptr::null(),
            0,
            KEY_SET_VALUE,
            std::ptr::null(),
            &mut key,
            std::ptr::null_mut(),
        )
    };
    if status != ERROR_SUCCESS {
        return Err(ShellError::Io(format!(
            "could not open or create Windows autostart registry key: error {status}"
        )));
    }
    let _guard = RegKeyGuard(key);

    let value_w = wide_null(&spec.app_id);
    let data_w = wide_null(&command);
    let byte_len = data_w
        .len()
        .checked_mul(2)
        .and_then(|n| u32::try_from(n).ok())
        .ok_or(ShellError::InvalidInput(
            "Windows autostart command is too long",
        ))?;
    let set_status = unsafe {
        RegSetValueExW(
            key,
            value_w.as_ptr(),
            0,
            REG_SZ,
            data_w.as_ptr().cast(),
            byte_len,
        )
    };
    if set_status != ERROR_SUCCESS {
        return Err(ShellError::Io(format!(
            "could not write Windows autostart registry value: error {set_status}"
        )));
    }
    Ok(PathBuf::from(format!(r"HKCU\{subkey}\{}", spec.app_id)))
}

#[cfg(target_os = "windows")]
fn windows_registry_disable(subkey: &str, app_id: &str) -> Result<(), ShellError> {
    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, RegDeleteValueW, RegOpenKeyExW,
    };

    let subkey_w = wide_null(subkey);
    let mut key: HKEY = std::ptr::null_mut();
    let status = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            subkey_w.as_ptr(),
            0,
            KEY_SET_VALUE,
            &mut key,
        )
    };
    if status == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    if status != ERROR_SUCCESS {
        return Err(ShellError::Io(format!(
            "could not open Windows autostart registry key: error {status}"
        )));
    }
    let _guard = RegKeyGuard(key);

    let value_w = wide_null(app_id);
    let delete_status = unsafe { RegDeleteValueW(key, value_w.as_ptr()) };
    if delete_status == ERROR_SUCCESS || delete_status == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    Err(ShellError::Io(format!(
        "could not remove Windows autostart registry value: error {delete_status}"
    )))
}

fn ensure_safe_dir_if_exists(dir: &Path) -> Result<(), ShellError> {
    match std::fs::symlink_metadata(dir) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(ShellError::Rejected("autostart directory is a symlink"));
            }
            if !meta.is_dir() {
                return Err(ShellError::InvalidInput(
                    "autostart path exists and is not a directory",
                ));
            }
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(ShellError::Io(format!(
            "could not inspect autostart directory: {e}"
        ))),
    }
}

fn ensure_safe_dir(dir: &Path) -> Result<(), ShellError> {
    if let Ok(meta) = std::fs::symlink_metadata(dir) {
        if meta.file_type().is_symlink() {
            return Err(ShellError::Rejected("autostart directory is a symlink"));
        }
        if !meta.is_dir() {
            return Err(ShellError::InvalidInput(
                "autostart path exists and is not a directory",
            ));
        }
        return Ok(());
    }
    std::fs::create_dir_all(dir)
        .map_err(|e| ShellError::Io(format!("could not create autostart directory: {e}")))?;
    Ok(())
}

fn write_atomic_private(
    dir: &Path,
    target: &Path,
    app_id: &str,
    bytes: &[u8],
) -> Result<(), ShellError> {
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TMP_SEQ: AtomicU64 = AtomicU64::new(1);
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = dir.join(format!(".{app_id}.{}.{seq}.tmp", std::process::id()));

    let mut open = std::fs::OpenOptions::new();
    open.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        open.mode(0o600);
    }
    let mut file = open
        .open(&tmp)
        .map_err(|e| ShellError::Io(format!("could not create temporary autostart file: {e}")))?;
    let write_res = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    if let Err(e) = write_res {
        let _ = std::fs::remove_file(&tmp);
        return Err(ShellError::Io(format!(
            "could not write autostart entry: {e}"
        )));
    }
    if let Err(e) = std::fs::rename(&tmp, target) {
        let _ = std::fs::remove_file(&tmp);
        return Err(ShellError::Io(format!(
            "could not install autostart entry: {e}"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launched_minimized_detects_exact_flag_only() {
        assert!(launched_minimized(["sesame", "--minimized"]));
        assert!(!launched_minimized(["sesame", "--minimized=false"]));
        assert!(!launched_minimized(["sesame", "minimized"]));
        assert!(!launched_minimized::<[&str; 0], _>([]));
    }

    #[test]
    fn desktop_entry_and_plist_escape_special_characters_and_reject_control_chars() {
        let spec = AutostartSpec {
            app_id: "dev.sesame.desktop".into(),
            name: "Sesame\\Vault <Co> & Co".into(),
            executable: PathBuf::from("/opt/Sesame App/sesame\"$1`%u"),
            args: vec![
                MINIMIZED_LAUNCH_ARG.into(),
                "arg&<\"'>".into(),
                "trail\\".into(),
            ],
        };
        let desktop = render_xdg_desktop_entry(&spec).unwrap();
        assert!(desktop.contains("Name=Sesame\\\\Vault <Co> & Co\n"));
        assert!(desktop.contains(
            "Exec=\"/opt/Sesame App/sesame\\\\\"\\\\$1\\\\`%%u\" \"--minimized\" \"arg&<\\\\\"'>\" \"trail\\\\\\\\\"\n"
        ));

        let plist = render_macos_launch_agent(&spec).unwrap();
        assert!(plist.contains("<string>dev.sesame.desktop</string>"));
        assert!(plist.contains("<string>arg&amp;&lt;&quot;&apos;&gt;</string>"));
        assert!(plist.contains("<string>trail\\</string>"));
        assert!(plist.contains("<true/>"));

        let mut bad = spec.clone();
        bad.executable = PathBuf::from("relative/sesame");
        assert!(render_xdg_desktop_entry(&bad).is_err());

        let mut bad_nl = spec.clone();
        bad_nl.name = "Sesame\nExec=evil".into();
        assert!(render_xdg_desktop_entry(&bad_nl).is_err());

        let mut bad_edge_ctrl = spec.clone();
        bad_edge_ctrl.name = "\nSesame\t".into();
        assert!(render_xdg_desktop_entry(&bad_edge_ctrl).is_err());

        let mut bad_arg = spec;
        bad_arg.args.push("ok\0bad".into());
        assert!(render_macos_launch_agent(&bad_arg).is_err());
    }

    #[test]
    fn windows_run_value_quotes_paths_escapes_args_and_rejects_device_paths() {
        let spec = AutostartSpec {
            app_id: "app.usesesame.desktop".into(),
            name: "Sesame".into(),
            executable: PathBuf::from(r"C:\Program Files\Sesame\sesame.exe"),
            args: vec![MINIMIZED_LAUNCH_ARG.into(), r#"arg "with" quotes\"#.into()],
        };
        assert_eq!(
            render_windows_run_value(&spec).unwrap(),
            r#""C:\Program Files\Sesame\sesame.exe" "--minimized" "arg \"with\" quotes\\""#
        );

        for bad_exe in [
            "relative\\sesame.exe",
            "/usr/bin/sesame",
            r"\\.\PhysicalDrive0",
            r"\\?/C:\Program Files\Sesame\sesame.exe",
            r"\\server\share",
            r#"C:\Program Files\Sesame\bad"quote.exe"#,
            r"C:\Program Files\Sesame\",
        ] {
            let mut bad = spec.clone();
            bad.executable = PathBuf::from(bad_exe);
            assert!(
                render_windows_run_value(&bad).is_err(),
                "expected rejection for {bad_exe:?}"
            );
        }
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_registry_autostart_round_trips_temporary_hkcu_key() {
        use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RegDeleteKeyW};

        let subkey = format!(r"Software\LatticeAutostartTest_{}", std::process::id());
        let mgr = Autostart::in_windows_registry_subkey(subkey.clone());
        let spec = AutostartSpec {
            app_id: "dev.sesame.test".into(),
            name: "Sesame Test".into(),
            executable: PathBuf::from(r"C:\Program Files\Sesame\sesame.exe"),
            args: vec![MINIMIZED_LAUNCH_ARG.into()],
        };

        assert!(!mgr.is_enabled(&spec.app_id).unwrap());
        let location = mgr.enable(&spec).unwrap();
        assert!(location.to_string_lossy().contains(&spec.app_id));
        assert!(mgr.is_enabled(&spec.app_id).unwrap());
        mgr.disable(&spec.app_id).unwrap();
        assert!(!mgr.is_enabled(&spec.app_id).unwrap());
        mgr.disable(&spec.app_id).unwrap();

        let subkey_w = wide_null(&subkey);
        unsafe {
            RegDeleteKeyW(HKEY_CURRENT_USER, subkey_w.as_ptr());
        }
    }

    #[cfg(unix)]
    #[test]
    fn autostart_enables_disables_with_private_mode_and_refuses_symlinks() {
        use std::os::unix::fs::{PermissionsExt, symlink};

        let dir = std::env::temp_dir().join(format!(
            "lattice-autostart-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let manager = Autostart::in_dir(dir.clone());
        let spec = AutostartSpec {
            app_id: "dev.sesame.test".into(),
            name: "Sesame Test".into(),
            executable: PathBuf::from("/usr/bin/sesame"),
            args: vec![MINIMIZED_LAUNCH_ARG.into()],
        };
        assert!(!manager.is_enabled(&spec.app_id).unwrap());
        let written = manager.enable(&spec).unwrap();
        assert!(manager.is_enabled(&spec.app_id).unwrap());
        let mode = std::fs::symlink_metadata(&written)
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
        manager.disable(&spec.app_id).unwrap();
        assert!(!manager.is_enabled(&spec.app_id).unwrap());

        symlink("/tmp/does-not-matter", &written).unwrap();
        assert!(manager.is_enabled(&spec.app_id).is_err());
        assert!(manager.enable(&spec).is_err());
        assert!(manager.disable(&spec.app_id).is_err());
        let _ = std::fs::remove_file(&written);

        let link_dir = dir.join("symdir");
        symlink("/tmp", &link_dir).unwrap();
        let sym_mgr = Autostart::in_dir(link_dir.clone());
        assert!(sym_mgr.is_enabled(&spec.app_id).is_err());
        assert!(sym_mgr.disable(&spec.app_id).is_err());
        let _ = std::fs::remove_file(&link_dir);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
