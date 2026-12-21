use super::*;

#[test]
fn closing_either_end_revokes_permits_even_after_delayed_resume() {
    for close_host in [true, false] {
        let (monitor, mut source) = Monitor::from_host(HostState::Active);
        let gate = monitor.gate();
        assert_eq!(gate.generation(), Some(0));
        if close_host {
            drop(source);
            assert!(monitor.take());
            assert!(monitor.blocked());
        } else {
            drop(monitor);
            source.notify(HostState::Active);
        }
        assert_eq!(gate.generation(), None);
    }
}

#[test]
fn a_coalesced_resume_cannot_clear_a_pending_reset_or_reuse_a_permit() {
    let (monitor, mut source) = Monitor::from_host(HostState::Blocked);
    let gate = monitor.gate();
    assert!(monitor.take() && monitor.blocked());
    source.notify(HostState::Active);
    assert!(monitor.take());
    let before = gate.generation().unwrap();
    source.notify(HostState::Blocked);
    source.notify(HostState::Active);
    assert_eq!(gate.generation(), None);
    assert!(monitor.take());
    assert!(gate.generation().unwrap() > before);
    assert!(!monitor.take());
}
