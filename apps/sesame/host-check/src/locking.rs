use super::*;
use host::{Clipboard, Host, Pause, Phase};
use sesame_app::application::{
    breach_scan::start_breach_scan_in_state,
    browser_fill::{ApprovalDecision, NormalizedOrigin},
    browser_fill_broker::ApprovalRequest,
    reveal::copy_item_field_in_state,
    terminal_allowances::{TerminalKey, TerminalOrigin},
};
use sesame_native_ui::Msg;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};

struct Pending {
    epoch: u64,
    revision: u64,
    terminal: TerminalOrigin,
    cancelled: Arc<AtomicBool>,
    approval: mpsc::Receiver<ApprovalDecision>,
}

impl Pending {
    fn start(seed: &Seed) -> Self {
        let host = seed.host.as_ref();
        let state = &host.state;
        let epoch = state.session_epoch();
        host.presence.require(epoch).unwrap();
        copy_item_field_in_state(
            state,
            &host.presence,
            host,
            &seed.id,
            "login",
            "password",
            None,
        )
        .unwrap();
        assert!(
            matches!(&host.clipboard.lock().unwrap().contents, Clipboard::Armed(value) if value.as_str() == seed.secret.as_str())
        );
        let scan = start_breach_scan_in_state(state, &host.presence, &host.scan)
            .unwrap()
            .run
            .unwrap();
        assert!(!scan.cancel.load(Ordering::Acquire));
        let terminal = TerminalOrigin {
            key: Some(TerminalKey::controlling(5, 6, 7)),
            ..Default::default()
        };
        let revision = host.terminal.revision();
        assert!(host.terminal.grant(&terminal, epoch, revision));
        assert!(host.terminal.covers(&terminal, epoch));
        let (_, _, approval) = host
            .approvals
            .begin(
                &random_id(),
                NormalizedOrigin::from_request("https://bay.example").unwrap(),
                epoch,
                ApprovalRequest::Fill {
                    candidate_ids: [seed.id.clone()].into(),
                },
            )
            .unwrap();
        Self {
            epoch,
            revision,
            terminal,
            cancelled: scan.cancel,
            approval,
        }
    }

    fn assert_revoked(&self, host: &Host) {
        assert!(host.presence.require(self.epoch).is_err());
        assert!(host.copy_secret(Zeroizing::new(random_id()), None).is_err());
        assert!(!matches!(
            host.clipboard.lock().unwrap().contents,
            Clipboard::Armed(_)
        ));
        assert!(self.cancelled.load(Ordering::Acquire));
        assert!(matches!(
            self.approval.try_recv(),
            Ok(ApprovalDecision::Denied)
        ));
        assert!(!host.terminal.covers(&self.terminal, self.epoch));
        assert!(
            !host
                .terminal
                .grant(&self.terminal, self.epoch, self.revision)
        );
    }
}

#[derive(PartialEq)]
enum Trigger {
    Manual,
    Desktop,
    Application,
}

fn interrupt(phase: Phase, trigger: Trigger) {
    let (mut f, seed) = seed();
    let (reached, paused) = mpsc::channel();
    let (release, wait_for_resume) = mpsc::channel();
    f.pause = Some(Pause {
        phase,
        reached,
        resume: wait_for_resume,
    });
    let host = f.host.clone();
    let mut external = f.second_editor();
    let (mut w, mut source) = window(f, false);
    let resume = release;
    open_editor(&mut w, &seed);
    let pending = Pending::start(&seed);
    let before = seed.bytes();
    let notifications = host.notifications.load(Ordering::Acquire);
    let previous = w.runtime.sender();
    let next = Zeroizing::new(random_id());
    set(&mut w, "login-title", "Saved");
    set(&mut w, "login-password", &next);
    click(&mut w, "save-login");
    set(&mut w, "confirm-password", &seed.pwd);
    click(&mut w, "confirm-save");
    assert!(w.runtime.program.saving());
    paused.recv_timeout(Duration::from_secs(15)).unwrap();
    host.presence.require(pending.epoch).unwrap();
    match trigger {
        Trigger::Application => {
            let (done, locked) = mpsc::channel();
            let lock = std::thread::spawn(move || {
                external.lock();
                let _ = done.send(());
            });
            locked
                .recv_timeout(Duration::from_secs(3))
                .expect("the application lock waited for the paused save");
            lock.join().unwrap();
            assert!(host.presence.require(pending.epoch).is_err());
        }
        Trigger::Manual => previous.send(Msg::Lock).unwrap(),
        Trigger::Desktop => {
            source.notify(HostState::Blocked);
            assert!(host.presence.require(pending.epoch).is_err());
            assert!(pending.cancelled.load(Ordering::Acquire));
            source.notify(HostState::Active);
        }
    }
    assert!(w.runtime.advance(Duration::ZERO).session_reset);
    assert!(!w.runtime.program.saving() && !w.runtime.program.editing());
    assert_eq!(w.runtime.program.entry_count(), 0);
    assert!(previous.send(Msg::Refresh).is_err());
    pending.assert_revoked(&host);
    assert_eq!(
        host.notifications.load(Ordering::Acquire),
        notifications + usize::from(trigger == Trigger::Application)
    );
    submit(&mut w, seed.pwd.as_str().into());
    assert!(node(&w, "cancel-unlock").is_some());
    resume.send(()).unwrap();
    opened(&mut w, &seed);
    assert!(host.notifications.load(Ordering::Acquire) > notifications);
    assert!(!w.runtime.program.editing());
    assert!(previous.send(Msg::Lock).is_err());
    let committed = phase == Phase::AfterCommit;
    assert_eq!(before != seed.bytes(), committed);
    assert_eq!(
        w.runtime.program.entry_title(0),
        Some(if committed { "Saved" } else { "Northwind" })
    );
    let state = &host.state;
    assert_ne!(state.session_epoch(), pending.epoch);
    assert!(host.presence.require(pending.epoch).is_err());
    host.presence.require(state.session_epoch()).unwrap();
    seed.check_password(if committed { &next } else { &seed.secret });
}

#[test]
fn desktop_lock_before_write_cancels_the_confirmed_edit() {
    interrupt(Phase::BeforeWrite, Trigger::Desktop);
}

#[test]
fn manual_lock_before_write_revokes_access_while_the_worker_is_busy() {
    interrupt(Phase::BeforeWrite, Trigger::Manual);
}

#[test]
fn a_committed_save_cannot_reply_to_the_next_session() {
    interrupt(Phase::AfterCommit, Trigger::Desktop);
}

#[test]
fn a_host_lock_resets_the_window_and_preserves_a_replaced_clipboard() {
    let (f, seed) = seed();
    let mut external = f.second_editor();
    let host = f.host.clone();
    let (mut w, _source) = window(f, true);
    open_editor(&mut w, &seed);
    let pending = Pending::start(&seed);
    host.clipboard.lock().unwrap().contents = Clipboard::External;
    external.lock();
    assert!(w.runtime.advance(Duration::ZERO).session_reset);
    assert!(external.refresh().is_err());
    assert!(!w.runtime.program.editing());
    assert_eq!(w.runtime.program.entry_count(), 0);
    pending.assert_revoked(&host);
    external.lock();
    assert!(matches!(
        host.clipboard.lock().unwrap().contents,
        Clipboard::External
    ));
    open_editor(&mut w, &seed);
    let pending = Pending::start(&seed);
    w.runtime.shutdown();
    pending.assert_revoked(&host);
    assert!(matches!(
        host.clipboard.lock().unwrap().contents,
        Clipboard::Empty
    ));
}

#[test]
fn losing_the_host_revokes_access_before_the_next_window_update() {
    let (f, seed) = seed();
    let (mut w, source) = window(f, false);
    open_editor(&mut w, &seed);
    let pending = Pending::start(&seed);
    drop(source);
    pending.assert_revoked(&seed.host);
    assert!(w.runtime.advance(Duration::ZERO).session_reset);
    assert_eq!(w.runtime.program.entry_count(), 0);
    submit(&mut w, seed.pwd.as_str().into());
    assert_eq!(w.runtime.program.entry_count(), 0);
    assert!(node(&w, "cancel-unlock").is_none());
}

#[test]
fn application_lock_can_interrupt_a_paused_save() {
    interrupt(Phase::BeforeWrite, Trigger::Application);
}
