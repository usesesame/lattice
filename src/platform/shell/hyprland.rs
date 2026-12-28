use super::{QuickAccessShortcut, ShellError};
use std::io::{BufRead, BufReader, Error, Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

const PATIENCE: Duration = Duration::from_secs(2);
const LONGEST_ANSWER: u64 = 4 * 1024 * 1024;

pub(super) struct Hyprland {
    folder: PathBuf,
    patience: Duration,
}

impl Hyprland {
    pub(super) fn running() -> Option<Self> {
        let runtime = std::env::var_os("XDG_RUNTIME_DIR")?;
        let session = std::env::var("HYPRLAND_INSTANCE_SIGNATURE").ok()?;
        Self::at(Path::new(&runtime), &session, PATIENCE)
    }

    fn at(runtime: &Path, session: &str, patience: Duration) -> Option<Self> {
        let plain = !session.is_empty()
            && session
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_');
        if !plain || !runtime.is_absolute() {
            return None;
        }
        let found = Self {
            folder: runtime.join("hypr").join(session),
            patience,
        };
        found.run("local answers = true").ok().map(|()| found)
    }

    fn ask(&self, request: &str) -> Result<String, Error> {
        let mut stream = UnixStream::connect(self.folder.join(".socket.sock"))?;
        stream.set_read_timeout(Some(self.patience))?;
        stream.set_write_timeout(Some(self.patience))?;
        stream.write_all(request.as_bytes())?;
        let mut answer = String::new();
        stream.take(LONGEST_ANSWER).read_to_string(&mut answer)?;
        Ok(answer)
    }

    fn run(&self, lua: &str) -> Result<(), ShellError> {
        let answer = self
            .ask(&format!("/eval (function() {lua} end)()"))
            .map_err(|e| ShellError::Unavailable(format!("Hyprland did not answer: {e}")))?;
        if answer.trim() == "ok" {
            return Ok(());
        }
        Err(ShellError::Unavailable(format!(
            "Hyprland refused the shortcut: {}",
            answer.trim()
        )))
    }
}

struct Binding {
    desktop: Hyprland,
    name: String,
    token: String,
    keys: QuickAccessShortcut,
}

impl Binding {
    fn place(&self) -> Result<(), ShellError> {
        let Self {
            desktop,
            name,
            token,
            keys,
        } = self;
        desktop.run(&format!(
            "local held = _G['{name}'] \
             if held then pcall(held.key.remove, held.key) _G['{name}'] = nil end"
        ))?;
        let others = desktop
            .ask("/binds")
            .map_err(|e| ShellError::Unavailable(format!("Hyprland did not answer: {e}")))?;
        if taken(&others, *keys) {
            return Err(ShellError::Rejected(
                "another shortcut already uses these keys",
            ));
        }
        desktop.run(&format!(
            "_G['{name}'] = {{ by = '{token}', key = hl.bind('{}', hl.dsp.event('{token}'), \
             {{ description = 'Quick access' }}) }}",
            keys.to_hyprland()
        ))
    }

    fn remove(&self) {
        let Self { name, token, .. } = self;
        let _ = self.desktop.run(&format!(
            "local held = _G['{name}'] if held and held.by == '{token}' \
             then pcall(held.key.remove, held.key) _G['{name}'] = nil end"
        ));
    }
}

fn taken(binds: &str, keys: QuickAccessShortcut) -> bool {
    let (held, key) = keys.to_hyprland_parts();
    binds.split("\n\n").any(|bind| {
        let field = |name: &str| {
            bind.lines()
                .find_map(|line| line.trim_start().strip_prefix(name))
                .map(str::trim)
        };
        field("modmask:") == Some(held.to_string().as_str())
            && field("submap:") == Some("")
            && field("key:").is_some_and(|name| name.eq_ignore_ascii_case(&key))
    })
}

pub(super) struct Key {
    binding: std::sync::Arc<Binding>,
    events: UnixStream,
    listener: Option<JoinHandle<()>>,
}

impl Key {
    pub(super) fn register(
        desktop: Hyprland,
        app_id: &str,
        keys: QuickAccessShortcut,
        on_trigger: impl Fn() + Send + 'static,
    ) -> Result<Self, ShellError> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let name = format!("{app_id}.quick-access");
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let token = format!("{name}.{}-{next}", std::process::id());
        let io = |e: Error| ShellError::Unavailable(format!("Hyprland sends no events: {e}"));
        let events = UnixStream::connect(desktop.folder.join(".socket2.sock")).map_err(io)?;
        let heard = BufReader::new(events.try_clone().map_err(io)?);
        let binding = std::sync::Arc::new(Binding {
            desktop,
            name,
            token,
            keys,
        });
        binding.place()?;
        let bound = binding.clone();
        let mut key = Self {
            binding,
            events,
            listener: None,
        };
        let listener = std::thread::Builder::new()
            .name("lattice-global-shortcut".into())
            .spawn(move || {
                let pressed = format!("custom>>{}", bound.token);
                for line in heard.split(b'\n').map_while(Result::ok) {
                    if line == pressed.as_bytes() {
                        on_trigger();
                    } else if line.starts_with(b"configreloaded>>") {
                        let _ = bound.place();
                    }
                }
            })
            .map_err(|e| ShellError::Io(format!("could not spawn shortcut thread: {e}")))?;
        key.listener = Some(listener);
        Ok(key)
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        let _ = self.events.shutdown(Shutdown::Both);
        if let Some(listener) = self.listener.take() {
            let _ = listener.join();
        }
        self.binding.remove();
    }
}

#[cfg(test)]
mod tests {
    use super::super::quick_access::hold;
    use super::super::{GlobalShortcut, parse_shortcut};
    use super::*;
    use std::os::unix::net::UnixListener;
    use std::sync::mpsc::{Receiver, Sender, channel};
    use std::sync::{Arc, Mutex};

    const SESSION: &str = "11cbc6c5_1798465947_1730914854";
    const SOON: Duration = Duration::from_secs(5);

    struct Desk {
        runtime: PathBuf,
        asked: Receiver<String>,
        binds: Arc<Mutex<String>>,
        events: UnixListener,
    }

    impl Desk {
        fn new(answer: &'static str) -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(1);
            let next = NEXT.fetch_add(1, Ordering::Relaxed);
            let runtime =
                std::env::temp_dir().join(format!("lattice-hypr-{}-{next}", std::process::id()));
            let folder = runtime.join("hypr").join(SESSION);
            std::fs::create_dir_all(&folder).unwrap();
            let requests = UnixListener::bind(folder.join(".socket.sock")).unwrap();
            let events = UnixListener::bind(folder.join(".socket2.sock")).unwrap();
            let binds = Arc::new(Mutex::new(String::new()));
            let listed = binds.clone();
            let (seen, asked) = channel();
            std::thread::spawn(move || serve(&requests, answer, &listed, &seen));
            Self {
                runtime,
                asked,
                binds,
                events,
            }
        }

        fn desktop(&self) -> Hyprland {
            let found = Hyprland::at(&self.runtime, SESSION, SOON).unwrap();
            assert!(self.next().contains("local answers"));
            found
        }

        fn next(&self) -> String {
            self.asked.recv_timeout(SOON).unwrap()
        }

        fn key(&self, keys: &str) -> (Key, Receiver<()>, UnixStream, String) {
            let (pressed, presses) = channel();
            let keys = parse_shortcut(keys).unwrap();
            let key = Key::register(self.desktop(), "org.example.vault", keys, move || {
                let _ = pressed.send(());
            })
            .unwrap();
            let (stream, _) = self.events.accept().unwrap();
            assert!(self.next().contains("held.key.remove"));
            assert_eq!(self.next(), "/binds");
            let token = key.binding.token.clone();
            (key, presses, stream, token)
        }
    }

    impl Drop for Desk {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.runtime);
        }
    }

    fn serve(requests: &UnixListener, answer: &str, binds: &Mutex<String>, seen: &Sender<String>) {
        for stream in requests.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut request = vec![0; 4096];
            let read = stream.read(&mut request).unwrap_or(0);
            let request = String::from_utf8_lossy(&request[..read]).into_owned();
            let reply = if request == "/binds" {
                binds.lock().unwrap().clone()
            } else {
                answer.to_owned()
            };
            if seen.send(request).is_err() {
                return;
            }
            let _ = stream.write_all(reply.as_bytes());
        }
    }

    fn bind(modmask: u32, submap: &str, key: &str) -> String {
        format!(
            "bind\n\tflags: \n\tmodmask: {modmask}\n\tsubmap: {submap}\n\tkey: {key}\n\t\
             keycode: 0\n\tdescription: \n\tdispatcher: HL.Dispatcher(exec_cmd)\n\targ: 9\n\n"
        )
    }

    #[test]
    fn a_press_opens_quick_access_and_other_events_do_not() {
        let desk = Desk::new("ok");
        let (_key, presses, mut events, token) = desk.key("Ctrl+Alt+S");
        let bound = desk.next();
        assert!(bound.contains("hl.bind('CTRL + ALT + S', hl.dsp.event('org.example.vault."));
        assert!(bound.contains(&format!("by = '{token}'")));
        assert!(bound.contains(&format!("hl.dsp.event('{token}')")));
        events.write_all(b"activewindow>>\xff\xfe,title\n").unwrap();
        writeln!(events, "custom>>{token}0").unwrap();
        writeln!(events, "custom>>org.example.vault.quick-access").unwrap();
        writeln!(events, "windowtitle>>custom>>{token}").unwrap();
        writeln!(events, "custom>>{token}").unwrap();
        writeln!(events, "custom>>{token}").unwrap();
        drop(events);
        assert_eq!(presses.iter().count(), 2);
    }

    #[test]
    fn keys_the_person_already_uses_are_left_alone() {
        let desk = Desk::new("ok");
        *desk.binds.lock().unwrap() = bind(64, "", "S") + &bind(12, "", "s");
        let keys = parse_shortcut("Ctrl+Alt+S").unwrap();
        let refused = Key::register(desk.desktop(), "org.example.vault", keys, || {});
        assert!(matches!(refused, Err(ShellError::Rejected(_))));
        assert!(desk.next().contains("held.key.remove"));
        assert_eq!(desk.next(), "/binds");
        assert!(desk.asked.try_recv().is_err());
    }

    #[test]
    fn taken_keys_are_refused_and_only_a_silent_desktop_leads_to_the_portal() {
        let shortcut = GlobalShortcut {
            app_id: "org.example.vault",
            desktop_entry: "Vault",
            keys: parse_shortcut("Ctrl+Alt+S").unwrap(),
        };
        for (used, silent, asks_the_portal) in [
            (true, false, false),
            (false, false, false),
            (false, true, true),
        ] {
            let desk = Desk::new("ok");
            let desktop = desk.desktop();
            if used {
                *desk.binds.lock().unwrap() = bind(12, "", "S");
            }
            if silent {
                std::fs::remove_file(desktop.folder.join(".socket2.sock")).unwrap();
            }
            let mut asked = false;
            let (pressed, presses) = channel();
            let held = hold(
                Some(desktop),
                &shortcut,
                move || {
                    let _ = pressed.send(());
                },
                |_| {
                    asked = true;
                    Err(ShellError::Unavailable("no portal here".into()))
                },
            );
            assert_eq!(asked, asks_the_portal);
            match held {
                Ok(held) => {
                    assert!(!used && !silent && held.has_keys());
                    let (mut events, _) = desk.events.accept().unwrap();
                    let [_, _, bound] = [desk.next(), desk.next(), desk.next()];
                    let (_, event) = bound.split_once("hl.dsp.event('").unwrap();
                    let (token, _) = event.split_once('\'').unwrap();
                    writeln!(events, "custom>>{token}").unwrap();
                    presses.recv_timeout(SOON).unwrap();
                }
                Err(ShellError::Rejected(_)) => assert!(used),
                Err(error) => assert!(silent && matches!(error, ShellError::Unavailable(_))),
            }
        }
    }

    #[test]
    fn only_the_same_keys_outside_a_submap_count_as_used() {
        let keys = parse_shortcut("Ctrl+Alt+S").unwrap();
        for (free, listing) in [
            (true, String::new()),
            (true, bind(64, "", "S")),
            (true, bind(12, "", "D")),
            (true, bind(12, "resize", "S")),
            (false, bind(12, "resize", "S") + &bind(12, "", "S")),
        ] {
            assert_eq!(taken(&listing, keys), !free, "{listing}");
        }
        assert!(taken(
            &bind(5, "", "f5"),
            parse_shortcut("Ctrl+Shift+F5").unwrap()
        ));
        assert!(taken(
            &bind(76, "", "1"),
            parse_shortcut("Super+Ctrl+Alt+1").unwrap()
        ));
    }

    #[test]
    fn a_reloaded_config_gets_the_key_back() {
        let desk = Desk::new("ok");
        let (_key, presses, mut events, token) = desk.key("Ctrl+Alt+S");
        assert!(desk.next().contains("hl.bind("));
        events.write_all(b"configreloaded>>\n").unwrap();
        assert!(desk.next().contains("held.key.remove"));
        assert_eq!(desk.next(), "/binds");
        assert!(desk.next().contains("hl.bind("));
        writeln!(events, "custom>>{token}").unwrap();
        presses.recv_timeout(SOON).unwrap();
    }

    #[test]
    fn letting_go_removes_this_key_and_no_newer_one() {
        let desk = Desk::new("ok");
        let (old, _, _old_events, old_token) = desk.key("Ctrl+Alt+S");
        assert!(desk.next().contains("hl.bind("));
        let (_new, _, _events, token) = desk.key("Ctrl+Alt+S");
        assert!(desk.next().contains("hl.bind("));
        assert_ne!(old_token, token);
        drop(old);
        let removed = desk.next();
        assert!(removed.contains(&format!("held.by == '{old_token}'")));
        assert!(removed.contains("held.key.remove"));
        assert!(!removed.contains(&token) && !removed.contains("hl.unbind"));
    }

    #[test]
    fn a_desktop_that_cannot_do_this_is_not_used() {
        for answer in ["unknown request", "error: attempt to index a nil value", ""] {
            let desk = Desk::new(answer);
            assert!(Hyprland::at(&desk.runtime, SESSION, SOON).is_none());
        }
        let desk = Desk::new("ok");
        for session in ["", "..", "../hypr", "a/b", "a b", "a\0b", "elsewhere"] {
            assert!(Hyprland::at(&desk.runtime, session, SOON).is_none());
        }
        assert!(Hyprland::at(Path::new("run"), SESSION, SOON).is_none());
    }

    #[test]
    fn a_desktop_that_never_answers_does_not_hold_sesame_up() {
        let runtime =
            std::env::temp_dir().join(format!("lattice-hypr-mute-{}", std::process::id()));
        let folder = runtime.join("hypr").join(SESSION);
        std::fs::create_dir_all(&folder).unwrap();
        let _mute = UnixListener::bind(folder.join(".socket.sock")).unwrap();
        let began = std::time::Instant::now();
        assert!(Hyprland::at(&runtime, SESSION, Duration::from_millis(50)).is_none());
        assert!(began.elapsed() < SOON);
        let _ = std::fs::remove_dir_all(&runtime);
    }
}
