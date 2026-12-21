use super::*;
use crate::platform::session::HostState;

fn setup() -> (Monitor, HostSession, Watch) {
    let (monitor, source) = Monitor::from_host(HostState::Active);
    let watch = Watch::new(4, monitor.gate());
    (monitor, source, watch)
}

#[test]
fn unlock_and_resume_must_each_clear_their_own_block_and_verify_windows() {
    let (monitor, _source, watch) = setup();
    watch.message(WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK as usize, 5);
    watch.message(WM_POWERBROADCAST, PBT_APMPOWERSTATUSCHANGE as usize, 0);
    assert!(!monitor.take());
    watch.message(WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK as usize, 4);
    watch.message(WM_POWERBROADCAST, PBT_APMSUSPEND as usize, 0);
    watch.message(WM_WTSSESSION_CHANGE, WTS_SESSION_UNLOCK as usize, 4);
    watch.refresh(|_| panic!("still asleep")).unwrap();
    assert!(monitor.take() && monitor.blocked());
    watch.message(WM_POWERBROADCAST, PBT_APMRESUMEAUTOMATIC as usize, 0);
    watch
        .refresh(|id| {
            assert_eq!(id, 4);
            Ok(false)
        })
        .unwrap();
    assert!(monitor.take() && monitor.blocked());
    watch.refresh(|_| Ok(true)).unwrap();
    assert!(monitor.take() && !monitor.blocked());
    watch.refresh(|_| Ok(true)).unwrap();
    assert!(!monitor.take());
}

#[test]
fn a_reconnect_or_reentrant_lock_cannot_reuse_an_old_sample() {
    let (monitor, _source, watch) = setup();
    watch.message(WM_WTSSESSION_CHANGE, WTS_REMOTE_DISCONNECT as usize, 4);
    watch.message(WM_WTSSESSION_CHANGE, WTS_SESSION_UNLOCK as usize, 4);
    watch.refresh(|_| panic!("still disconnected")).unwrap();
    assert!(monitor.take() && monitor.blocked());
    watch.message(WM_WTSSESSION_CHANGE, WTS_CONSOLE_CONNECT as usize, 4);
    watch
        .refresh(|_| {
            watch.message(WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK as usize, 4);
            Ok(true)
        })
        .unwrap();
    assert!(monitor.take() && monitor.blocked());
    watch.message(WM_WTSSESSION_CHANGE, WTS_SESSION_UNLOCK as usize, 4);
    watch.refresh(|_| Ok(true)).unwrap();
    assert!(monitor.blocked() && monitor.take() && !monitor.blocked());
}

#[test]
fn missed_lock_failed_query_and_session_end_revoke_permits() {
    for case in 0..3 {
        let (monitor, _source, watch) = setup();
        watch.refresh(|_| Ok(false)).unwrap();
        assert!(monitor.take() && monitor.blocked());
        match case {
            0 => watch.message(WM_WTSSESSION_CHANGE, WTS_SESSION_LOGOFF as usize, 4),
            1 => watch.message(WM_ENDSESSION, 1, 0),
            _ => assert!(
                watch
                    .refresh(|_| Err(io::Error::other("unavailable")))
                    .is_err()
            ),
        }
        watch.message(WM_WTSSESSION_CHANGE, WTS_SESSION_UNLOCK as usize, 4);
        watch.refresh(|_| Ok(true)).unwrap();
        assert!(monitor.take() && monitor.blocked());
    }
}
