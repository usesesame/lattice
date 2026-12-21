use super::*;
use crate::platform::session::{HostState, Monitor};

fn setup() -> (Monitor, crate::platform::session::HostSession, Watch) {
    let (monitor, source) = Monitor::from_host(HostState::Active);
    let watch = Watch::new(monitor.gate());
    (monitor, source, watch)
}

#[test]
fn unlock_and_wake_must_each_clear_their_own_hold_and_verify_session() {
    let (monitor, _source, watch) = setup();
    watch.event(SessionEvent::ScreenLocked);
    watch.event(SessionEvent::WillSleep);
    watch.event(SessionEvent::ScreenUnlocked);
    watch.refresh(|| panic!("still sleeping")).unwrap();
    assert!(monitor.take() && monitor.blocked());

    watch.event(SessionEvent::DidWake);
    watch.refresh(|| Ok(false)).unwrap();
    assert!(monitor.take() && monitor.blocked());

    watch.refresh(|| Ok(true)).unwrap();
    assert!(monitor.take() && !monitor.blocked());
    watch.refresh(|| Ok(true)).unwrap();
    assert!(!monitor.take());
}

#[test]
fn display_sleep_console_switch_and_reentrant_lock_cannot_reuse_old_sample() {
    let (monitor, _source, watch) = setup();
    watch.event(SessionEvent::ScreensDidSleep);
    watch.event(SessionEvent::SessionResigned);
    watch.event(SessionEvent::ScreensDidWake);
    watch
        .refresh(|| panic!("still resigned from console"))
        .unwrap();
    assert!(monitor.take() && monitor.blocked());

    watch.event(SessionEvent::SessionBecameActive);
    watch
        .refresh(|| {
            watch.event(SessionEvent::ScreenLocked);
            Ok(true)
        })
        .unwrap();
    assert!(watch.is_dirty());
    assert!(monitor.take() && monitor.blocked());

    watch.event(SessionEvent::ScreenUnlocked);
    watch.refresh(|| Ok(true)).unwrap();
    assert!(monitor.blocked() && monitor.take() && !monitor.blocked());
}

#[test]
fn spoofed_unlock_cannot_open_gate_when_windowserver_reports_locked() {
    let (monitor, _source, watch) = setup();
    watch.event(SessionEvent::ScreenLocked);
    assert!(monitor.take() && monitor.blocked());

    watch.event(SessionEvent::ScreenUnlocked);
    watch.refresh(|| Ok(false)).unwrap();
    assert!(monitor.take() && monitor.blocked());
}

#[test]
fn concurrent_lock_during_unblocking_refresh_never_reopens_gate() {
    use std::sync::{Arc, Barrier};

    for _ in 0..32 {
        let (monitor, _source) = Monitor::from_host(HostState::Active);
        let watch = Arc::new(Watch::new(monitor.gate()));
        watch.event(SessionEvent::ScreenLocked);
        watch.event(SessionEvent::ScreenUnlocked);
        assert!(monitor.take() && monitor.blocked());

        let entered = Arc::new(Barrier::new(2));
        let locked = Arc::new(Barrier::new(2));
        let watch_bg = watch.clone();
        let entered_bg = entered.clone();
        let locked_bg = locked.clone();
        let handle = std::thread::spawn(move || {
            entered_bg.wait();
            watch_bg.event(SessionEvent::ScreenLocked);
            locked_bg.wait();
        });

        watch
            .refresh(|| {
                entered.wait();
                locked.wait();
                Ok(true)
            })
            .unwrap();
        handle.join().unwrap();

        assert!(watch.is_dirty());
        assert!(monitor.blocked());
        assert!(monitor.take());
        assert!(monitor.blocked());
        watch
            .refresh(|| panic!("locked hold must remain active"))
            .unwrap();
        assert!(monitor.blocked());
    }
}

#[test]
fn missed_lock_failed_query_and_power_off_revoke_permits() {
    for case in 0..2 {
        let (monitor, _source, watch) = setup();
        watch.refresh(|| Ok(false)).unwrap();
        assert!(monitor.take() && monitor.blocked());
        match case {
            0 => watch.event(SessionEvent::WillPowerOff),
            _ => assert!(
                watch
                    .refresh(|| Err(io::Error::other("unavailable")))
                    .is_err()
            ),
        }
        watch.event(SessionEvent::ScreenUnlocked);
        watch.refresh(|| Ok(true)).unwrap();
        assert!(monitor.take() && monitor.blocked());
    }
}

#[test]
fn session_dictionary_decoding_and_notification_classification_are_strict() {
    assert!(decode_session_state(Some(true), None).unwrap());
    assert!(decode_session_state(Some(true), Some(false)).unwrap());
    assert!(!decode_session_state(Some(true), Some(true)).unwrap());
    assert!(!decode_session_state(Some(false), None).unwrap());
    assert!(!decode_session_state(None, None).unwrap());

    assert_eq!(
        classify_notification("com.apple.screenIsLocked"),
        Some(SessionEvent::ScreenLocked)
    );
    assert_eq!(
        classify_notification("com.apple.screenIsUnlocked"),
        Some(SessionEvent::ScreenUnlocked)
    );
    assert_eq!(
        classify_notification("NSWorkspaceWillSleepNotification"),
        Some(SessionEvent::WillSleep)
    );
    assert_eq!(
        classify_notification("NSWorkspaceDidWakeNotification"),
        Some(SessionEvent::DidWake)
    );
    assert_eq!(
        classify_notification("NSWorkspaceScreensDidSleepNotification"),
        Some(SessionEvent::ScreensDidSleep)
    );
    assert_eq!(
        classify_notification("NSWorkspaceScreensDidWakeNotification"),
        Some(SessionEvent::ScreensDidWake)
    );
    assert_eq!(
        classify_notification("NSWorkspaceSessionDidResignActiveNotification"),
        Some(SessionEvent::SessionResigned)
    );
    assert_eq!(
        classify_notification("NSWorkspaceSessionDidBecomeActiveNotification"),
        Some(SessionEvent::SessionBecameActive)
    );
    assert_eq!(
        classify_notification("NSWorkspaceWillPowerOffNotification"),
        Some(SessionEvent::WillPowerOff)
    );
    assert_eq!(classify_notification("com.example.unrelated"), None);

    assert!(iokit_requires_power_ack(IOKIT_CAN_SYSTEM_SLEEP));
    assert!(iokit_requires_power_ack(IOKIT_SYSTEM_WILL_SLEEP));
    assert!(!iokit_requires_power_ack(IOKIT_SYSTEM_HAS_POWERED_ON));
    assert_eq!(classify_iokit_power_message(IOKIT_CAN_SYSTEM_SLEEP), None);
    assert_eq!(
        classify_iokit_power_message(IOKIT_SYSTEM_WILL_SLEEP),
        Some(SessionEvent::WillSleep)
    );
    assert_eq!(
        classify_iokit_power_message(IOKIT_SYSTEM_WILL_NOT_SLEEP),
        Some(SessionEvent::DidWake)
    );
    assert_eq!(
        classify_iokit_power_message(IOKIT_SYSTEM_HAS_POWERED_ON),
        Some(SessionEvent::DidWake)
    );
}
