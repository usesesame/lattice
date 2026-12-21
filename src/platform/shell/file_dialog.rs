use super::ShellError;
use std::path::PathBuf;

const MAX_TITLE_BYTES: usize = 200;
const MAX_FILENAME_BYTES: usize = 255;
const MAX_EXTENSION_BYTES: usize = 16;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileFilter {
    pub name: String,
    pub extensions: Vec<String>,
}

impl FileFilter {
    pub fn new(name: impl Into<String>, extensions: &[&str]) -> Self {
        Self {
            name: name.into(),
            extensions: extensions.iter().map(|s| (*s).to_owned()).collect(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenFileRequest {
    pub title: String,
    pub filters: Vec<FileFilter>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveFileRequest {
    pub title: String,
    pub suggested_name: Option<String>,
    pub filters: Vec<FileFilter>,
}

fn validate_title(title: &str) -> Result<(), ShellError> {
    if title.len() > MAX_TITLE_BYTES
        || title.trim().is_empty()
        || title.chars().any(|c| c.is_control())
    {
        return Err(ShellError::InvalidInput(
            "dialog title must be 1 to 200 printable characters",
        ));
    }
    Ok(())
}

pub fn validate_suggested_name(name: &str) -> Result<&str, ShellError> {
    if name.is_empty() || name.len() > MAX_FILENAME_BYTES || name != name.trim() {
        return Err(ShellError::InvalidInput(
            "suggested file name must be 1 to 255 trimmed bytes",
        ));
    }
    if name == "."
        || name == ".."
        || name.contains("..")
        || name.contains('/')
        || name.contains('\\')
        || name
            .chars()
            .any(|c| c.is_control() || matches!(c, ':' | '<' | '>' | '"' | '|' | '?' | '*'))
    {
        return Err(ShellError::Rejected(
            "suggested file name contains forbidden path or control characters",
        ));
    }
    Ok(name)
}

pub fn validate_filter(filter: &FileFilter) -> Result<(), ShellError> {
    validate_title(&filter.name)?;
    if filter.extensions.is_empty() {
        return Err(ShellError::InvalidInput(
            "file filter must list at least one extension",
        ));
    }
    for ext in &filter.extensions {
        if ext.is_empty()
            || ext.len() > MAX_EXTENSION_BYTES
            || !ext
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        {
            return Err(ShellError::InvalidInput(
                "file filter extension must be 1 to 16 ASCII alphanumeric, '-', or '_' bytes",
            ));
        }
    }
    Ok(())
}

pub fn validate_open_request(req: &OpenFileRequest) -> Result<(), ShellError> {
    validate_title(&req.title)?;
    for filter in &req.filters {
        validate_filter(filter)?;
    }
    Ok(())
}

pub fn validate_save_request(req: &SaveFileRequest) -> Result<(), ShellError> {
    validate_title(&req.title)?;
    if let Some(name) = req.suggested_name.as_deref() {
        validate_suggested_name(name)?;
    }
    for filter in &req.filters {
        validate_filter(filter)?;
    }
    Ok(())
}

pub fn decode_file_uri(uri: &str) -> Result<PathBuf, ShellError> {
    let Some(rest) = uri.strip_prefix("file://") else {
        return Err(ShellError::Rejected("expected a file:// URI"));
    };
    let encoded_path = if let Some(after_localhost) = rest.strip_prefix("localhost/") {
        format!("/{after_localhost}")
    } else if rest.starts_with('/') {
        rest.to_owned()
    } else {
        return Err(ShellError::Rejected(
            "file URI must point to a local absolute path",
        ));
    };
    if encoded_path.contains('?') || encoded_path.contains('#') {
        return Err(ShellError::Rejected(
            "file URI must not contain query or fragment components",
        ));
    }
    let bytes = encoded_path.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return Err(ShellError::InvalidInput(
                    "truncated percent-escape in file URI",
                ));
            }
            let hi = hex_nibble(bytes[i + 1])?;
            let lo = hex_nibble(bytes[i + 2])?;
            let val = (hi << 4) | lo;
            if val == 0 {
                return Err(ShellError::Rejected("file URI contains NUL byte"));
            }
            decoded.push(val);
            i += 3;
        } else {
            if bytes[i] == 0 {
                return Err(ShellError::Rejected("file URI contains NUL byte"));
            }
            decoded.push(bytes[i]);
            i += 1;
        }
    }
    let path_str = String::from_utf8(decoded)
        .map_err(|_| ShellError::InvalidInput("file URI is not valid UTF-8"))?;
    if !path_str.starts_with('/') {
        return Err(ShellError::Rejected("decoded file path is not absolute"));
    }
    Ok(PathBuf::from(path_str))
}

fn hex_nibble(b: u8) -> Result<u8, ShellError> {
    match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'a'..=b'f' => Ok(b - b'a' + 10),
        b'A'..=b'F' => Ok(b - b'A' + 10),
        _ => Err(ShellError::InvalidInput("invalid hex digit in file URI")),
    }
}

pub fn build_win32_filter_utf16(filters: &[FileFilter]) -> Result<Vec<u16>, ShellError> {
    if filters.is_empty() {
        return Ok(Vec::new());
    }
    let mut encoded = Vec::new();
    for filter in filters {
        validate_filter(filter)?;
        let pattern = filter
            .extensions
            .iter()
            .map(|ext| format!("*.{ext}"))
            .collect::<Vec<_>>()
            .join(";");
        let display = format!("{} ({})", filter.name, pattern.replace(';', "; "));
        encoded.extend(display.encode_utf16());
        encoded.push(0);
        encoded.extend(pattern.encode_utf16());
        encoded.push(0);
    }
    encoded.push(0);
    Ok(encoded)
}

fn is_windows_absolute_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    if bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/')
    {
        return true;
    }
    if let Some(rest) = path.strip_prefix("\\\\") {
        let mut parts = rest.split(['\\', '/']);
        if let (Some(server), Some(share)) = (parts.next(), parts.next()) {
            return !server.is_empty()
                && !matches!(server, "." | ".." | "?")
                && !share.is_empty()
                && !matches!(share, "." | "..");
        }
    }
    false
}

pub fn decode_win32_dialog_path(buffer: &[u16]) -> Result<PathBuf, ShellError> {
    let Some(end) = buffer.iter().position(|&unit| unit == 0) else {
        return Err(ShellError::InvalidInput(
            "Windows file dialog buffer is not NUL-terminated",
        ));
    };
    let path = String::from_utf16(&buffer[..end])
        .map_err(|_| ShellError::InvalidInput("Windows file dialog returned invalid UTF-16"))?;
    if path.is_empty() || path.chars().any(|c| c.is_control()) {
        return Err(ShellError::Rejected(
            "Windows file dialog returned an empty or control-character path",
        ));
    }
    if !is_windows_absolute_path(&path) {
        return Err(ShellError::Rejected(
            "Windows file dialog returned a non-absolute or device path",
        ));
    }
    Ok(PathBuf::from(path))
}

pub fn validate_posix_dialog_path(path: &str) -> Result<PathBuf, ShellError> {
    if path.is_empty() || !path.starts_with('/') || path.chars().any(|c| c.is_control()) {
        return Err(ShellError::Rejected(
            "file dialog returned an invalid POSIX path",
        ));
    }
    Ok(PathBuf::from(path))
}

pub fn collect_allowed_extensions(filters: &[FileFilter]) -> Result<Vec<String>, ShellError> {
    let mut allowed = Vec::new();
    for filter in filters {
        validate_filter(filter)?;
        for ext in &filter.extensions {
            if !allowed
                .iter()
                .any(|existing: &String| existing.eq_ignore_ascii_case(ext))
            {
                allowed.push(ext.clone());
            }
        }
    }
    Ok(allowed)
}

pub fn open_file(req: &OpenFileRequest) -> Result<Option<PathBuf>, ShellError> {
    validate_open_request(req)?;
    open_file_platform(req)
}

pub fn save_file(req: &SaveFileRequest) -> Result<Option<PathBuf>, ShellError> {
    validate_save_request(req)?;
    save_file_platform(req)
}

#[cfg(target_os = "linux")]
fn open_file_platform(req: &OpenFileRequest) -> Result<Option<PathBuf>, ShellError> {
    portal_file_dialog("OpenFile", &req.title, None, &req.filters)
}

#[cfg(target_os = "linux")]
fn save_file_platform(req: &SaveFileRequest) -> Result<Option<PathBuf>, ShellError> {
    portal_file_dialog(
        "SaveFile",
        &req.title,
        req.suggested_name.as_deref(),
        &req.filters,
    )
}

#[cfg(target_os = "linux")]
fn portal_file_dialog(
    method: &str,
    title: &str,
    suggested_name: Option<&str>,
    filters: &[FileFilter],
) -> Result<Option<PathBuf>, ShellError> {
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicU64, Ordering};
    use zbus::blocking::{Connection, MessageIterator};
    use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

    static SEQ: AtomicU64 = AtomicU64::new(1);

    let conn = Connection::session()
        .map_err(|e| ShellError::Unavailable(format!("session D-Bus unavailable: {e}")))?;
    let sender = conn
        .unique_name()
        .ok_or_else(|| ShellError::Unavailable("missing D-Bus unique name".into()))?
        .as_str()
        .trim_start_matches(':')
        .replace('.', "_");
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let token = format!("lattice_file_{}_{}", std::process::id(), seq);
    let expected_path = format!("/org/freedesktop/portal/desktop/request/{sender}/{token}");

    let messages = MessageIterator::from(&conn);
    conn.call_method(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        Some("org.freedesktop.DBus"),
        "AddMatch",
        &(format!(
            "type='signal',interface='org.freedesktop.portal.Request',member='Response',path='{expected_path}'"
        ),),
    )
    .map_err(|e| ShellError::Unavailable(format!("could not subscribe to portal response: {e}")))?;

    let mut options: HashMap<String, OwnedValue> = HashMap::new();
    options.insert(
        "handle_token".into(),
        OwnedValue::try_from(Value::from(token.as_str()))
            .map_err(|e| ShellError::Io(e.to_string()))?,
    );
    options.insert("modal".into(), OwnedValue::from(true));
    if let Some(name) = suggested_name {
        options.insert(
            "current_name".into(),
            OwnedValue::try_from(Value::from(name)).map_err(|e| ShellError::Io(e.to_string()))?,
        );
    }
    if !filters.is_empty() {
        let portal_filters: Vec<(String, Vec<(u32, String)>)> = filters
            .iter()
            .map(|f| {
                let patterns = f
                    .extensions
                    .iter()
                    .map(|ext| (0u32, format!("*.{ext}")))
                    .collect();
                (f.name.clone(), patterns)
            })
            .collect();
        let val = OwnedValue::try_from(Value::from(portal_filters))
            .map_err(|e| ShellError::Io(e.to_string()))?;
        options.insert("filters".into(), val);
    }

    let handle: OwnedObjectPath = conn
        .call_method(
            Some("org.freedesktop.portal.Desktop"),
            "/org/freedesktop/portal/desktop",
            Some("org.freedesktop.portal.FileChooser"),
            method,
            &("", title, options),
        )
        .map_err(|e| ShellError::Unavailable(format!("FileChooser portal unavailable: {e}")))?
        .body()
        .deserialize()
        .map_err(|e| ShellError::Io(format!("invalid portal request handle: {e}")))?;

    let target_path = handle.as_str();
    for msg in messages {
        let msg = msg.map_err(|e| ShellError::Io(format!("portal stream error: {e}")))?;
        let header = msg.header();
        if header.message_type() != zbus::message::Type::Signal {
            continue;
        }
        if header.path().map(|p| p.as_str()) != Some(target_path)
            || header.interface().map(|i| i.as_str()) != Some("org.freedesktop.portal.Request")
            || header.member().map(|m| m.as_str()) != Some("Response")
        {
            continue;
        }
        let (code, results): (u32, HashMap<String, OwnedValue>) = msg
            .body()
            .deserialize()
            .map_err(|e| ShellError::Io(format!("invalid portal response payload: {e}")))?;
        if code != 0 {
            return Ok(None);
        }
        let Some(uris_val) = results.get("uris") else {
            return Ok(None);
        };
        let uris: Vec<String> = Vec::<String>::try_from(
            uris_val
                .try_clone()
                .map_err(|e| ShellError::Io(format!("failed to read portal URIs: {e}")))?,
        )
        .map_err(|e| ShellError::Io(format!("invalid portal URI list: {e}")))?;
        let Some(first) = uris.first() else {
            return Ok(None);
        };
        return decode_file_uri(first).map(Some);
    }
    Ok(None)
}

#[cfg(target_os = "windows")]
fn open_file_platform(req: &OpenFileRequest) -> Result<Option<PathBuf>, ShellError> {
    run_win32_file_dialog(&req.title, None, &req.filters, false)
}

#[cfg(target_os = "windows")]
fn save_file_platform(req: &SaveFileRequest) -> Result<Option<PathBuf>, ShellError> {
    run_win32_file_dialog(
        &req.title,
        req.suggested_name.as_deref(),
        &req.filters,
        true,
    )
}

#[cfg(target_os = "windows")]
fn run_win32_file_dialog(
    title: &str,
    suggested_name: Option<&str>,
    filters: &[FileFilter],
    is_save: bool,
) -> Result<Option<PathBuf>, ShellError> {
    use windows_sys::Win32::UI::Controls::Dialogs::{
        CommDlgExtendedError, GetOpenFileNameW, GetSaveFileNameW, OFN_DONTADDTORECENT,
        OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_HIDEREADONLY, OFN_NOCHANGEDIR, OFN_OVERWRITEPROMPT,
        OFN_PATHMUSTEXIST, OPENFILENAMEW,
    };

    const MAX_WIDE_PATH: usize = 32_768;

    let mut file_buf = vec![0u16; MAX_WIDE_PATH];
    if let Some(name) = suggested_name {
        let encoded: Vec<u16> = name.encode_utf16().collect();
        if encoded.len() >= file_buf.len() {
            return Err(ShellError::InvalidInput("suggested file name is too long"));
        }
        file_buf[..encoded.len()].copy_from_slice(&encoded);
    }

    let mut title_buf: Vec<u16> = title.encode_utf16().collect();
    title_buf.push(0);

    let filter_buf = build_win32_filter_utf16(filters)?;
    let default_ext = if is_save {
        filters
            .first()
            .and_then(|f| f.extensions.first())
            .map(|ext| {
                let mut wide: Vec<u16> = ext.encode_utf16().collect();
                wide.push(0);
                wide
            })
    } else {
        None
    };

    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        lpstrFile: file_buf.as_mut_ptr(),
        nMaxFile: file_buf.len() as u32,
        lpstrTitle: title_buf.as_ptr(),
        lpstrFilter: if filter_buf.is_empty() {
            std::ptr::null()
        } else {
            filter_buf.as_ptr()
        },
        nFilterIndex: if filter_buf.is_empty() { 0 } else { 1 },
        lpstrDefExt: default_ext
            .as_ref()
            .map_or(std::ptr::null(), |ext| ext.as_ptr()),
        Flags: OFN_EXPLORER
            | OFN_NOCHANGEDIR
            | OFN_HIDEREADONLY
            | OFN_DONTADDTORECENT
            | OFN_PATHMUSTEXIST
            | if is_save {
                OFN_OVERWRITEPROMPT
            } else {
                OFN_FILEMUSTEXIST
            },
        ..Default::default()
    };

    let accepted = unsafe {
        if is_save {
            GetSaveFileNameW(&mut ofn)
        } else {
            GetOpenFileNameW(&mut ofn)
        }
    };
    if accepted == 0 {
        let code = unsafe { CommDlgExtendedError() };
        if code == 0 {
            return Ok(None);
        }
        return Err(ShellError::Io(format!(
            "Windows file dialog failed with code 0x{code:04x}"
        )));
    }
    decode_win32_dialog_path(&file_buf).map(Some)
}

#[cfg(target_os = "macos")]
fn open_file_platform(req: &OpenFileRequest) -> Result<Option<PathBuf>, ShellError> {
    use objc2::exception::catch;
    use objc2::rc::autoreleasepool;
    use objc2_app_kit::{NSModalResponseOK, NSOpenPanel};
    use objc2_foundation::{MainThreadMarker, NSString};
    use std::panic::AssertUnwindSafe;

    let Some(mtm) = MainThreadMarker::new() else {
        return Err(ShellError::Unavailable(
            "macOS file dialogs must run on the main thread".into(),
        ));
    };
    let extensions = collect_allowed_extensions(&req.filters)?;
    autoreleasepool(|_| {
        unsafe {
            catch(AssertUnwindSafe(|| {
                let panel = NSOpenPanel::openPanel(mtm);
                let title = NSString::from_str(&req.title);
                panel.setTitle(Some(&title));
                panel.setCanChooseFiles(true);
                panel.setCanChooseDirectories(false);
                panel.setAllowsMultipleSelection(false);
                apply_macos_allowed_extensions(&panel, &extensions);
                if panel.runModal() != NSModalResponseOK {
                    return Ok(None);
                }
                extract_macos_panel_path(&panel)
            }))
        }
        .map_err(|_| ShellError::Io("macOS open panel threw an Objective-C exception".into()))?
    })
}

#[cfg(target_os = "macos")]
fn save_file_platform(req: &SaveFileRequest) -> Result<Option<PathBuf>, ShellError> {
    use objc2::exception::catch;
    use objc2::rc::autoreleasepool;
    use objc2_app_kit::{NSModalResponseOK, NSSavePanel};
    use objc2_foundation::{MainThreadMarker, NSString};
    use std::panic::AssertUnwindSafe;

    let Some(mtm) = MainThreadMarker::new() else {
        return Err(ShellError::Unavailable(
            "macOS file dialogs must run on the main thread".into(),
        ));
    };
    let extensions = collect_allowed_extensions(&req.filters)?;
    autoreleasepool(|_| {
        unsafe {
            catch(AssertUnwindSafe(|| {
                let panel = NSSavePanel::savePanel(mtm);
                let title = NSString::from_str(&req.title);
                panel.setTitle(Some(&title));
                panel.setCanCreateDirectories(true);
                if let Some(name) = req.suggested_name.as_deref() {
                    let suggested = NSString::from_str(name);
                    panel.setNameFieldStringValue(&suggested);
                }
                apply_macos_allowed_extensions(&panel, &extensions);
                if panel.runModal() != NSModalResponseOK {
                    return Ok(None);
                }
                extract_macos_panel_path(&panel)
            }))
        }
        .map_err(|_| ShellError::Io("macOS save panel threw an Objective-C exception".into()))?
    })
}

#[cfg(target_os = "macos")]
fn apply_macos_allowed_extensions(panel: &objc2_app_kit::NSSavePanel, extensions: &[String]) {
    use objc2::rc::Retained;
    use objc2_foundation::{NSArray, NSString};

    if extensions.is_empty() {
        return;
    }
    let items: Vec<Retained<NSString>> = extensions
        .iter()
        .map(|ext| NSString::from_str(ext))
        .collect();
    let array = NSArray::from_vec(items);
    #[allow(deprecated)]
    unsafe {
        panel.setAllowedFileTypes(Some(&array));
        panel.setAllowsOtherFileTypes(false);
    }
}

#[cfg(target_os = "macos")]
fn extract_macos_panel_path(
    panel: &objc2_app_kit::NSSavePanel,
) -> Result<Option<PathBuf>, ShellError> {
    let Some(url) = (unsafe { panel.URL() }) else {
        return Ok(None);
    };
    if !unsafe { url.isFileURL() } {
        return Err(ShellError::Rejected(
            "macOS file dialog returned a non-file URL",
        ));
    }
    let Some(path) = (unsafe { url.path() }) else {
        return Err(ShellError::InvalidInput(
            "macOS file dialog URL has no path",
        ));
    };
    validate_posix_dialog_path(&path.to_string()).map(Some)
}

#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
fn open_file_platform(_req: &OpenFileRequest) -> Result<Option<PathBuf>, ShellError> {
    Err(ShellError::Unavailable(
        "native file dialogs are unsupported on this platform".into(),
    ))
}

#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
fn save_file_platform(_req: &SaveFileRequest) -> Result<Option<PathBuf>, ShellError> {
    Err(ShellError::Unavailable(
        "native file dialogs are unsupported on this platform".into(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_and_suggested_name_validation_rejects_traversal_and_wildcards() {
        let good_save = SaveFileRequest {
            title: "Save encrypted backup".into(),
            suggested_name: Some("sesame-backup-2026-12-20.sesame".into()),
            filters: vec![FileFilter::new("Sesame backup", &["sesame"])],
        };
        assert!(validate_save_request(&good_save).is_ok());

        for bad_name in [
            "",
            " leading.txt",
            "trailing.txt ",
            ".",
            "..",
            "../evil.sesame",
            "dir/file.sesame",
            "dir\\file.sesame",
            "C:evil.sesame",
            "backup.sesame:stream",
            "bad<name>.txt",
            "bad\"quote.txt",
            "bad|pipe.txt",
            "bad?mark.txt",
            "bad*star.txt",
            "bad\0name.txt",
            "bad\nname.txt",
            &"a".repeat(256),
        ] {
            assert!(
                validate_suggested_name(bad_name).is_err(),
                "expected rejection for {bad_name:?}"
            );
        }

        for bad_ext in ["", ".csv", "*.csv", "csv/txt", "a b", &"x".repeat(17)] {
            let f = FileFilter::new("Bad", &[bad_ext]);
            assert!(
                validate_filter(&f).is_err(),
                "expected filter rejection for {bad_ext:?}"
            );
        }

        let empty_title = OpenFileRequest {
            title: "   ".into(),
            filters: vec![],
        };
        assert!(validate_open_request(&empty_title).is_err());

        for bad_title in ["\nOpen\n", "\r\nSave", "Pick\tfile"] {
            let req = OpenFileRequest {
                title: bad_title.into(),
                filters: vec![],
            };
            assert!(validate_open_request(&req).is_err());
            let f = FileFilter::new(bad_title, &["csv"]);
            assert!(validate_filter(&f).is_err());
        }
    }

    #[test]
    fn file_uri_decoding_handles_utf8_and_rejects_hostile_uris() {
        assert_eq!(
            decode_file_uri("file:///tmp/my%20backup%20%E2%9C%93.sesame").unwrap(),
            PathBuf::from("/tmp/my backup \u{2713}.sesame")
        );
        assert_eq!(
            decode_file_uri("file://localhost/home/user/vault.csv").unwrap(),
            PathBuf::from("/home/user/vault.csv")
        );

        for bad in [
            "https://example.test/file.csv",
            "file://remote-host/share/file.csv",
            "file://relative/path.csv",
            "file:///tmp/bad%00nul.csv",
            "file:///tmp/bad%ZZescape.csv",
            "file:///tmp/truncated%2",
            "file:///tmp/invalid%FFutf8.csv",
            "file:///tmp/file.csv?query=1",
            "file:///tmp/file.csv#frag",
        ] {
            assert!(
                decode_file_uri(bad).is_err(),
                "expected rejection for {bad:?}"
            );
        }
    }

    #[test]
    fn win32_filter_encoding_and_path_decoding_enforce_boundaries() {
        assert!(build_win32_filter_utf16(&[]).unwrap().is_empty());

        let encoded = build_win32_filter_utf16(&[
            FileFilter::new("Sesame backup", &["sesame"]),
            FileFilter::new("Import files", &["csv", "json"]),
        ])
        .unwrap();
        let expected: Vec<u16> =
            "Sesame backup (*.sesame)\0*.sesame\0Import files (*.csv; *.json)\0*.csv;*.json\0\0"
                .encode_utf16()
                .collect();
        assert_eq!(encoded, expected);

        assert!(build_win32_filter_utf16(&[FileFilter::new("Bad", &["*.csv"])]).is_err());

        let mut drive_buf: Vec<u16> = r"C:\Users\Alice\vault.sesame".encode_utf16().collect();
        drive_buf.extend([0, b'X' as u16, b'Y' as u16]);
        assert_eq!(
            decode_win32_dialog_path(&drive_buf).unwrap(),
            PathBuf::from(r"C:\Users\Alice\vault.sesame")
        );

        let mut unc_buf: Vec<u16> = r"\\nas\backups\vault.sesame".encode_utf16().collect();
        unc_buf.push(0);
        assert_eq!(
            decode_win32_dialog_path(&unc_buf).unwrap(),
            PathBuf::from(r"\\nas\backups\vault.sesame")
        );

        for bad in [
            "",
            "relative.sesame",
            r"\rooted-without-drive.sesame",
            r"C:relative.sesame",
            r"\\.\PhysicalDrive0",
            r"\\./PhysicalDrive0\x",
            r"\\?\C:\vault.sesame",
            r"\\?/C:\vault.sesame",
            r"\\?/UNC\server\share",
            r"\\server\.",
            r"\\server\..",
            r"\\server-only",
            "C:\\Users\\bad\nname.sesame",
        ] {
            let mut wide: Vec<u16> = bad.encode_utf16().collect();
            wide.push(0);
            assert!(
                decode_win32_dialog_path(&wide).is_err(),
                "expected Win32 path rejection for {bad:?}"
            );
        }

        let unterminated: Vec<u16> = r"C:\Users\Alice\vault.sesame".encode_utf16().collect();
        assert!(decode_win32_dialog_path(&unterminated).is_err());

        let unpaired_surrogate = [b'C' as u16, b':' as u16, b'\\' as u16, 0xD800, 0];
        assert!(decode_win32_dialog_path(&unpaired_surrogate).is_err());
    }

    #[test]
    fn posix_path_validation_and_extension_dedup_reject_invalid_inputs() {
        assert_eq!(
            validate_posix_dialog_path("/Users/alice/vault.sesame").unwrap(),
            PathBuf::from("/Users/alice/vault.sesame")
        );
        for bad in [
            "",
            "relative/path.csv",
            "/tmp/bad\npath.csv",
            "/tmp/bad\tpath",
        ] {
            assert!(
                validate_posix_dialog_path(bad).is_err(),
                "expected POSIX path rejection for {bad:?}"
            );
        }

        let exts = collect_allowed_extensions(&[
            FileFilter::new("Exports", &["csv", "JSON"]),
            FileFilter::new("More", &["json", "sesame"]),
        ])
        .unwrap();
        assert_eq!(exts, vec!["csv", "JSON", "sesame"]);
        assert!(collect_allowed_extensions(&[FileFilter::new("Empty", &[])]).is_err());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_file_dialogs_fail_closed_off_main_thread() {
        let open_res = std::thread::spawn(|| {
            open_file(&OpenFileRequest {
                title: "Open fictional backup".into(),
                filters: vec![FileFilter::new("Sesame backup", &["sesame"])],
            })
        })
        .join()
        .unwrap();
        assert!(matches!(open_res, Err(ShellError::Unavailable(_))));

        let save_res = std::thread::spawn(|| {
            save_file(&SaveFileRequest {
                title: "Save fictional backup".into(),
                suggested_name: Some("fictional.sesame".into()),
                filters: vec![FileFilter::new("Sesame backup", &["sesame"])],
            })
        })
        .join()
        .unwrap();
        assert!(matches!(save_res, Err(ShellError::Unavailable(_))));
    }
}
