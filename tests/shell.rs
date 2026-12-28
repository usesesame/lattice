use latticeui::platform::shell::{
    Autostart, AutostartSpec, BLUR_GRACE, BLUR_POINTER_LINGER, BlurStep,
    DEFAULT_QUICK_ACCESS_SHORTCUT, FileFilter, MINIMIZED_LAUNCH_ARG, OpenFileRequest,
    SaveFileRequest, ShellEvent, TrayConfig, TrayMenuAction, UrlPolicy, blur_step, capabilities,
    decode_file_uri, launched_minimized, parse_shortcut, render_macos_launch_agent,
    render_xdg_desktop_entry, strip_query_and_fragment, validate_external_url,
    validate_open_request, validate_save_request,
};
use latticeui::platform::{Event, WindowOptions};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

fn unique_temp_dir(label: &str) -> PathBuf {
    static SEQ: AtomicU64 = AtomicU64::new(1);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("lsi-{label}-{}-{seq}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn external_url_policy_and_query_stripping_protect_launch_boundary() {
    let valid = validate_external_url(
        "https://vault.example.test:8443/login?session=fictional#top",
        UrlPolicy::HttpsOnly,
    )
    .unwrap();
    assert_eq!(
        strip_query_and_fragment(&valid),
        "https://vault.example.test:8443/login"
    );
    assert!(validate_external_url("http://vault.example.test", UrlPolicy::HttpsOnly).is_err());
    assert!(validate_external_url("http://127.0.0.1:8080/", UrlPolicy::Web).is_ok());

    for hostile in [
        "javascript:alert(1)",
        "file:///etc/hosts",
        "https://alice:secret@example.test/",
        "https://example.test/path with space",
        "https://example.test/a\nb",
        "https://example.test\\smb",
    ] {
        assert!(validate_external_url(hostile, UrlPolicy::Web).is_err());
    }
}

#[test]
fn file_dialog_validation_and_uri_decoding_reject_traversal_and_remote_uris() {
    let open = OpenFileRequest {
        title: "Choose an encrypted backup".into(),
        filters: vec![FileFilter::new("Sesame backup", &["sesame"])],
    };
    assert!(validate_open_request(&open).is_ok());

    let save = SaveFileRequest {
        title: "Save encrypted backup".into(),
        suggested_name: Some("sesame-backup-2026-12-20.sesame".into()),
        filters: vec![FileFilter::new("Sesame backup", &["sesame"])],
    };
    assert!(validate_save_request(&save).is_ok());

    let bad_save = SaveFileRequest {
        suggested_name: Some("../escape.sesame".into()),
        ..save
    };
    assert!(validate_save_request(&bad_save).is_err());

    assert_eq!(
        decode_file_uri("file:///tmp/sesame%20export.csv").unwrap(),
        PathBuf::from("/tmp/sesame export.csv")
    );
    assert!(decode_file_uri("file://evil.example/share/a.csv").is_err());
    assert!(decode_file_uri("file:///tmp/a%00b.csv").is_err());
}

#[cfg(unix)]
#[test]
fn single_instance_handoff_delivers_show_and_quick_access_signals() {
    use latticeui::platform::shell::{ActivationKind, SingleInstance, SingleInstanceRole};
    use std::sync::mpsc;
    use std::time::Duration;

    let dir = unique_temp_dir("single");
    let (tx, rx) = mpsc::channel();
    let first = SingleInstance::acquire(
        "dev.sesame.integration",
        Some(&dir),
        ActivationKind::Show,
        move |kind| {
            let _ = tx.send(kind);
        },
    )
    .unwrap();
    let SingleInstanceRole::Primary(guard) = first else {
        panic!("first acquire must be primary");
    };

    for expected in [ActivationKind::Show, ActivationKind::QuickAccess] {
        let role = SingleInstance::acquire("dev.sesame.integration", Some(&dir), expected, |_| {})
            .unwrap();
        assert!(matches!(role, SingleInstanceRole::Secondary));
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), expected);
    }

    drop(guard);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn autostart_renders_escaped_entries_and_detects_minimized_arg() {
    assert!(launched_minimized(["sesame", MINIMIZED_LAUNCH_ARG]));
    assert!(!launched_minimized(["sesame", "--help"]));

    let spec = AutostartSpec {
        app_id: "dev.sesame.integration".into(),
        name: "Sesame Vault".into(),
        executable: PathBuf::from("/opt/Sesame Vault/sesame"),
        args: vec![MINIMIZED_LAUNCH_ARG.into()],
    };
    let xdg = render_xdg_desktop_entry(&spec).unwrap();
    assert!(xdg.contains("Exec=\"/opt/Sesame Vault/sesame\" \"--minimized\"\n"));
    let mac = render_macos_launch_agent(&spec).unwrap();
    assert!(mac.contains("<string>/opt/Sesame Vault/sesame</string>"));

    let dir = unique_temp_dir("autostart");
    let mgr = Autostart::in_dir(dir.clone());
    assert!(!mgr.is_enabled(&spec.app_id).unwrap());
    mgr.enable(&spec).unwrap();
    assert!(mgr.is_enabled(&spec.app_id).unwrap());
    mgr.disable(&spec.app_id).unwrap();
    assert!(!mgr.is_enabled(&spec.app_id).unwrap());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn shortcut_blur_tray_and_window_shell_boundaries_hold() {
    let sc = parse_shortcut(DEFAULT_QUICK_ACCESS_SHORTCUT).unwrap();
    assert_eq!(sc.to_xdg_trigger(), "CTRL+ALT+s");
    assert!(parse_shortcut("A").is_err());

    assert_eq!(blur_step(BLUR_GRACE, false, true, false), BlurStep::Hide);
    assert_eq!(blur_step(BLUR_GRACE, false, true, true), BlurStep::Wait);
    assert_eq!(
        blur_step(BLUR_POINTER_LINGER, false, true, true),
        BlurStep::Hide
    );

    let tray = TrayConfig {
        app_id: "dev.sesame.integration".into(),
        title: "Sesame".into(),
        tooltip: "Sesame local vault".into(),
        ..TrayConfig::default()
    };
    assert!(tray.validate().is_ok());
    assert_eq!(
        TrayMenuAction::from_id("sesame.lock")
            .unwrap()
            .into_shell_event(),
        ShellEvent::TrayLock
    );

    assert!(!Event::Shell(ShellEvent::TrayLock).is_session_input());
    assert!(!Event::Shell(ShellEvent::TrayQuit).is_session_input());
    assert!(!Event::Shell(ShellEvent::Activate).is_session_input());
    assert!(Event::Shell(ShellEvent::QuickAccess).is_session_input());

    let opts = WindowOptions::new("Sesame", "dev.sesame.integration", 1000, 760);
    assert!(!opts.start_minimized);

    let caps = capabilities();
    assert!(caps.single_instance);
    assert!(caps.minimized_startup);
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    {
        assert!(caps.file_dialogs);
        assert!(caps.autostart);
        assert!(caps.system_tray);
        assert!(caps.global_shortcuts);
    }
}
