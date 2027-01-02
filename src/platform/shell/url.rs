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

pub fn open_external_url(
    raw: &str,
    policy: UrlPolicy,
    still_wanted: impl Fn() -> bool + Send + 'static,
    finished: impl FnOnce(Result<(), ShellError>) + Send + 'static,
) -> Result<(), ShellError> {
    let validated = validate_external_url(raw, policy)?;
    launch_validated_url(&validated, still_wanted, finished)
}

#[cfg(target_os = "linux")]
fn launch_validated_url(
    url: &str,
    still_wanted: impl Fn() -> bool + Send + 'static,
    finished: impl FnOnce(Result<(), ShellError>) + Send + 'static,
) -> Result<(), ShellError> {
    launch_in_background(url, xdg_open(url), still_wanted, finished)
}

#[cfg(target_os = "linux")]
fn launch_in_background(
    url: &str,
    mut fallback: std::process::Command,
    still_wanted: impl Fn() -> bool + Send + 'static,
    finished: impl FnOnce(Result<(), ShellError>) + Send + 'static,
) -> Result<(), ShellError> {
    let url = url.to_owned();
    std::thread::Builder::new()
        .name("lattice-open-url".into())
        .spawn(move || {
            if launch_via_linux_portal(&url, &still_wanted).is_ok() {
                return finished(Ok(()));
            }
            if !still_wanted() {
                return;
            }
            finished(match fallback.status() {
                Ok(status) if status.success() => Ok(()),
                Ok(_) => Err(ShellError::Io("xdg-open could not open the link".into())),
                Err(e) => Err(ShellError::Io(format!("could not run xdg-open: {e}"))),
            });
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
fn launch_via_linux_portal(url: &str, still_wanted: &impl Fn() -> bool) -> Result<(), ShellError> {
    use std::collections::HashMap;
    use zbus::zvariant::Value;

    let conn = zbus::blocking::Connection::session()
        .map_err(|e| ShellError::Unavailable(format!("session D-Bus unavailable: {e}")))?;
    if !still_wanted() {
        return Err(ShellError::Rejected("the link is no longer wanted"));
    }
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

#[cfg(any(target_os = "windows", target_os = "macos"))]
fn launch_validated_url(
    url: &str,
    _still_wanted: impl Fn() -> bool,
    finished: impl FnOnce(Result<(), ShellError>),
) -> Result<(), ShellError> {
    launch(url)?;
    finished(Ok(()));
    Ok(())
}

#[cfg(target_os = "windows")]
fn launch(url: &str) -> Result<(), ShellError> {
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
fn launch(url: &str) -> Result<(), ShellError> {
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
fn launch_validated_url(
    _url: &str,
    _still_wanted: impl Fn() -> bool,
    _finished: impl FnOnce(Result<(), ShellError>),
) -> Result<(), ShellError> {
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

    #[cfg(target_os = "linux")]
    mod linux {
        use super::*;
        use crate::platform::settings::tests::{connect, private_bus};
        use std::collections::HashMap;
        use std::io::Read;
        use std::os::unix::fs::PermissionsExt;
        use std::path::Path;
        use std::process::{Child, Command, Stdio};
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::mpsc::{Receiver, channel};
        use std::time::{Duration, Instant};
        use zbus::zvariant::{ObjectPath, OwnedValue};

        const PORTAL: &str = "org.freedesktop.portal.Desktop";
        const FOLDER: &str = "LATTICE_TEST_FOLDER";
        const LINK: &str = "https://example.test/";
        const PATIENCE: Duration = Duration::from_secs(10);

        fn folder(bus: &str) -> &Path {
            Path::new(bus.strip_prefix("unix:path=").unwrap())
                .parent()
                .unwrap()
        }

        fn app(test: &str, bus: &str) -> Command {
            let mut app = Command::new(std::env::current_exe().unwrap());
            app.args([
                "--exact",
                &format!("platform::shell::url::tests::linux::{test}"),
            ])
            .env(FOLDER, folder(bus))
            .env("DBUS_SESSION_BUS_ADDRESS", bus)
            .stdin(Stdio::piped());
            app
        }

        fn finish(mut app: Child) {
            drop(app.stdin.take());
            let start = Instant::now();
            while app.try_wait().unwrap().is_none() && start.elapsed() < PATIENCE {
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

        fn record_links(portal: &zbus::blocking::Connection, answers: bool) -> Receiver<String> {
            let (heard, links) = channel();
            let answering = portal.clone();
            let messages = zbus::blocking::MessageIterator::from(portal);
            std::thread::spawn(move || {
                for message in messages.flatten() {
                    if message.header().member().is_some_and(|m| m == "OpenURI") {
                        let body = message.body();
                        let (_, link, _): (String, String, HashMap<String, OwnedValue>) =
                            body.deserialize().unwrap();
                        let _ = heard.send(link);
                        if answers {
                            let request = ObjectPath::from_static_str_unchecked("/request");
                            answering.reply(&message.header(), &request).unwrap();
                        }
                    }
                }
            });
            links
        }

        type Finished = Box<dyn FnOnce(Result<(), ShellError>) + Send>;

        fn outcome(start: impl FnOnce(Finished)) -> Result<(), ShellError> {
            let (report, reported) = channel();
            start(Box::new(move |outcome| report.send(outcome).unwrap()));
            let outcome = reported.recv_timeout(PATIENCE).unwrap();
            if let Err(failure) = &outcome {
                assert!(!format!("{failure} {failure:?}").contains("example.test"));
            }
            outcome
        }

        fn open(link: &str, finished: Finished) {
            open_external_url(link, UrlPolicy::Web, || true, finished).unwrap();
        }

        fn creates(path: &Path) -> Command {
            let mut command = Command::new("mkdir");
            command.arg(path);
            command
        }

        fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
            let start = Instant::now();
            while !done() {
                assert!(start.elapsed() < PATIENCE, "{what} took too long");
                std::thread::sleep(Duration::from_millis(10));
            }
        }

        fn connections(folder: &Path) -> usize {
            let bus = format!(" {}", folder.join("bus").display());
            let sockets = std::fs::read_to_string("/proc/net/unix").unwrap();
            sockets.lines().filter(|line| line.ends_with(&bus)).count()
        }

        #[test]
        fn a_silent_portal_gets_only_the_allowed_link_and_does_not_hold_the_window() {
            if std::env::var_os(FOLDER).is_some() {
                for refused in ["file:///etc/passwd", "--help", "https://user@example.test/"] {
                    assert!(open_external_url(refused, UrlPolicy::Web, || true, |_| ()).is_err());
                }
                assert!(
                    open_external_url(
                        "http://example.test/",
                        UrlPolicy::HttpsOnly,
                        || true,
                        |_| ()
                    )
                    .is_err()
                );
                let (report, reported) = channel();
                let finished = move |outcome| report.send(outcome).unwrap();
                open_external_url(LINK, UrlPolicy::Web, || true, finished).unwrap();
                let _ = std::io::stdin().read(&mut [0]);
                assert!(reported.try_recv().is_err());
                return;
            }

            let (_bus, address) = private_bus();
            let portal = connect(&address);
            portal.request_name(PORTAL).unwrap();
            let links = record_links(&portal, false);
            let app = app(
                "a_silent_portal_gets_only_the_allowed_link_and_does_not_hold_the_window",
                &address,
            )
            .spawn()
            .unwrap();
            let mut heard = vec![links.recv_timeout(PATIENCE).unwrap()];
            finish(app);
            heard.extend(links.try_iter());
            assert_eq!(heard, [LINK]);
        }

        #[test]
        fn a_link_still_connecting_when_sesame_locks_is_dropped() {
            if let Some(folder) = std::env::var_os(FOLDER) {
                let folder = Path::new(&folder);
                let unlocked = Arc::new(AtomicBool::new(true));
                let (asked, answered) = channel();
                let (report, reported) = channel();
                let still_unlocked = unlocked.clone();
                let before = connections(folder);
                launch_in_background(
                    "https://example.test/private",
                    creates(&folder.join("private")),
                    move || {
                        let wanted = still_unlocked.load(Ordering::SeqCst);
                        let _ = asked.send(());
                        wanted
                    },
                    move |outcome| report.send(outcome).unwrap(),
                )
                .unwrap();
                wait_until("connecting", || connections(folder) > before);
                unlocked.store(false, Ordering::SeqCst);
                std::fs::create_dir(folder.join("locked")).unwrap();
                answered.recv_timeout(PATIENCE).unwrap();
                assert!(reported.recv().is_err());
                open_external_url(LINK, UrlPolicy::Web, || true, |_| ()).unwrap();
                let _ = std::io::stdin().read(&mut [0]);
                assert!(!folder.join("private").exists());
                return;
            }

            let (bus, address) = private_bus();
            let portal = connect(&address);
            portal.request_name(PORTAL).unwrap();
            let links = record_links(&portal, false);
            bus.signal("STOP");
            let app = app(
                "a_link_still_connecting_when_sesame_locks_is_dropped",
                &address,
            )
            .spawn()
            .unwrap();
            let locked = folder(&address).join("locked");
            wait_until("locking", || locked.exists());
            bus.signal("CONT");
            let mut heard = vec![links.recv_timeout(PATIENCE).unwrap()];
            finish(app);
            heard.extend(links.try_iter());
            assert_eq!(heard, [LINK]);
        }

        #[test]
        fn a_refusing_portal_leaves_only_a_still_wanted_link_to_the_fallback() {
            if let Some(folder) = std::env::var_os(FOLDER) {
                let folder = Path::new(&folder);
                let (asked, answered) = channel();
                let (report, reported) = channel();
                let unlocked = AtomicBool::new(true);
                launch_in_background(
                    LINK,
                    creates(&folder.join("private")),
                    move || {
                        let _ = asked.send(());
                        unlocked.swap(false, Ordering::SeqCst)
                    },
                    move |outcome| report.send(outcome).unwrap(),
                )
                .unwrap();
                for _ in ["before the portal", "before the fallback"] {
                    answered.recv_timeout(PATIENCE).unwrap();
                }
                assert!(reported.recv().is_err());
                assert!(!folder.join("private").exists());

                let run = |fallback: Command| {
                    outcome(|finished| {
                        launch_in_background(LINK, fallback, || true, finished).unwrap()
                    })
                };
                assert_eq!(run(creates(&folder.join("wanted"))), Ok(()));
                assert!(folder.join("wanted").exists());
                assert!(run(creates(&folder.join("wanted"))).is_err());
                assert!(run(Command::new(folder.join("missing"))).is_err());

                let running = folder.join("running");
                let mut open_browser = Command::new("sh");
                open_browser
                    .args([
                        "-c",
                        "mkdir \"$0\"; while [ -d \"$0\" ]; do sleep 0.1; done",
                    ])
                    .arg(&running);
                let (report, reported) = channel();
                let finished = move |outcome| report.send(outcome).unwrap();
                launch_in_background(LINK, open_browser, || true, finished).unwrap();
                wait_until("starting the browser", || running.exists());
                assert_eq!(run(creates(&folder.join("second"))), Ok(()));
                assert!(reported.try_recv().is_err());
                return;
            }

            let (_bus, address) = private_bus();
            let portal = connect(&address);
            portal.object_server();
            portal.request_name(PORTAL).unwrap();
            finish(
                app(
                    "a_refusing_portal_leaves_only_a_still_wanted_link_to_the_fallback",
                    &address,
                )
                .spawn()
                .unwrap(),
            );
        }

        #[test]
        fn a_browser_that_fails_late_is_reported() {
            if std::env::var_os(FOLDER).is_some() {
                let mut fails_late = Command::new("sh");
                fails_late.args(["-c", "sleep 5.5; exit 1"]);
                let outcome = outcome(|finished| {
                    launch_in_background(LINK, fails_late, || true, finished).unwrap()
                });
                assert!(outcome.is_err());
                return;
            }
            let (_bus, address) = private_bus();
            finish(
                app("a_browser_that_fails_late_is_reported", &address)
                    .spawn()
                    .unwrap(),
            );
        }

        #[test]
        fn a_link_the_portal_takes_counts_as_opened() {
            if std::env::var_os(FOLDER).is_some() {
                assert_eq!(outcome(|finished| open(LINK, finished)), Ok(()));
                return;
            }
            let (_bus, address) = private_bus();
            let portal = connect(&address);
            portal.request_name(PORTAL).unwrap();
            let links = record_links(&portal, true);
            finish(
                app("a_link_the_portal_takes_counts_as_opened", &address)
                    .spawn()
                    .unwrap(),
            );
            assert_eq!(links.try_iter().collect::<Vec<_>>(), [LINK]);
        }

        #[test]
        fn a_failing_browser_is_reported_without_the_address() {
            if std::env::var_os(FOLDER).is_some() {
                assert!(outcome(|finished| open(LINK, finished)).is_err());
                return;
            }
            let (_bus, address) = private_bus();
            let browser = folder(&address).join("browser");
            let tried = folder(&address).join("tried");
            let script = format!(
                "#!/bin/sh\necho \"$1\"\necho \"$1\" >&2\necho \"$1\" > '{}'\nexit 1\n",
                tried.display()
            );
            std::fs::write(&browser, script).unwrap();
            std::fs::set_permissions(&browser, std::fs::Permissions::from_mode(0o700)).unwrap();
            let output = app(
                "a_failing_browser_is_reported_without_the_address",
                &address,
            )
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap())
            .env("BROWSER", &browser)
            .env("DBUS_SESSION_BUS_ADDRESS", &address)
            .env(FOLDER, folder(&address))
            .output()
            .unwrap();
            assert!(output.status.success());
            assert_eq!(std::fs::read_to_string(tried).unwrap().trim(), LINK);
            let printed = [output.stdout, output.stderr].concat();
            assert!(!String::from_utf8_lossy(&printed).contains("example.test"));
        }
    }
}
