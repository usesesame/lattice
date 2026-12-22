#![cfg(test)]
use latticeui::{
    platform::{App, Event, Key, KeyEvent, session::HostState},
    secret::Secret,
};
mod host;
mod locking;
use host::Fixture;
use sesame_app::application::DesktopEffects;
use sesame_app::{application, release::ReleasePresence, vault::random_id};
use sesame_native_ui::backend::{Draft, Failure, Password, RecordVault};
use sesame_native_ui::{Application, Window, load, stylist};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

fn window(fixture: Fixture, dark: bool) -> (Window, host::Session) {
    let assets = load(Path::new("desktop")).unwrap();
    assert!(assets.font_warnings.is_empty());
    let (monitor, host) = fixture.host.monitor();
    let mut w = Application::locked_records(dark, fixture, monitor)
        .window(stylist(assets.sheet, 1100., 750., dark), assets.text);
    w.runtime.view_mut().update().unwrap();
    (w, host)
}

#[test]
fn first_item_action_is_centered_in_the_empty_vault() {
    for width in [320., 390., 1260.] {
        let assets = load(Path::new("desktop")).unwrap();
        let desktop = sesame_native_ui::Desktop::overview(false, width > 960., 0);
        let mut w = Application::new(desktop)
            .window(stylist(assets.sheet, width, 844., false), assets.text);
        w.runtime.view_mut().update().unwrap();
        let button = node(&w, "add-item").unwrap();
        let view = w.runtime.view();
        let panel = view
            .doc
            .ancestors(button)
            .find(|&n| {
                view.doc
                    .element(n)
                    .is_some_and(|e| e.has_class("empty-workspace"))
            })
            .unwrap();
        let center = |n| {
            let rect = view.frame().unwrap().layout.get(n).unwrap().border_box;
            rect.x + rect.width * 0.5
        };
        assert!(
            (center(button) - center(panel)).abs() <= 1.,
            "width {width}"
        );
    }
}

#[test]
fn hover_reuses_layout_respects_motion_preferences_and_preserves_clicks() {
    use latticeui::{
        dom::State,
        platform::Button,
        raster::Canvas,
        style::value::Rgba,
    };
    use sesame_native_ui::{Desktop, Page};
    for reduced in [false, true] {
        let assets = load(Path::new("desktop")).unwrap();
        let mut style = stylist(assets.sheet, 1280., 820., false);
        style.env.reduced_motion = reduced;
        let mut w =
            Application::new(Desktop::overview(false, true, 2000)).window(style, assets.text);
        let mut c = Canvas::new(1280, 820, 1., Rgba::WHITE);
        for _ in 0..2 {
            w.runtime.advance(Duration::from_secs(1));
            w.draw(&mut c);
        }
        let nav = node(&w, "nav-security").unwrap();
        let center = |w: &Window, n| {
            let b = w
                .runtime
                .view()
                .frame()
                .unwrap()
                .layout
                .get(n)
                .unwrap()
                .border_box;
            Event::PointerMoved {
                x: b.x + b.width * 0.5,
                y: b.y + b.height * 0.5,
            }
        };
        let nav_center = center(&w, nav);
        w.event(&nav_center);
        w.draw(&mut c);
        assert!(w.runtime.view().doc.state(nav).contains(State::HOVER));
        assert_eq!(w.runtime.view().motion().transition_count() > 0, !reduced);
        w.runtime.advance(Duration::from_millis(45));
        w.draw(&mut c);
        assert_eq!(w.runtime.view().motion().transition_count() > 0, !reduced);
        let doc = &w.runtime.view().doc;
        let row = doc
            .descendants(doc.root())
            .into_iter()
            .find(|&n| {
                doc.element(n)
                    .is_some_and(|e| e.has_class("entry-row-main"))
            })
            .unwrap();
        w.event(&center(&w, row));
        w.draw(&mut c);
        assert!(w.runtime.view().doc.state(row).contains(State::HOVER));
        let frame = w.runtime.view().frame().unwrap();
        assert!(frame.layout_reused);
        assert!(
            frame.styles.restyled() < 64,
            "hover restyled {} nodes",
            frame.styles.restyled()
        );
        w.event(&Event::PointerLeft);
        w.draw(&mut c);
        assert!(!w.runtime.view().doc.state(row).contains(State::HOVER));
        w.runtime.advance(Duration::from_secs(1));
        w.draw(&mut c);
        assert_eq!(w.runtime.view().motion().transition_count(), 0);
        w.event(&nav_center);
        for pressed in [true, false] {
            w.event(&Event::PointerButton {
                button: Button::Left,
                pressed,
            });
        }
        assert_eq!(w.runtime.program.page(), Some(Page::Security));
    }
}

fn submit(w: &mut Window, pwd: Secret) {
    w.event(&Event::Key(KeyEvent {
        key: Key::Char('v'),
        pressed: true,
        repeat: false,
        text: None,
        modifiers: latticeui::platform::Modifiers {
            ctrl: true,
            ..Default::default()
        },
    }));
    w.event(&Event::Pasted(pwd));
    w.event(&Event::Key(KeyEvent {
        key: Key::Enter,
        pressed: true,
        repeat: false,
        text: None,
        modifiers: Default::default(),
    }));
}

fn wait(w: &mut Window, id: &str) {
    until(w, id, |w| node(w, id).is_some());
}

fn until_mut(w: &mut Window, label: &str, mut done: impl FnMut(&mut Window) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        w.runtime.advance(Duration::from_millis(5));
        w.runtime.view_mut().update().unwrap();
        if done(w) {
            return;
        }
        assert!(Instant::now() < deadline, "missing {label}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn until(w: &mut Window, label: &str, done: impl Fn(&Window) -> bool) {
    until_mut(w, label, |w| done(w));
}

fn node(w: &Window, id: &str) -> Option<usize> {
    let d = &w.runtime.view().doc;
    d.descendants(d.root())
        .into_iter()
        .find(|&n| d.element(n).is_some_and(|e| e.id.as_deref() == Some(id)))
}

fn activate(w: &mut Window, id: &str, action: latticeui::platform::AccessAction) {
    let n = node(w, id).unwrap_or_else(|| panic!("missing {id}"));
    let target = w.runtime.view().doc.handle(n).unwrap().generation();
    w.accessibility("Fixture", true);
    w.event(&Event::Access(latticeui::platform::AccessRequest {
        target,
        action,
    }));
    w.runtime.view_mut().update().unwrap();
}

fn click(w: &mut Window, id: &str) {
    activate(w, id, latticeui::platform::AccessAction::Click)
}

fn set(w: &mut Window, id: &str, input: &str) {
    activate(
        w,
        id,
        latticeui::platform::AccessAction::SetValue(input.into()),
    )
}

fn save(w: &mut Window, id: &str) {
    click(w, id);
    assert!(w.runtime.program.saving());
    until(w, "save reply", |w| !w.runtime.program.saving());
}

struct Seed {
    host: std::sync::Arc<host::Host>,
    pwd: Zeroizing<String>,
    recovery_kit: Zeroizing<String>,
    secret: Zeroizing<String>,
    id: String,
    path: PathBuf,
}

impl Seed {
    fn bytes(&self) -> Vec<u8> {
        std::fs::read(&self.path).unwrap()
    }

    fn check_password(&self, expected: &str) {
        let state = &self.host.state;
        let presence = ReleasePresence::default();
        presence.set_strict_secret_presence(true);
        presence.grant_with_password_in(state, &self.pwd).unwrap();
        let actual =
            application::logins::reveal_login_secret_in_state(state, &presence, &self.id).unwrap();
        assert!(actual.as_str() == expected);
    }
}

fn seed_with(f: Fixture) -> (Fixture, Seed) {
    let state = &f.host.state;
    let pwd = Zeroizing::new(random_id());
    let setup =
        application::unlock::create_vault_in_state(state, f.host.as_ref(), pwd.clone()).unwrap();
    let recovery_kit = Zeroizing::new(setup.recovery_kit);
    application::unlock::complete_recovery_setup_in_state(state, recovery_kit.clone()).unwrap();
    let folders = application::logins::create_folder_in_state(state, "Reading").unwrap();
    state.lock_for_lifecycle().unwrap();
    application::lifecycle::unlock_vault_in_state(
        state,
        &f.host.presence,
        f.host.as_ref(),
        pwd.clone(),
    )
    .unwrap();
    let secret = Zeroizing::new(random_id());
    let mut input = sesame_app::test_support::login_input(None, "https://bay.example", &secret);
    input.email = "alex@example.test".into();
    input.recovery_email = "recovery@example.test".into();
    input.backup_codes.push(random_id());
    input.urls.push("https://orders.bay.example".into());
    input.folder_id = Some(
        folders
            .folders
            .iter()
            .find(|f| f.name == "Reading")
            .unwrap()
            .id
            .clone(),
    );
    input.tags.push("orchard".to_string());
    let saved = application::logins::save_login_in_state(state, &f.host.presence, input).unwrap();
    let path = f.host.vault_path().unwrap();
    let host = f.host.clone();
    (
        f,
        Seed {
            host,
            pwd,
            recovery_kit,
            secret,
            id: saved.id,
            path,
        },
    )
}

fn seed() -> (Fixture, Seed) {
    seed_with(Fixture::new())
}

fn opened(w: &mut Window, seed: &Seed) {
    wait(w, "account-0");
    seed.host.watch(w);
}

fn open_editor(w: &mut Window, seed: &Seed) {
    submit(w, seed.pwd.as_str().into());
    opened(w, seed);
    click(w, "account-0");
    click(w, "edit-login");
    assert!(
        w.runtime
            .view()
            .field(node(w, "login-password").unwrap())
            .unwrap()
            .value()
            .is_empty()
    );
}

#[test]
fn edit_lock_and_open_from_disk() {
    let (mut f, seed) = seed();
    assert!(f.search("orchard").unwrap() == [seed.id.clone()]);
    let (mut w, mut host) = window(f, false);
    let locked = || application::records::vault_snapshot_in_state(&seed.host.state).is_err();
    assert!(locked());
    submit(&mut w, random_id().into());
    wait(&mut w, "unlock-error");
    assert!(locked() && w.runtime.program.entry_count() == 0);
    open_editor(&mut w, &seed);
    set(&mut w, "login-username", "reader");
    set(&mut w, "login-notes", "Library account");
    set(&mut w, "login-title", "Harbor");
    save(&mut w, "save-login");
    assert!(
        !w.runtime.program.editing(),
        "The authenticated host refused the edit"
    );
    assert_eq!(w.runtime.program.selected_title(), Some("Harbor"));
    host.notify(HostState::Blocked);
    host.notify(HostState::Active);
    assert!(w.runtime.advance(Duration::ZERO).session_reset);
    assert_eq!(w.runtime.program.entry_count(), 0);
    let deadline = Instant::now() + Duration::from_secs(3);
    while !locked() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
    submit(&mut w, seed.pwd.as_str().into());
    opened(&mut w, &seed);
    assert_eq!(w.runtime.program.entry_title(0), Some("Harbor"));
    let state = &seed.host.state;
    let card = application::records::login_card_in_state(state, &seed.id).unwrap();
    assert_eq!(card.username, "reader");
    assert_eq!(card.notes.as_deref(), Some("Library account"));
    assert_eq!(
        card.urls,
        ["https://bay.example", "https://orders.bay.example"]
    );
    assert_eq!(card.email, "alex@example.test");
    assert_eq!(
        card.recovery_email.as_deref(),
        Some("recovery@example.test")
    );
    assert_eq!(card.backup_code_count, 1);
    assert_eq!(card.folder, "Reading");
    assert_eq!(card.tags, ["orchard"]);
    seed.check_password(&seed.secret);
}

fn draft(f: &mut Fixture) -> Draft<String, String> {
    let record = f.refresh().unwrap().records.pop().unwrap();
    Draft {
        target: Some((record.id, record.row.revision)),
        fields: record.row.fields,
        password: Password::Unchanged,
    }
}

#[test]
fn stale_save_keeps_the_draft_and_reopening_uses_the_winning_revision() {
    let (f, seed) = seed();
    let mut writer = f.second_editor();
    let (mut w, _host) = window(f, true);
    open_editor(&mut w, &seed);
    set(&mut w, "login-title", "Draft");
    let mut edit = draft(&mut writer);
    edit.fields.name = "Newer".into();
    writer.save(edit, None, &|| true).unwrap();
    let before = seed.bytes();
    save(&mut w, "save-login");
    assert!(w.runtime.program.editing() && node(&w, "login-error").is_some());
    assert!(before == seed.bytes());
    until(&mut w, "winning revision", |w| {
        w.runtime.program.entry_title(0) == Some("Newer")
    });
    assert_eq!(
        w.runtime
            .view()
            .field(node(&w, "login-title").unwrap())
            .unwrap()
            .value(),
        "Draft"
    );
    click(&mut w, "cancel-login");
    click(&mut w, "discard");
    click(&mut w, "edit-login");
    assert_eq!(
        w.runtime
            .view()
            .field(node(&w, "login-title").unwrap())
            .unwrap()
            .value(),
        "Newer"
    );
    set(&mut w, "login-title", "Resolved");
    save(&mut w, "save-login");
    assert_eq!(w.runtime.program.selected_title(), Some("Resolved"));
    assert_eq!(draft(&mut writer).fields.name, "Resolved");
}

#[test]
fn password_replacement_requires_fresh_confirmation() {
    let (f, seed) = seed();
    let (mut w, _host) = window(f, false);
    open_editor(&mut w, &seed);
    let before = seed.bytes();
    let next = Zeroizing::new(random_id());
    set(&mut w, "login-password", &next);
    click(&mut w, "save-login");
    set(&mut w, "confirm-password", &random_id());
    save(&mut w, "confirm-save");
    assert!(w.runtime.program.editing() && node(&w, "login-error").is_some());
    assert!(before == seed.bytes());
    assert!(
        w.runtime
            .view()
            .field(node(&w, "confirm-password").unwrap())
            .unwrap()
            .value()
            .is_empty()
    );
    set(&mut w, "confirm-password", &seed.pwd);
    save(&mut w, "confirm-save");
    assert!(!w.runtime.program.editing());
    seed.check_password(&next);
}

#[test]
fn invalid_revoked_replayed_and_deleted_edits_do_not_write() {
    let (mut f, seed) = seed();
    let mut edit = draft(&mut f);
    edit.fields.name = "Edited".into();
    let before = seed.bytes();
    let live = std::cell::Cell::new(true);
    assert!(matches!(
        f.save(edit.clone(), None, &|| live.replace(false)),
        Err(Failure::Conflict)
    ));
    let mut invalid = edit.clone();
    invalid.fields.folder = Some(random_id());
    assert!(matches!(
        f.save(invalid, None, &|| true),
        Err(Failure::Conflict)
    ));
    let mut invalid = edit.clone();
    invalid.fields.website = "ftp://bay.example".into();
    assert!(matches!(
        f.save(invalid, None, &|| true),
        Err(Failure::InvalidSite)
    ));
    let mut invalid = edit.clone();
    invalid.fields.website = "https://orders.bay.example".into();
    assert!(matches!(
        f.save(invalid, None, &|| true),
        Err(Failure::Unsupported)
    ));
    let mut denied = edit.clone();
    denied.password = Password::Replace(random_id().into());
    assert!(matches!(
        f.save(denied, None, &|| true),
        Err(Failure::Denied)
    ));
    assert!(before == seed.bytes());
    f.save(edit.clone(), None, &|| true).unwrap();
    let after = seed.bytes();
    assert!(before != after);
    assert!(matches!(
        f.save(edit.clone(), None, &|| true),
        Err(Failure::Conflict)
    ));
    assert!(after == seed.bytes());
    let deleted = application::logins::delete_login_in_state(&f.host.state, &seed.id).unwrap();
    edit.target = Some((seed.id.clone(), deleted.snapshot.revision));
    let after = seed.bytes();
    assert!(matches!(
        f.save(edit, None, &|| true),
        Err(Failure::Conflict)
    ));
    assert!(after == seed.bytes());
    assert!(f.refresh().unwrap().records.is_empty());
}

#[test]
fn capable_host_runs_folders_favourite_bulk_presence_release_recovery_and_password_change() {
    let (f, seed) = seed_with(Fixture::capable());
    let (mut w, mut host) = window(f, false);

    click(&mut w, "unlock-method-recovery");
    set(&mut w, "unlock-recovery", &seed.recovery_kit);
    click(&mut w, "unlock-recovery-submit");
    opened(&mut w, &seed);
    assert_eq!(w.runtime.program.entry_count(), 1);

    click(&mut w, "account-0");
    click(&mut w, "reveal-password");
    wait(&mut w, "presence-proof");
    set(&mut w, "presence-proof", &random_id());
    click(&mut w, "presence-submit");
    until(&mut w, "presence denied error", |w| {
        node(w, "presence-prompt").is_some()
            && !w.runtime.program.has_revealed_secret()
            && w.runtime
                .view()
                .field(node(w, "presence-proof").unwrap())
                .unwrap()
                .value()
                .is_empty()
    });
    assert!(!w.runtime.program.has_revealed_secret());

    set(&mut w, "presence-proof", &seed.pwd);
    click(&mut w, "presence-submit");
    until(&mut w, "revealed password", |w| {
        w.runtime.program.has_revealed_secret()
    });
    let value_node = node(&w, "value-password").unwrap();
    let doc = &w.runtime.view().doc;
    let revealed: String = doc
        .descendants(value_node)
        .into_iter()
        .filter_map(|id| doc.text(id))
        .collect();
    assert_eq!(revealed, seed.secret.as_str());

    click(&mut w, "copy-password");
    wait(&mut w, "presence-proof");
    set(&mut w, "presence-proof", &seed.pwd);
    click(&mut w, "presence-submit");
    let mut clips = Vec::new();
    until_mut(&mut w, "clipboard password copy", |w| {
        clips = w.runtime.take_clipboard();
        !clips.is_empty()
    });
    assert_eq!(clips.len(), 1);
    match &clips[0] {
        latticeui::platform::ClipboardRequest::Copy {
            text,
            sensitive,
            clear_after,
        } => {
            assert!(*sensitive);
            assert!(clear_after.is_some());
            assert_eq!(text.expose(), seed.secret.as_str());
        }
        other => panic!("unexpected clipboard request: {other:?}"),
    }

    click(&mut w, "back");
    wait(&mut w, "filter");
    click(&mut w, "filter");
    wait(&mut w, "toggle-folder-form");
    click(&mut w, "toggle-folder-form");
    wait(&mut w, "folder-name-input");
    set(&mut w, "folder-name-input", "Finance");
    click(&mut w, "create-folder");
    until(&mut w, "created Finance folder", |w| {
        w.runtime
            .view()
            .field(node(w, "folder-name-input").unwrap())
            .unwrap()
            .value()
            .is_empty()
            && application::records::vault_snapshot_in_state(&seed.host.state)
                .unwrap()
                .folders
                .iter()
                .any(|folder| folder.name == "Finance")
    });
    w.runtime.advance(Duration::from_millis(50));
    w.runtime.view_mut().update().unwrap();

    click(&mut w, "select");
    click(&mut w, "account-0");
    click(&mut w, "tag");
    wait(&mut w, "tag-name");
    set(&mut w, "tag-name", "verified");
    click(&mut w, "submit");
    until(&mut w, "bulk tag persisted via UI", |_| {
        application::records::login_card_in_state(&seed.host.state, &seed.id)
            .unwrap()
            .tags
            .iter()
            .any(|t| t == "verified")
    });
    w.runtime.advance(Duration::from_millis(50));
    w.runtime.view_mut().update().unwrap();

    let mut direct = Fixture::capable();
    direct.host = seed.host.clone();
    let finance_id = application::records::vault_snapshot_in_state(&seed.host.state)
        .unwrap()
        .folders
        .iter()
        .find(|folder| folder.name == "Finance")
        .unwrap()
        .id
        .clone();
    direct
        .manage_folder(
            sesame_native_ui::backend::FolderOp::Rename {
                id: finance_id.clone(),
                name: "Banking".into(),
            },
            &|| true,
        )
        .unwrap();
    direct
        .bulk_mutate(
            sesame_native_ui::backend::BulkMutation::MoveFolder {
                ids: vec![seed.id.clone()],
                folder_id: Some(finance_id.clone()),
            },
            &|| true,
        )
        .unwrap();
    let updated_card =
        application::records::login_card_in_state(&seed.host.state, &seed.id).unwrap();
    assert_eq!(updated_card.folder, "Banking");
    assert!(updated_card.tags.iter().any(|t| t == "verified"));
    direct
        .manage_folder(
            sesame_native_ui::backend::FolderOp::Delete(finance_id),
            &|| true,
        )
        .unwrap();
    assert!(
        !application::records::vault_snapshot_in_state(&seed.host.state)
            .unwrap()
            .folders
            .iter()
            .any(|folder| folder.name == "Banking")
    );

    click(&mut w, "nav-settings");
    wait(&mut w, "settings-tab-security");
    click(&mut w, "settings-tab-security");
    wait(&mut w, "change-pass-current");
    let new_pwd = Zeroizing::new(format!("new-pass-{}-strong", random_id()));
    let before_bytes = seed.bytes();
    set(&mut w, "change-pass-current", &seed.recovery_kit);
    set(&mut w, "change-pass-next", &new_pwd);
    set(&mut w, "change-pass-confirm", &new_pwd);
    click(&mut w, "submit-change-password");
    until(&mut w, "master password changed on disk", |_| {
        seed.bytes() != before_bytes
    });

    host.notify(HostState::Blocked);
    host.notify(HostState::Active);
    assert!(w.runtime.advance(Duration::ZERO).session_reset);
    assert_eq!(w.runtime.program.entry_count(), 0);

    submit(&mut w, new_pwd.as_str().into());
    opened(&mut w, &seed);
    assert_eq!(w.runtime.program.entry_count(), 1);

    let card = application::records::login_card_in_state(&seed.host.state, &seed.id).unwrap();
    assert!(!card.favourite);
    click(&mut w, "account-0");
    click(&mut w, "toggle-favourite");
    until(&mut w, "favourite persisted on disk", |_| {
        application::records::login_card_in_state(&seed.host.state, &seed.id)
            .unwrap()
            .favourite
    });
}

#[test]
fn lattice_updater_matches_sesame_app_platform_and_receipt_digest_contracts() {
    use sesame_app::application::updater as app_updater;
    use sesame_native_ui::updater as ui_updater;

    assert!(app_updater::updater_platform_for("windows").is_ok());
    assert!(ui_updater::updater_target_for_os("windows", "x86_64").is_ok());
    assert!(app_updater::updater_platform_for("linux").is_err());
    assert!(ui_updater::updater_target_for_os("linux", "x86_64").is_err());

    let installer_bytes = b"MZ-fictional-sesame-lattice-installer-for-host-check";
    let digest = ui_updater::sha256_hex(installer_bytes);
    let receipt = app_updater::ReceiptArtifact {
        sha256: digest.clone(),
        bytes: installer_bytes.len() as u64,
    };
    assert!(app_updater::verify_artifact_digest(&digest, &receipt).is_ok());
    assert!(ui_updater::verify_downloaded_artifact(installer_bytes, receipt.bytes, &receipt.sha256).is_ok());

    let mut tampered = installer_bytes.to_vec();
    tampered[0] ^= 0x01;
    let tampered_digest = ui_updater::sha256_hex(&tampered);
    assert!(app_updater::verify_artifact_digest(&tampered_digest, &receipt).is_err());
    assert!(ui_updater::verify_downloaded_artifact(&tampered, receipt.bytes, &receipt.sha256).is_err());
}
