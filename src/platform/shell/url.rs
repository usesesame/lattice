use super::ShellError;

const MAX_EXTERNAL_URL_BYTES: usize = 2048;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UrlPolicy {
    Web,
    HttpsOnly,
}

pub fn validate_external_url(raw: &str, policy: UrlPolicy) -> Result<String, ShellError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_EXTERNAL_URL_BYTES {
        return Err(ShellError::InvalidInput(
            "URL must be between 1 and 2048 bytes",
        ));
    }
    if trimmed
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
    {
        return Err(ShellError::Rejected(
            "URL contains forbidden control, whitespace, or backslash characters",
        ));
    }
    let Some(sep) = trimmed.find("://") else {
        return Err(ShellError::Rejected(
            "URL must include an explicit http or https scheme",
        ));
    };
    let scheme_raw = &trimmed[..sep];
    let scheme = if scheme_raw.eq_ignore_ascii_case("https") {
        "https"
    } else if scheme_raw.eq_ignore_ascii_case("http") {
        if policy == UrlPolicy::HttpsOnly {
            return Err(ShellError::Rejected("only HTTPS URLs are allowed"));
        }
        "http"
    } else {
        return Err(ShellError::Rejected(
            "only credential-free HTTP or HTTPS URLs are allowed",
        ));
    };
    let rest = &trimmed[sep + 3..];
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let tail = &rest[authority_end..];
    if authority.is_empty() {
        return Err(ShellError::InvalidInput("URL must contain a host"));
    }
    if authority.contains('@') {
        return Err(ShellError::Rejected(
            "URL must not contain embedded credentials",
        ));
    }
    validate_authority(authority)?;
    Ok(format!("{scheme}://{authority}{tail}"))
}

fn validate_authority(authority: &str) -> Result<(), ShellError> {
    if let Some(after_open) = authority.strip_prefix('[') {
        let Some(close) = after_open.find(']') else {
            return Err(ShellError::InvalidInput("unclosed IPv6 literal in URL"));
        };
        let addr = &after_open[..close];
        if addr.is_empty()
            || !addr
                .bytes()
                .all(|b| b.is_ascii_hexdigit() || matches!(b, b':' | b'.'))
        {
            return Err(ShellError::InvalidInput("invalid IPv6 host in URL"));
        }
        let port_part = &after_open[close + 1..];
        if let Some(port) = port_part.strip_prefix(':') {
            validate_port(port)?;
        } else if !port_part.is_empty() {
            return Err(ShellError::InvalidInput(
                "invalid characters after IPv6 host",
            ));
        }
        return Ok(());
    }
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) => (h, Some(p)),
        None => (authority, None),
    };
    if host.is_empty() || host.starts_with('.') || host.ends_with('.') || host.contains("..") {
        return Err(ShellError::InvalidInput("URL host is invalid"));
    }
    if !host
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
    {
        return Err(ShellError::InvalidInput("URL host contains invalid bytes"));
    }
    if let Some(port) = port {
        validate_port(port)?;
    }
    Ok(())
}

fn validate_port(port: &str) -> Result<(), ShellError> {
    if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
        return Err(ShellError::InvalidInput("URL port must be numeric"));
    }
    let parsed: u16 = port
        .parse()
        .map_err(|_| ShellError::InvalidInput("URL port out of range"))?;
    if parsed == 0 {
        return Err(ShellError::InvalidInput("URL port must be non-zero"));
    }
    Ok(())
}

pub fn strip_query_and_fragment(validated_url: &str) -> String {
    let end = validated_url
        .find(['?', '#'])
        .unwrap_or(validated_url.len());
    validated_url[..end].to_owned()
}

pub fn open_external_url(raw: &str, policy: UrlPolicy) -> Result<(), ShellError> {
    let validated = validate_external_url(raw, policy)?;
    launch_validated_url(&validated)
}

#[cfg(target_os = "linux")]
fn launch_validated_url(url: &str) -> Result<(), ShellError> {
    if launch_via_linux_portal(url).is_ok() {
        return Ok(());
    }
    let status = std::process::Command::new("/usr/bin/xdg-open")
        .arg(url)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map_err(|e| ShellError::Io(format!("could not invoke xdg-open: {e}")))?;
    if status.success() {
        Ok(())
    } else {
        Err(ShellError::Io(
            "external URL launcher exited with an error".into(),
        ))
    }
}

#[cfg(target_os = "linux")]
fn launch_via_linux_portal(url: &str) -> Result<(), ShellError> {
    use std::collections::HashMap;
    use zbus::zvariant::Value;

    let conn = zbus::blocking::Connection::session()
        .map_err(|e| ShellError::Unavailable(format!("session D-Bus unavailable: {e}")))?;
    let options: HashMap<&str, Value<'_>> = HashMap::new();
    conn.call_method(
        Some("org.freedesktop.portal.Desktop"),
        "/org/freedesktop/portal/desktop",
        Some("org.freedesktop.portal.OpenURI"),
        "OpenURI",
        &("", url, options),
    )
    .map_err(|e| ShellError::Unavailable(format!("OpenURI portal unavailable: {e}")))?;
    Ok(())
}

#[cfg(target_os = "windows")]
fn launch_validated_url(url: &str) -> Result<(), ShellError> {
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};

    let mut verb: Vec<u16> = "open".encode_utf16().collect();
    verb.push(0);
    let mut target: Vec<u16> = url.encode_utf16().collect();
    target.push(0);
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            target.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    if (result as isize) > 32 {
        Ok(())
    } else {
        Err(ShellError::Io("Windows could not open external URL".into()))
    }
}

#[cfg(target_os = "macos")]
fn launch_validated_url(url: &str) -> Result<(), ShellError> {
    let status = std::process::Command::new("/usr/bin/open")
        .arg(url)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map_err(|e| ShellError::Io(format!("could not invoke open: {e}")))?;
    if status.success() {
        Ok(())
    } else {
        Err(ShellError::Io(
            "macOS open launcher exited with an error".into(),
        ))
    }
}

#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
fn launch_validated_url(_url: &str) -> Result<(), ShellError> {
    Err(ShellError::Unavailable(
        "external URL opening is unsupported on this platform".into(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn external_url_validation_accepts_web_urls_and_rejects_hostile_inputs() {
        assert_eq!(
            validate_external_url(
                "  HTTPS://example.test:8443/login?a=1#top  ",
                UrlPolicy::Web
            )
            .unwrap(),
            "https://example.test:8443/login?a=1#top"
        );
        assert_eq!(
            validate_external_url("http://127.0.0.1:8080/health", UrlPolicy::Web).unwrap(),
            "http://127.0.0.1:8080/health"
        );
        assert_eq!(
            validate_external_url("https://[::1]:8443/", UrlPolicy::HttpsOnly).unwrap(),
            "https://[::1]:8443/"
        );
        assert!(validate_external_url("http://example.test", UrlPolicy::HttpsOnly).is_err());

        for bad in [
            "",
            "javascript:alert(1)",
            "file:///etc/passwd",
            "data:text/html,<h1>hi</h1>",
            "mailto:user@example.test",
            "https://user:secret@example.test/",
            "https://user@example.test/",
            "https://example.test/a b",
            "https://example.test/\nInjected",
            "https://example.test/\0nul",
            "https://example.test\\evil",
            "https://",
            "https://example.test:0/",
            "https://example.test:99999/",
            "https://[::1/bad",
            "https://..example.test/",
            &format!("https://example.test/{}", "a".repeat(2048)),
        ] {
            assert!(
                validate_external_url(bad, UrlPolicy::Web).is_err(),
                "expected rejection for {bad:?}"
            );
        }
    }

    #[test]
    fn strip_query_and_fragment_omits_sensitive_parameters() {
        let valid = validate_external_url(
            "https://example.test:8443/account/settings?token=fictional#section",
            UrlPolicy::HttpsOnly,
        )
        .unwrap();
        assert_eq!(
            strip_query_and_fragment(&valid),
            "https://example.test:8443/account/settings"
        );
        assert_eq!(
            strip_query_and_fragment("https://example.test/plain"),
            "https://example.test/plain"
        );
    }
}
