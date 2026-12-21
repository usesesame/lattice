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
        || name.chars().any(|c| c.is_control())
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
    let path = PathBuf::from(path_str);
    if !path.is_absolute() {
        return Err(ShellError::Rejected("decoded file path is not absolute"));
    }
    Ok(path)
}

fn hex_nibble(b: u8) -> Result<u8, ShellError> {
    match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'a'..=b'f' => Ok(b - b'a' + 10),
        b'A'..=b'F' => Ok(b - b'A' + 10),
        _ => Err(ShellError::InvalidInput("invalid hex digit in file URI")),
    }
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
fn open_file_platform(_req: &OpenFileRequest) -> Result<Option<PathBuf>, ShellError> {
    Err(ShellError::Unavailable(
        "Windows native file dialogs require enabling Win32_UI_Controls_Dialogs".into(),
    ))
}

#[cfg(target_os = "windows")]
fn save_file_platform(_req: &SaveFileRequest) -> Result<Option<PathBuf>, ShellError> {
    Err(ShellError::Unavailable(
        "Windows native file dialogs require enabling Win32_UI_Controls_Dialogs".into(),
    ))
}

#[cfg(target_os = "macos")]
fn open_file_platform(_req: &OpenFileRequest) -> Result<Option<PathBuf>, ShellError> {
    Err(ShellError::Unavailable(
        "macOS native file dialogs require enabling NSOpenPanel in objc2-app-kit".into(),
    ))
}

#[cfg(target_os = "macos")]
fn save_file_platform(_req: &SaveFileRequest) -> Result<Option<PathBuf>, ShellError> {
    Err(ShellError::Unavailable(
        "macOS native file dialogs require enabling NSSavePanel in objc2-app-kit".into(),
    ))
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
}
