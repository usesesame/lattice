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
    launch_in_background(url, xdg_open(url))
}

#[cfg(target_os = "linux")]
fn launch_in_background(url: &str, mut fallback: std::process::Command) -> Result<(), ShellError> {
    let url = url.to_owned();
    std::thread::Builder::new()
        .name("lattice-open-url".into())
        .spawn(move || {
            if launch_via_linux_portal(&url).is_err() {
                let _ = fallback.status();
            }
        })
        .map_err(|e| ShellError::Io(format!("could not start the link thread: {e}")))?;
    Ok(())
}

#[cfg(target_os = "linux")]
fn xdg_open(url: &str) -> std::process::Command {
    let mut opener = std::process::Command::new("/usr/bin/xdg-open");
    opener
        .arg(url)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    opener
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

    #[test]
    fn a_refused_link_is_never_handed_over() {
        for refused in ["file:///etc/passwd", "--help", "https://user@example.test/"] {
            assert!(open_external_url(refused, UrlPolicy::Web).is_err());
        }
        assert!(open_external_url("http://example.test/", UrlPolicy::HttpsOnly).is_err());
    }

    #[cfg(target_os = "linux")]
    mod linux {
        use super::*;
        use crate::platform::settings::tests::{connect, private_bus};
        use std::collections::HashMap;
        use std::io::Read;
        use std::process::{Child, Command, Stdio};
        use std::time::{Duration, Instant};
        use zbus::zvariant::OwnedValue;

        const PORTAL: &str = "org.freedesktop.portal.Desktop";
        const OPENED: &str = "LATTICE_TEST_OPENED";
        const LINK: &str = "https://example.test/";

        fn app(test: &str, bus: &str, opened: &std::path::Path) -> Child {
            Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    &format!("platform::shell::url::tests::linux::{test}"),
                ])
                .env(OPENED, opened)
                .env("DBUS_SESSION_BUS_ADDRESS", bus)
                .stdin(Stdio::piped())
                .spawn()
                .unwrap()
        }

        fn finish(mut app: Child) {
            drop(app.stdin.take());
            let start = Instant::now();
            while app.try_wait().unwrap().is_none() && start.elapsed() < Duration::from_secs(10) {
                std::thread::sleep(Duration::from_millis(10));
            }
            let _ = app.kill();
            assert!(app.wait().unwrap().success(), "the app froze on the link");
        }

        #[test]
        fn xdg_open_gets_the_exact_link() {
            let link = "https://example.test/?a=$(id)&b=`id`;'\"|*<>#--help";
            let opener = xdg_open(&validate_external_url(link, UrlPolicy::Web).unwrap());
            assert_eq!(opener.get_program(), "/usr/bin/xdg-open");
            assert_eq!(opener.get_args().collect::<Vec<_>>(), [link]);
        }

        #[test]
        fn a_silent_portal_gets_the_link_and_does_not_hold_the_window() {
            if std::env::var_os(OPENED).is_some() {
                open_external_url(LINK, UrlPolicy::Web).unwrap();
                let _ = std::io::stdin().read(&mut [0]);
                return;
            }

            let (_bus, address) = private_bus();
            let portal = connect(&address);
            portal.request_name(PORTAL).unwrap();
            let (heard, links) = std::sync::mpsc::channel();
            let messages = zbus::blocking::MessageIterator::from(&portal);
            std::thread::spawn(move || {
                for message in messages.flatten() {
                    if message.header().member().is_some_and(|m| m == "OpenURI") {
                        let body = message.body();
                        let (_, link, _): (String, String, HashMap<String, OwnedValue>) =
                            body.deserialize().unwrap();
                        let _ = heard.send(link);
                    }
                }
            });
            let app = app(
                "a_silent_portal_gets_the_link_and_does_not_hold_the_window",
                &address,
                std::path::Path::new("unused"),
            );
            let link = links.recv_timeout(Duration::from_secs(10));
            finish(app);
            assert_eq!(link.unwrap(), LINK);
        }

        #[test]
        fn a_refusing_portal_leaves_the_link_to_the_fallback() {
            if let Some(opened) = std::env::var_os(OPENED) {
                let mut fallback = Command::new("mkdir");
                fallback.arg(&opened);
                launch_in_background(LINK, fallback).unwrap();
                let start = Instant::now();
                while !std::path::Path::new(&opened).exists() {
                    assert!(start.elapsed() < Duration::from_secs(5), "nothing opened");
                    std::thread::sleep(Duration::from_millis(10));
                }
                return;
            }

            let (_bus, address) = private_bus();
            let portal = connect(&address);
            portal.object_server();
            portal.request_name(PORTAL).unwrap();
            let opened = std::path::Path::new(address.strip_prefix("unix:path=").unwrap())
                .with_file_name("opened");
            finish(app(
                "a_refusing_portal_leaves_the_link_to_the_fallback",
                &address,
                &opened,
            ));
        }
    }
}
