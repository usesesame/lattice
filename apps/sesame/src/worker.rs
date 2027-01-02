use super::{Msg, Secret, backend::*};
use latticeui::platform::session::Gate;
use latticeui::ui::{ScheduleError, Sender};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
    mpsc::{self, SyncSender},
};
use std::thread;
use std::time::Duration;

pub(super) enum Request {
    Save(Draft<usize, Destination>, Option<Secret>),
    Unlock(Secret),
    Setup(SetupRequest),
    Pin(PinChange),
    UnlockPin(Secret),
    UnlockRecovery(Secret),
    UnlockWindowsHello,
    Reopen,
    Refresh,
    Search(String),
    ReplaceNote(usize, u64, Secret, Secret),
    RenameNote(usize, u64, String),
    ManageFolder(FolderOp),
    SetFavourite(usize, bool),
    BulkMutate(BulkRequest),
    ReleaseSecret(usize, SecretField, ReleaseKind, Option<Secret>),
    ChangeMasterPassword(Secret, Secret),
    DeleteLocalVault(Secret),
}

#[derive(Clone)]
pub(super) enum ResultData {
    Memory,
    Saved(Row<Destination>, Option<Result<Arc<Loaded>, Failure>>),
    Opened(Arc<Loaded>, Option<bool>),
    Pending,
    Kit(Secret),
    Pin(PinOutcome, Result<Arc<Loaded>, Failure>),
    Refreshed(Arc<Loaded>),
    Matches(Vec<usize>),
    Released(ReleaseReply),
    PasswordChanged,
    VaultDeleted,
}

pub(super) type Outcome = Result<ResultData, Failure>;

#[derive(Clone)]
pub struct ReplyMessage(pub(super) u64, pub(super) Outcome);

impl std::fmt::Debug for ReplyMessage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Editor reply")
    }
}

struct Job {
    permit: Option<(Gate, u64)>,
    epoch: u64,
    ticket: u64,
    sender: Sender<Msg>,
    request: Request,
}

pub(super) struct Worker {
    pub(super) capabilities: VaultCapabilities,
    pub(super) gate: Option<Gate>,
    pub(super) sign_in: bool,
    tx: Option<SyncSender<Option<Job>>>,
    epoch: Arc<AtomicU64>,
    revoke: Option<Box<dyn Fn() + Send>>,
    handle: Option<thread::JoinHandle<()>>,
}

fn deliver(sender: &Sender<Msg>, message: Msg, live: impl Fn() -> bool) -> bool {
    while live() {
        match sender.send(message.clone()) {
            Ok(()) => return true,
            Err(ScheduleError::Full) => thread::sleep(Duration::from_millis(2)),
            Err(_) => break,
        }
    }
    false
}

fn open_after_check(vault: &mut impl Source) -> Outcome {
    vault
        .refresh()
        .map(|rows| ResultData::Opened(Arc::new(rows), None))
        .inspect_err(|_| vault.lock())
}

impl Worker {
    pub(super) fn start(vault: impl Source) -> Self {
        Self::with_sign_in(vault, None)
    }

    pub(super) fn with_sign_in(
        mut vault: impl Source,
        mut access: Option<Box<dyn SignIn>>,
    ) -> Self {
        let sign_in = access.is_some();
        let capabilities = vault.capabilities();
        let revoke = vault.session_revoker();
        let (tx, rx) = mpsc::sync_channel::<Option<Job>>(16);
        let epoch = Arc::new(AtomicU64::new(0));
        let generation = epoch.clone();
        let handle = thread::spawn(move || {
            let mut active = 0;
            while let Ok(job) = rx.recv() {
                let now = generation.load(Ordering::SeqCst);
                if active != now {
                    vault.lock();
                    active = now;
                }
                let Some(job) = job else { continue };
                let live = || {
                    if job
                        .permit
                        .as_ref()
                        .is_some_and(|(gate, id)| gate.generation() != Some(*id))
                    {
                        return false;
                    }
                    generation.load(Ordering::SeqCst) == job.epoch
                };
                if !live() {
                    continue;
                }
                let mut result = match job.request {
                    Request::Setup(request) => match access.as_mut() {
                        None => Err(Failure::Unsupported),
                        Some(host) => match request {
                            SetupRequest::Create(password) => {
                                host.create(password, &live).map(ResultData::Kit)
                            }
                            SetupRequest::ReplaceKit => {
                                host.replace_pending_kit(&live).map(ResultData::Kit)
                            }
                            SetupRequest::Confirm(kit) => host
                                .confirm(kit, &live)
                                .and_then(|_| open_after_check(&mut vault)),
                        },
                    },
                    Request::Pin(change) => access
                        .as_mut()
                        .ok_or(Failure::Unsupported)
                        .and_then(|host| host.change_pin(change, &live))
                        .and_then(|outcome| {
                            if !live() {
                                return Err(Failure::Conflict);
                            }
                            Ok(ResultData::Pin(outcome, vault.refresh().map(Arc::new)))
                        }),
                    Request::Unlock(password) if let Some(host) = access.as_mut() => host
                        .open(password, &live)
                        .and_then(|admission| match admission {
                            Admission::NeedsKit => Ok(ResultData::Pending),
                            Admission::Complete => open_after_check(&mut vault),
                        }),
                    Request::Save(draft, proof) => vault.save(draft, proof, &live).map(|row| {
                        let refresh = (live() && vault.refresh_after_save())
                            .then(|| vault.refresh().map(Arc::new));
                        ResultData::Saved(row, refresh)
                    }),
                    Request::Refresh => vault.refresh().map(Arc::new).map(ResultData::Refreshed),
                    Request::Unlock(password) => vault
                        .unlock(password, &live)
                        .map(Arc::new)
                        .map(|rows| ResultData::Opened(rows, None)),
                    Request::UnlockPin(pin) => vault
                        .unlock_pin(pin, &live)
                        .map(Arc::new)
                        .map(|rows| ResultData::Opened(rows, None)),
                    Request::UnlockRecovery(kit) => vault
                        .unlock_recovery(kit, &live)
                        .map(Arc::new)
                        .map(|rows| ResultData::Opened(rows, None)),
                    Request::UnlockWindowsHello => vault
                        .unlock_windows_hello(&live)
                        .map(Arc::new)
                        .map(|rows| ResultData::Opened(rows, None)),
                    Request::Reopen => vault
                        .reopen()
                        .map(Arc::new)
                        .map(|rows| ResultData::Opened(rows, None)),
                    Request::Search(query) => vault.search(&query).map(ResultData::Matches),
                    Request::ReplaceNote(key, revision, body, proof) => vault
                        .replace_note(key, revision, body, proof, &live)
                        .map(Arc::new)
                        .map(ResultData::Refreshed),
                    Request::RenameNote(key, revision, title) => vault
                        .rename_note(key, revision, title, &live)
                        .map(Arc::new)
                        .map(ResultData::Refreshed),
                    Request::ManageFolder(op) => vault
                        .manage_folder(op, &live)
                        .map(Arc::new)
                        .map(ResultData::Refreshed),
                    Request::SetFavourite(key, favourite) => vault
                        .set_favourite(key, favourite, &live)
                        .map(Arc::new)
                        .map(ResultData::Refreshed),
                    Request::BulkMutate(op) => vault
                        .bulk_mutate(op, &live)
                        .map(Arc::new)
                        .map(ResultData::Refreshed),
                    Request::ReleaseSecret(key, field, kind, proof) => vault
                        .release_secret(key, field, kind, proof, &live)
                        .map(|secret| {
                            ResultData::Released(ReleaseReply {
                                key,
                                field,
                                kind,
                                secret,
                            })
                        }),
                    Request::ChangeMasterPassword(current, next) => vault
                        .change_master_password(current, next, &live)
                        .map(|()| ResultData::PasswordChanged),
                    Request::DeleteLocalVault(proof) => vault
                        .delete_local_vault(proof, &live)
                        .map(|()| ResultData::VaultDeleted),
                };
                if let Ok(ResultData::Opened(_, pin)) = &mut result
                    && let Some(host) = &access
                {
                    match host.pin_enabled() {
                        Ok(enabled) => *pin = Some(enabled),
                        Err(err) => {
                            vault.lock();
                            result = Err(err);
                        }
                    }
                }
                let opened = matches!(
                    result,
                    Ok(ResultData::Opened(..) | ResultData::Kit(_) | ResultData::Pending)
                );
                let msg = Msg::Finished(ReplyMessage(job.ticket, result));
                if !deliver(&job.sender, msg, live) && opened {
                    vault.lock();
                }
            }
            vault.lock();
        });
        Self {
            capabilities,
            sign_in,
            epoch,
            gate: None,
            revoke,
            tx: Some(tx),
            handle: Some(handle),
        }
    }

    pub(super) fn submit(
        &mut self,
        ticket: u64,
        request: Request,
        sender: Sender<Msg>,
    ) -> Result<(), Failure> {
        let epoch = self.epoch.load(Ordering::SeqCst);
        let needs_gate = matches!(
            request,
            Request::Setup(_)
                | Request::Pin(_)
                | Request::Unlock(_)
                | Request::UnlockPin(_)
                | Request::UnlockRecovery(_)
                | Request::UnlockWindowsHello
        );
        let permit = match &self.gate {
            Some(gate) => Some((gate.clone(), gate.generation().ok_or(Failure::Conflict)?)),
            None if needs_gate => return Err(Failure::Denied),
            None => None,
        };
        self.tx
            .as_ref()
            .unwrap()
            .try_send(Some(Job {
                permit,
                ticket,
                request,
                sender,
                epoch,
            }))
            .map_err(|_| Failure::Busy)
    }
    pub(super) fn same_session(&self) -> impl Fn() -> bool + Send + use<> {
        let permit = self.gate.clone().map(|gate| (gate.generation(), gate));
        let current = self.epoch.clone();
        let epoch = current.load(Ordering::SeqCst);
        move || {
            permit
                .as_ref()
                .is_none_or(|(id, gate)| id.is_some() && gate.generation() == *id)
                && current.load(Ordering::SeqCst) == epoch
        }
    }
    pub(super) fn lock(&mut self) {
        self.epoch.fetch_add(1, Ordering::SeqCst);
        if let Some(revoke) = &self.revoke {
            revoke();
        }
        let _ = self.tx.as_ref().unwrap().try_send(None);
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.lock();
        self.tx.take();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell_bridge::ShellHost;
    use crate::{Application, Desktop, stylist};
    use latticeui::platform::shell::{ShellCapabilities, capabilities};
    use latticeui::{css::sheet::Stylesheet, layout::FixedAdvance};

    struct PausedVault {
        events: mpsc::Sender<&'static str>,
        resume: mpsc::Receiver<()>,
    }

    impl Vault for PausedVault {
        fn save(
            &mut self,
            _: Draft,
            _: Option<Secret>,
            live: &dyn Fn() -> bool,
        ) -> Result<Row, Failure> {
            assert!(live());
            self.events.send("started").unwrap();
            self.resume.recv_timeout(Duration::from_secs(5)).unwrap();
            self.events
                .send(if live() { "admitted" } else { "cancelled" })
                .unwrap();
            Err(Failure::Conflict)
        }
        fn reopen(&mut self) -> Result<Vec<Row>, Failure> {
            self.events.send("reopened").unwrap();
            Ok(Vec::new())
        }
        fn search(&mut self, _: &str) -> Result<Vec<usize>, Failure> {
            self.events.send("searched").unwrap();
            Ok(Vec::new())
        }
        fn lock(&mut self) {
            self.events.send("locked").unwrap();
        }
    }

    #[test]
    fn lock_revokes_a_paused_save_and_drops_a_full_queue_before_reopen() {
        let (events, rx) = mpsc::channel();
        let (tx, resume) = mpsc::channel();
        let next = || rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let mut worker = Worker::start(PausedVault { events, resume });
        let rt = Application::new(Desktop::new(false)).into_runtime(
            stylist(Stylesheet::parse(""), 1100., 800., false),
            FixedAdvance,
        );
        let draft = Draft {
            target: None,
            fields: Fields::default(),
            password: Password::Create(Secret::new()),
        };
        worker
            .submit(1, Request::Save(draft, None), rt.sender())
            .unwrap();
        assert_eq!(next(), "started");
        for ticket in 2..18 {
            worker
                .submit(ticket, Request::Search(String::new()), rt.sender())
                .unwrap();
        }
        assert_eq!(
            worker.submit(18, Request::Reopen, rt.sender()),
            Err(Failure::Busy)
        );
        let (revoke, revoked) = mpsc::channel();
        worker.revoke = Some(Box::new(move || {
            let _ = revoke.send(());
        }));
        worker.lock();
        revoked.try_recv().unwrap();
        tx.send(()).unwrap();
        assert_eq!(next(), "cancelled");
        assert_eq!(next(), "locked");
        worker.submit(19, Request::Reopen, rt.sender()).unwrap();
        assert_eq!(next(), "reopened");
        drop(worker);
        assert_eq!(next(), "locked");
    }

    #[test]
    fn host_revokes_a_paused_save_before_the_window_can_process_a_reset() {
        use latticeui::platform::session::{HostState, Monitor};
        use latticeui::view::Action;
        let (monitor, mut host) = Monitor::from_host(HostState::Active);
        let gate = monitor.gate();
        let (events, rx) = mpsc::channel();
        let (tx, resume) = mpsc::channel();
        let next = || rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let model = Desktop::with_vault(
            false,
            vec![Row {
                has_password: false,
                favourite: false,
                revision: 1,
                fields: Fields {
                    name: "Harbor".to_owned(),
                    ..Default::default()
                },
            }],
            PausedVault { events, resume },
        );
        let mut rt = Application::new(model).watch_session(monitor).into_runtime(
            stylist(Stylesheet::parse(""), 1100., 800., false),
            FixedAdvance,
        );
        let prior = rt.sender();
        for id in ["account-0", "edit-login", "save-login"] {
            rt.view_mut().update().unwrap();
            let button = crate::input::node(&rt, id).unwrap();
            rt.apply(vec![Action::Click(button)]);
        }
        assert_eq!(next(), "started");
        host.notify(HostState::Blocked);
        host.notify(HostState::Active);
        assert!(gate.generation().is_none());
        tx.send(()).unwrap();
        assert_eq!(next(), "cancelled");
        assert!(rt.program.saving());
        assert!(rt.advance(Duration::ZERO).session_reset);
        assert!(gate.generation().is_some());
        assert_eq!(next(), "locked");
        assert_eq!(rt.program.entry_count(), 0);
        assert!(rt.program.page.is_none() && !rt.program.editing());
        assert!(prior.send(Msg::Refresh).is_err());
    }

    type Asked = (Box<dyn Fn() -> bool + Send>, Box<dyn FnOnce(bool) + Send>);

    struct Browser(mpsc::Sender<Asked>);

    impl ShellHost for Browser {
        fn capabilities(&self) -> ShellCapabilities {
            capabilities()
        }
        fn open_external_url(
            &mut self,
            _: &str,
            still_wanted: Box<dyn Fn() -> bool + Send>,
            finished: Box<dyn FnOnce(bool) + Send>,
        ) -> Result<(), String> {
            self.0
                .send((still_wanted, finished))
                .map_err(|e| e.to_string())
        }
        fn set_autostart(&mut self, _: bool, _: bool) -> Result<(), String> {
            Ok(())
        }
        fn apply_quick_access_shortcut(&mut self, _: &str) -> Result<(), String> {
            Ok(())
        }
    }

    fn one_login() -> Desktop {
        let (events, _) = mpsc::channel();
        let (_, resume) = mpsc::channel();
        let fields = Fields {
            name: "Harbor".into(),
            website: "https://private.example.test/".into(),
            ..Default::default()
        };
        let harbor = Row {
            has_password: false,
            favourite: false,
            revision: 1,
            fields,
        };
        Desktop::with_vault(false, vec![harbor], PausedVault { events, resume })
    }

    fn click_open_site(rt: &mut latticeui::ui::Runtime<Desktop, FixedAdvance>) {
        for id in ["account-0", "open-website"] {
            rt.view_mut().update().unwrap();
            if let Some(button) = crate::input::node(rt, id) {
                rt.apply(vec![latticeui::view::Action::Click(button)]);
            }
        }
    }

    #[test]
    fn a_link_is_wanted_only_until_sesame_or_the_screen_locks() {
        use latticeui::platform::session::{HostState, Monitor};
        for screen_locks in [false, true] {
            let (browser, opened) = mpsc::channel();
            let (monitor, mut host) = Monitor::from_host(HostState::Active);
            let mut rt = Application::new(one_login())
                .with_shell_host(Browser(browser))
                .watch_session(monitor)
                .into_runtime(
                    stylist(Stylesheet::parse(""), 1100., 800., false),
                    FixedAdvance,
                );
            click_open_site(&mut rt);
            let (still_wanted, finished) = opened.try_recv().unwrap();
            assert!(still_wanted());
            if screen_locks {
                host.notify(HostState::Blocked);
                assert!(!still_wanted());
                host.notify(HostState::Active);
            } else {
                rt.sender().send(Msg::Lock).unwrap();
            }
            rt.advance(Duration::ZERO);
            assert!(!still_wanted());
            finished(false);
            rt.advance(Duration::ZERO);
            assert!(rt.program.integrations.about.link_error.is_none());
        }
    }

    #[test]
    fn a_link_counts_as_opened_only_after_it_was_handed_over() {
        let (browser, asked) = mpsc::channel();
        let mut rt = Application::new(one_login())
            .with_shell_host(Browser(browser))
            .into_runtime(
                stylist(Stylesheet::parse(""), 1100., 800., false),
                FixedAdvance,
            );
        for opens in [false, true] {
            click_open_site(&mut rt);
            let (_, finished) = asked.try_recv().unwrap();
            let about = &rt.program.integrations.about;
            assert!(about.last_opened_url.is_none() && about.link_error.is_none());
            finished(opens);
            rt.advance(Duration::ZERO);
            let about = &rt.program.integrations.about;
            assert_eq!(about.last_opened_url.is_some(), opens);
            assert_eq!(about.link_error.is_none(), opens);
        }
        drop(asked);
        click_open_site(&mut rt);
        assert!(rt.program.integrations.about.link_error.is_some());
    }

    #[cfg(target_os = "linux")]
    mod linux {
        use super::*;
        use crate::integrations::IntegrationMsg;
        use crate::shell_bridge::NativeShellHost;
        use latticeui::ui::{Context, Runtime};
        use std::collections::HashMap;
        use std::fs;
        use std::os::unix::{fs::PermissionsExt, net::UnixStream};
        use std::path::{Path, PathBuf};
        use std::process::{Child, Command};
        use std::time::Instant;
        use zbus::blocking::{MessageIterator, connection::Builder};
        use zbus::zvariant::OwnedValue;

        const FOLDER: &str = "SESAME_TEST_FOLDER";
        const DAEMON: &str = "SESAME_TEST_BUS";
        const PRIVATE: &str = "https://private.example.test/";

        struct Running(Child);

        impl Drop for Running {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }

        struct Folder(PathBuf);

        impl Drop for Folder {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }

        struct Seen {
            portal: Vec<String>,
            browser: String,
            printed: String,
        }

        fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
            let start = Instant::now();
            while !done() {
                assert!(
                    start.elapsed() < Duration::from_secs(10),
                    "{what} took too long"
                );
                thread::sleep(Duration::from_millis(10));
            }
        }

        fn run_app(test: &str, browser_exit: u8) -> Seen {
            let name = format!("sesame-links-{}-{browser_exit}", std::process::id());
            let folder = Folder(std::env::temp_dir().join(name));
            let file = |name: &str| folder.0.join(name);
            fs::create_dir_all(&folder.0).unwrap();
            let address = format!("unix:path={}", file("bus").display());
            let daemon = Command::new("dbus-daemon")
                .args(["--session", "--nofork", "--address", &address])
                .spawn()
                .expect("dbus-daemon must be installed to run this test");
            let daemon = Running(daemon);
            wait_until("starting the bus", || {
                UnixStream::connect(file("bus")).is_ok()
            });
            let portal = Builder::address(address.as_str())
                .and_then(|builder| builder.build())
                .unwrap();
            portal
                .request_name("org.freedesktop.portal.Desktop")
                .unwrap();
            let links = refuse_links(&portal);

            let script = format!(
                "#!/bin/sh\necho \"$1\"\necho \"$1\" >&2\necho \"$1\" >> '{}'\nexit {browser_exit}\n",
                file("browser-links").display()
            );
            fs::write(file("browser"), script).unwrap();
            fs::set_permissions(file("browser"), fs::Permissions::from_mode(0o700)).unwrap();
            let printed = fs::File::create(file("printed")).unwrap();
            let app = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", &format!("worker::tests::linux::{test}")])
                .env_clear()
                .env("PATH", std::env::var_os("PATH").unwrap())
                .env("BROWSER", file("browser"))
                .env("DBUS_SESSION_BUS_ADDRESS", &address)
                .env(FOLDER, &folder.0)
                .env(DAEMON, daemon.0.id().to_string())
                .stdout(printed.try_clone().unwrap())
                .stderr(printed)
                .spawn()
                .unwrap();
            let mut app = Running(app);
            let mut ended = None;
            wait_until("the app", || {
                ended = app.0.try_wait().unwrap();
                ended.is_some()
            });
            let printed = fs::read_to_string(file("printed")).unwrap();
            assert!(ended.unwrap().success(), "{printed}");
            Seen {
                portal: links.try_iter().collect(),
                browser: fs::read_to_string(file("browser-links")).unwrap(),
                printed,
            }
        }

        fn refuse_links(portal: &zbus::blocking::Connection) -> mpsc::Receiver<String> {
            let (asked, links) = mpsc::channel();
            let messages = MessageIterator::from(portal);
            let refusing = portal.clone();
            thread::spawn(move || {
                for message in messages.flatten() {
                    let header = message.header();
                    if header.member().is_some_and(|member| member == "OpenURI") {
                        let body = message.body();
                        let (_, link, _): (&str, &str, HashMap<String, OwnedValue>) =
                            body.deserialize().unwrap();
                        asked.send(link.to_owned()).unwrap();
                        let refusal = "org.freedesktop.portal.Error.Failed";
                        refusing.reply_error(&header, refusal, &()).unwrap();
                    }
                }
            });
            links
        }

        fn signal_bus(name: &str) {
            let command = format!("kill -{name} {}", std::env::var(DAEMON).unwrap());
            let sent = Command::new("sh").args(["-c", &command]).status();
            assert!(sent.unwrap().success());
        }

        fn connections(folder: &Path) -> usize {
            let bus = format!(" {}", folder.join("bus").display());
            let sockets = fs::read_to_string("/proc/net/unix").unwrap();
            sockets.lines().filter(|line| line.ends_with(&bus)).count()
        }

        fn a_link_is_opening() -> bool {
            fs::read_dir("/proc/self/task")
                .unwrap()
                .flatten()
                .filter_map(|task| fs::read_to_string(task.path().join("comm")).ok())
                .any(|name| name.starts_with("lattice-open-"))
        }

        fn sesame() -> Runtime<Desktop, FixedAdvance> {
            let host = NativeShellHost::new("app.example.test", "Sesame", PathBuf::new());
            Application::new(one_login())
                .with_shell_host(host)
                .into_runtime(
                    stylist(Stylesheet::parse(""), 1100., 800., false),
                    FixedAdvance,
                )
        }

        #[test]
        fn a_link_still_connecting_when_sesame_locks_reaches_no_browser() {
            let Some(folder) = std::env::var_os(FOLDER) else {
                let seen = run_app(
                    "a_link_still_connecting_when_sesame_locks_reaches_no_browser",
                    0,
                );
                assert_eq!(seen.portal, ["https://example.test/"]);
                assert_eq!(seen.browser, "https://example.test/\n");
                return;
            };
            let folder = Path::new(&folder);
            let mut rt = sesame();
            signal_bus("STOP");
            let before = connections(folder);
            click_open_site(&mut rt);
            wait_until("connecting", || connections(folder) > before);
            assert!(a_link_is_opening());
            rt.sender().send(Msg::Lock).unwrap();
            rt.advance(Duration::ZERO);
            signal_bus("CONT");
            wait_until("dropping the link", || !a_link_is_opening());
            let allowed = IntegrationMsg::OpenExternalUrl("https://example.test/".into());
            rt.program
                .handle_integration(allowed, &mut Context::default());
            wait_until("the browser", || folder.join("browser-links").exists());
            wait_until("opening the link", || !a_link_is_opening());
        }

        #[test]
        fn a_failing_browser_shows_an_error_and_its_output_stays_hidden() {
            if std::env::var_os(FOLDER).is_none() {
                let seen = run_app(
                    "a_failing_browser_shows_an_error_and_its_output_stays_hidden",
                    1,
                );
                assert_eq!(seen.portal, [PRIVATE]);
                assert!(seen.browser.lines().all(|link| link == PRIVATE));
                assert!(!seen.printed.contains("example.test"));
                return;
            }
            let mut rt = sesame();
            click_open_site(&mut rt);
            wait_until("the error", || {
                rt.advance(Duration::ZERO);
                rt.program.integrations.about.link_error.is_some()
            });
            assert!(rt.program.integrations.about.last_opened_url.is_none());
        }
    }
}
