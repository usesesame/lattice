#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

#[cfg(target_os = "windows")]
#[path = "shared/launch.rs"]
mod launch;

#[cfg(any(test, target_os = "windows"))]
fn options(
    executable: &std::path::Path,
    mut args: impl Iterator<Item = std::ffi::OsString>,
) -> Result<(std::path::PathBuf, bool), String> {
    let watch = match args.next() {
        None => true,
        Some(arg) if arg == "--demo" && args.next().is_none() => false,
        _ => return Err("Open Sesame Preview directly or use the demo shortcut.".into()),
    };
    let folder = executable
        .parent()
        .filter(|p| p.is_absolute())
        .ok_or("Could not locate Sesame Preview. Extract the full ZIP and try again.")?;
    Ok((folder.join("assets"), watch))
}

#[cfg(target_os = "windows")]
fn start() -> Result<(), String> {
    let executable =
        std::env::current_exe().map_err(|e| format!("Could not find Sesame Preview. {e}"))?;
    let (assets, watch) = options(&executable, std::env::args_os().skip(1))?;
    launch::run(
        &assets,
        Some("system"),
        Some("long-grid"),
        (1000, 760),
        None,
        watch,
    )
}

#[cfg(target_os = "windows")]
fn main() -> std::process::ExitCode {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
    if let Err(error) = start() {
        let detail = if error.starts_with("Session monitoring unavailable") {
            "The preview stayed closed because it could not watch Windows lock and sleep events."
        } else if error.starts_with("could not read") {
            "Extract the full ZIP and keep the assets folder beside Sesame Preview."
        } else {
            "Sesame Preview stopped."
        };
        let text: Vec<u16> = format!("{detail}\n\n{error}")
            .encode_utf16()
            .chain([0])
            .collect();
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                text.as_ptr(),
                windows_sys::core::w!("Sesame Preview could not start"),
                MB_OK | MB_ICONERROR,
            );
        }
        return std::process::ExitCode::FAILURE;
    }
    std::process::ExitCode::SUCCESS
}

#[cfg(not(target_os = "windows"))]
fn main() {
    eprintln!("Use the sesame_preview example on this platform.");
    std::process::exit(1);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_explicit_demo_can_skip_windows_monitoring() {
        let exe = std::env::current_dir()
            .unwrap()
            .join("Demo folder/Sesame Preview.exe");
        let (assets, watch) = options(&exe, std::iter::empty()).unwrap();
        assert_eq!(assets, exe.with_file_name("assets"));
        assert!(watch);
        let demo = std::ffi::OsString::from("--demo");
        assert!(!options(&exe, [demo.clone()].into_iter()).unwrap().1);
        assert!(options(&exe, [demo.clone(), demo].into_iter()).is_err());
        assert!(options(&exe, ["demo".into()].into_iter()).is_err());
        assert!(options(std::path::Path::new("relative.exe"), std::iter::empty()).is_err());
    }
}
