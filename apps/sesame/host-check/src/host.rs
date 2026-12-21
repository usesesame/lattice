use application::records::{login_card_in_state, vault_snapshot_in_state};
use latticeui::{
    platform::session::{HostSession, HostState, Monitor},
    secret::Secret,
    ui::ResetSender,
};
use sesame_app::application::{
    breach_scan::BreachScanState, browser_fill_broker::BrowserFillState,
    terminal_allowances::TerminalAllowances,
};
use sesame_app::vault::{LoginCard, LoginInput, normalise_url};
use sesame_app::{
    application::{self, DesktopEffects, browser_fill, browser_fill_broker, sync},
    release::ReleasePresence,
    sync::coordinator::ManualRun,
    vault::{
        UnlockedVault, VaultResult, VaultSnapshot, VaultState, random_id,
        recovery_health::RecoveryHealth,
        throttle::{PersistedPinThrottle, PinAttemptGuard},
    },
};
use sesame_native_ui::backend::*;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use zeroize::Zeroizing;

pub struct Fixture {
    pub host: Arc<Host>,
    pub pause: Option<Pause>,
    pub capable: bool,
}

#[derive(PartialEq, Copy, Clone)]
pub enum Phase {
    BeforeWrite,
    AfterCommit,
}

pub struct Pause {
    pub phase: Phase,
    pub reached: std::sync::mpsc::Sender<()>,
    pub resume: std::sync::mpsc::Receiver<()>,
}

#[derive(Default)]
pub enum Clipboard {
    #[default]
    Empty,
    Armed(Zeroizing<String>),
    External,
}

pub struct Session {
    source: HostSession,
    host: Arc<Host>,
}

impl Session {
    pub fn notify(&mut self, state: HostState) {
        self.source.notify(state);
        self.host.revoke_access();
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.notify(HostState::Blocked);
    }
}

#[derive(Default)]
pub struct ClipboardState {
    pub contents: Clipboard,
    epoch: Option<u64>,
    sequence: u64,
}

pub struct Host {
    pub state: VaultState,
    writers: Mutex<()>,
    pub clipboard: Mutex<ClipboardState>,
    pub terminal: TerminalAllowances,
    pub scan: BreachScanState,
    pub approvals: BrowserFillState,
    reset: Mutex<Option<ResetSender<sesame_native_ui::Msg>>>,
    pub notifications: std::sync::atomic::AtomicUsize,
    directory: String,
    throttle: Mutex<Option<PersistedPinThrottle>>,
    pub presence: ReleasePresence,
}

impl Host {
    pub fn monitor(self: &Arc<Self>) -> (Monitor, Session) {
        let (monitor, source) = Monitor::from_host(HostState::Active);
        (
            monitor,
            Session {
                source,
                host: self.clone(),
            },
        )
    }

    pub fn watch(&self, window: &sesame_native_ui::Window) {
        *self.reset.lock().unwrap() = Some(window.runtime.reset_sender());
        self.clipboard.lock().unwrap().epoch = Some(self.state.session_epoch());
    }

    fn revoke_access(&self) {
        self.revoke_presence();
        let _ = self.clear_armed_clipboard();
        self.cancel_pending_approvals();
        self.forget_terminal_allowances();
        self.cancel_breach_scan();
    }
}

impl DesktopEffects for Host {
    fn vault_path(&self) -> VaultResult<PathBuf> {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir();
        assert_eq!(dir.parent(), Some(Path::new("/tmp")));
        assert!(
            dir.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("lattice-fixture.")
        );
        assert!(dir.metadata().unwrap().permissions().mode() & 0o077 == 0);
        assert!(Some(dir.as_os_str()) == std::env::var_os("HOME").as_deref());
        Ok(dir.join(&self.directory).join("vault.sesame"))
    }
    fn report_key_page_fallback(&self, _: &UnlockedVault) {}
    fn observe_unlock(&self, _: &VaultSnapshot) {}
    fn claim_idle_sync_store(&self) -> Option<(sync::SyncStore, ManualRun)> {
        None
    }
    fn sync_store(&self) -> Option<sync::SyncStore> {
        None
    }
    fn observe_lock(&self, _: &VaultState) {
        self.cancel_pending_approvals();
    }
    fn clear_armed_clipboard(&self) -> VaultResult<()> {
        let mut clipboard = self.clipboard.lock().unwrap();
        clipboard.epoch = None;
        if matches!(clipboard.contents, Clipboard::Armed(_)) {
            clipboard.contents = Clipboard::Empty;
        }
        Ok(())
    }
    fn copy_secret(&self, value: Zeroizing<String>, _: Option<u64>) -> VaultResult<u64> {
        let mut clipboard = self.clipboard.lock().unwrap();
        let epoch = self.state.session_epoch();
        if clipboard.epoch != Some(epoch) {
            return Err("The vault is locked.".into());
        }
        self.presence.require(epoch)?;
        clipboard.sequence += 1;
        clipboard.contents = Clipboard::Armed(value);
        Ok(clipboard.sequence)
    }
    fn revoke_presence(&self) {
        self.presence.revoke()
    }
    fn forget_terminal_allowances(&self) {
        self.terminal.forget_all();
    }
    fn cancel_breach_scan(&self) {
        self.scan.cancel();
    }
    fn emit_vault_locked(&self) -> Result<(), ()> {
        self.notifications
            .fetch_add(1, std::sync::atomic::Ordering::Release);
        let reset = self.reset.lock().unwrap().take();
        if let Some(reset) = reset {
            let _ = reset.send(sesame_native_ui::Msg::Lock);
        }
        Ok(())
    }
    fn record_recovery_export(&self, _: &str, _: u64) {}
    fn record_recovery_verification(&self, _: &str, _: u64) {}
    fn recovery_health(&self, _: Option<&str>) -> VaultResult<RecoveryHealth> {
        unreachable!()
    }
    fn reset_rollback_after_restore(&self, _: Option<&str>, _: u64) {}
    fn cancel_pending_approvals(&self) {
        self.approvals.cancel_pending();
    }
    fn report_backup_io_error(&self) {}
    fn read_pin_throttle_state(&self) -> VaultResult<Option<PersistedPinThrottle>> {
        Ok(self.throttle.lock().unwrap().clone())
    }
    fn write_pin_throttle_state(&self, guard: &PinAttemptGuard) -> VaultResult<()> {
        *self.throttle.lock().unwrap() = Some(guard.persisted());
        Ok(())
    }
    fn clear_pin_throttle_state(&self) -> VaultResult<()> {
        *self.throttle.lock().unwrap() = None;
        Ok(())
    }
    fn recovery_replacement_path(&self) -> VaultResult<PathBuf> {
        unreachable!()
    }
    fn discard_recovery_replacement(&self) {}
    fn reset_rollback_record(&self, _: &str, _: u64) -> VaultResult<()> {
        unreachable!()
    }
    fn record_browser_host_registration(&self, _: &'static str) {
        unreachable!()
    }
    fn confirm_natively(
        &self,
        _: &browser_fill_broker::NativePrompt,
        _: &dyn Fn() -> bool,
    ) -> bool {
        false
    }
    fn emit_browser_approval_cancelled(
        &self,
        _: browser_fill::ApprovalKind,
        _: &str,
        _: &'static str,
    ) {
    }
    fn emit_breach_scan_progress(&self, _: usize, _: usize) {}
    fn emit_breach_scan_finished(&self) {}
}

impl Fixture {
    pub fn new() -> Self {
        let presence = ReleasePresence::default();
        presence.set_strict_secret_presence(true);
        let host = Arc::new(Host {
            state: VaultState::default(),
            writers: Mutex::default(),
            clipboard: Mutex::default(),
            terminal: TerminalAllowances::default(),
            scan: BreachScanState::default(),
            approvals: BrowserFillState::default(),
            reset: Mutex::default(),
            notifications: Default::default(),
            directory: random_id(),
            throttle: Mutex::default(),
            presence,
        });
        Self {
            host,
            pause: None,
            capable: false,
        }
    }

    pub fn capable() -> Self {
        let mut fixture = Self::new();
        fixture.capable = true;
        fixture
    }

    pub fn second_editor(&self) -> Self {
        Self {
            host: self.host.clone(),
            pause: None,
            capable: self.capable,
        }
    }

    fn wait_at(&self, phase: Phase) {
        if let Some(pause) = &self.pause
            && pause.phase == phase
        {
            pause.reached.send(()).unwrap();
            pause
                .resume
                .recv_timeout(std::time::Duration::from_secs(15))
                .unwrap();
        }
    }

    fn record(state: &VaultState, id: &str, revision: u64) -> Result<Record, Failure> {
        let c = login_card_in_state(state, id).map_err(|_| Failure::Conflict)?;
        Ok(Record {
            id: c.id,
            row: Row {
                revision,
                favourite: c.favourite,
                has_password: c.has_password,
                fields: Fields {
                    name: c.title,
                    website: c.url,
                    username: c.username,
                    folder: c.folder_id,
                    tags: c.tags.join(", "),
                    notes: c.notes.unwrap_or_default(),
                },
            },
        })
    }

    fn snapshot(state: &VaultState, s: VaultSnapshot) -> Result<Snapshot, Failure> {
        Ok(Snapshot {
            folders: s
                .folders
                .iter()
                .map(|f| Folder {
                    id: f.id.clone(),
                    name: f.name.clone(),
                })
                .collect(),
            records: s
                .entries
                .iter()
                .map(|e| Self::record(state, &e.id, s.revision))
                .collect::<Result<_, _>>()?,
        })
    }

    fn input(c: LoginCard, fields: Fields<String>) -> Result<LoginInput, Failure> {
        if c.editor_addresses.is_some()
            || c.tags.iter().any(|tag| {
                tag.contains([',', ';', '\n']) || tag.trim() != tag || tag.chars().count() > 100
            })
            || c.email.trim() != c.email
            || c.recovery_email.as_ref().is_some_and(|s| s.trim() != s)
            || c.recovery_phone.as_ref().is_some_and(|s| s.trim() != s)
            || (c.recovery_not_applicable
                && (c.recovery_email.is_some()
                    || c.recovery_phone.is_some()
                    || c.backup_code_count != 0))
        {
            return Err(Failure::Unsupported);
        }
        let mut input = sesame_app::test_support::login_input(Some(&c.id), &fields.website, "");
        input.urls = c.urls.into_iter().skip(1).collect();
        if !input.urls.is_empty()
            && (input.url.is_empty() || input.urls.contains(&normalise_url(&input.url)))
        {
            return Err(Failure::Unsupported);
        }
        input.tags = fields.tags();
        input.title = fields.name;
        input.username = fields.username;
        input.notes = fields.notes;
        input.folder_id = fields.folder;
        input.email = c.email;
        input.recovery_email = c.recovery_email.unwrap_or_default();
        input.recovery_phone = c.recovery_phone.unwrap_or_default();
        input.recovery_not_applicable = c.recovery_not_applicable;
        input.keep_backup_codes = true;
        Ok(input)
    }

    fn edit(
        &self,
        draft: Draft<String, String>,
        proof: Option<Secret>,
        live: &dyn Fn() -> bool,
    ) -> Result<Record, Failure> {
        let (id, expected) = draft.target.ok_or(Failure::Unsupported)?;
        let state = &self.host.state;
        if !live() {
            return Err(Failure::Conflict);
        }
        let current = vault_snapshot_in_state(state).map_err(|_| Failure::Denied)?;
        if current.revision != expected
            || !current.entries.iter().any(|e| e.id == id)
            || draft
                .fields
                .folder
                .as_ref()
                .is_some_and(|id| !current.folders.iter().any(|f| f.id == *id))
        {
            return Err(Failure::Conflict);
        }
        let card = login_card_in_state(state, &id).map_err(|_| Failure::Conflict)?;
        if card.folder_id.as_ref().is_some_and(|id| {
            !current
                .folders
                .iter()
                .any(|f| f.id == *id && f.name == card.folder)
        }) || (card.folder_id.is_none() && !card.folder.is_empty())
        {
            return Err(Failure::Unsupported);
        }
        let mut input = Self::input(card, draft.fields)?;
        let replace = match (draft.password, proof) {
            (Password::Unchanged, None) => None,
            (Password::Replace(secret), Some(password))
                if !secret.is_empty() && !password.is_empty() =>
            {
                self.host
                    .presence
                    .grant_with_password_in(state, password.expose())
                    .map_err(|_| Failure::Denied)?;
                Some(secret)
            }
            _ => return Err(Failure::Denied),
        };
        self.wait_at(Phase::BeforeWrite);
        if !live() {
            return Err(Failure::Conflict);
        }
        if let Some(secret) = replace {
            input.password = secret.expose().to_owned();
        }
        let saved = application::logins::save_login_in_state(state, &self.host.presence, input)
            .map_err(|error| match error.as_str() {
                sesame_app::release::PRESENCE_REQUIRED => Failure::Denied,
                "Enter a valid http or https website address." => Failure::InvalidSite,
                _ => Failure::Storage,
            })?;
        let result = Self::record(state, &saved.id, saved.snapshot.revision);
        self.wait_at(Phase::AfterCommit);
        result
    }
}

impl RecordVault for Fixture {
    fn capabilities(&self) -> VaultCapabilities {
        if self.capable {
            VaultCapabilities {
                folders: true,
                bulk_and_favourite: true,
                secret_release: true,
                lifecycle: true,
                extended_records: false,
            }
        } else {
            VaultCapabilities::default()
        }
    }

    fn session_revoker(&self) -> Option<Box<dyn Fn() + Send>> {
        let host = self.host.clone();
        Some(Box::new(move || host.revoke_access()))
    }

    fn lock(&mut self) {
        application::lifecycle::lock_and_notify(&self.host.state, self.host.as_ref()).unwrap();
    }
    fn unlock(&mut self, pwd: Secret, live: &dyn Fn() -> bool) -> Result<Snapshot, Failure> {
        let _writer = self.host.writers.lock().map_err(|_| Failure::Storage)?;
        let state = &self.host.state;
        if !live() {
            return Err(Failure::Conflict);
        }
        let password = Zeroizing::new(pwd.expose().to_owned());
        drop(pwd);
        let s = application::lifecycle::unlock_vault_in_state(
            state,
            &self.host.presence,
            self.host.as_ref(),
            password,
        )
        .map_err(|_| Failure::Denied)?;
        if !live() {
            return Err(Failure::Conflict);
        }
        Self::snapshot(state, s)
    }
    fn refresh(&mut self) -> Result<Snapshot, Failure> {
        let _writer = self.host.writers.lock().map_err(|_| Failure::Storage)?;
        let state = &self.host.state;
        Self::snapshot(
            state,
            vault_snapshot_in_state(state).map_err(|_| Failure::Denied)?,
        )
    }
    fn save(
        &mut self,
        draft: Draft<String, String>,
        proof: Option<Secret>,
        live: &dyn Fn() -> bool,
    ) -> Result<Record, Failure> {
        let _writer = self.host.writers.lock().map_err(|_| Failure::Storage)?;
        self.host.presence.revoke();
        let result = self.edit(draft, proof, live);
        self.host.presence.revoke();
        result
    }
    fn search(&mut self, query: &str) -> Result<Vec<String>, Failure> {
        let state = &self.host.state;
        application::search::search_items_in_state(state, query).map_err(|_| Failure::Storage)
    }

    fn manage_folder(
        &mut self,
        op: FolderOp,
        live: &dyn Fn() -> bool,
    ) -> Result<Snapshot, Failure> {
        if !self.capable {
            return Err(Failure::Unsupported);
        }
        let _writer = self.host.writers.lock().map_err(|_| Failure::Storage)?;
        let state = &self.host.state;
        if !live() {
            return Err(Failure::Conflict);
        }
        let snap = match op {
            FolderOp::Create(name) => application::logins::create_folder_in_state(state, &name),
            FolderOp::Rename { id, name } => {
                application::logins::rename_folder_in_state(state, &id, &name)
            }
            FolderOp::Delete(id) => application::logins::delete_folder_in_state(state, &id),
        }
        .map_err(|_| Failure::Storage)?;
        if !live() {
            return Err(Failure::Conflict);
        }
        Self::snapshot(state, snap)
    }

    fn set_favourite(
        &mut self,
        id: &str,
        favourite: bool,
        live: &dyn Fn() -> bool,
    ) -> Result<Snapshot, Failure> {
        if !self.capable {
            return Err(Failure::Unsupported);
        }
        let _writer = self.host.writers.lock().map_err(|_| Failure::Storage)?;
        let state = &self.host.state;
        if !live() {
            return Err(Failure::Conflict);
        }
        let snap = application::logins::set_item_favourite_in_state(state, id, favourite)
            .map_err(|_| Failure::Storage)?;
        if !live() {
            return Err(Failure::Conflict);
        }
        Self::snapshot(state, snap)
    }

    fn bulk_mutate(
        &mut self,
        op: BulkMutation,
        live: &dyn Fn() -> bool,
    ) -> Result<Snapshot, Failure> {
        if !self.capable {
            return Err(Failure::Unsupported);
        }
        let _writer = self.host.writers.lock().map_err(|_| Failure::Storage)?;
        let state = &self.host.state;
        if !live() {
            return Err(Failure::Conflict);
        }
        let snap = match op {
            BulkMutation::SetFavourite { ids, favourite } => {
                let mut latest = None;
                for id in ids {
                    latest = Some(
                        application::logins::set_item_favourite_in_state(state, &id, favourite)
                            .map_err(|_| Failure::Storage)?,
                    );
                }
                latest.ok_or(Failure::Conflict)?
            }
            BulkMutation::MoveFolder { ids, folder_id } => {
                application::logins::bulk_assign_folder_in_state(state, ids, folder_id.as_deref())
                    .map_err(|_| Failure::Storage)?
            }
            BulkMutation::AddTag { ids, tag } => {
                application::logins::add_items_tag_in_state(state, ids, &tag)
                    .map_err(|_| Failure::Storage)?
            }
            BulkMutation::Delete { ids } => {
                let mut latest = None;
                for id in ids {
                    latest = Some(
                        application::logins::delete_login_in_state(state, &id)
                            .map_err(|_| Failure::Storage)?
                            .snapshot,
                    );
                }
                latest.ok_or(Failure::Conflict)?
            }
        };
        if !live() {
            return Err(Failure::Conflict);
        }
        Self::snapshot(state, snap)
    }

    fn release_secret(
        &mut self,
        id: &str,
        field: SecretField,
        _kind: ReleaseKind,
        proof: Option<Secret>,
        live: &dyn Fn() -> bool,
    ) -> Result<Secret, Failure> {
        if !self.capable {
            return Err(Failure::Unsupported);
        }
        let _writer = self.host.writers.lock().map_err(|_| Failure::Storage)?;
        let state = &self.host.state;
        if !live() {
            return Err(Failure::Conflict);
        }
        match field {
            SecretField::Username | SecretField::Website => {
                let card = login_card_in_state(state, id).map_err(|_| Failure::Conflict)?;
                let value = if field == SecretField::Username {
                    card.username
                } else {
                    card.url
                };
                let mut secret = Secret::with_capacity(value.len());
                secret.push_str(&value);
                Ok(secret)
            }
            SecretField::Password => {
                self.host.presence.revoke();
                let Some(password) = proof.filter(|p| !p.is_empty()) else {
                    return Err(Failure::Denied);
                };
                let grant = self
                    .host
                    .presence
                    .grant_with_password_in(state, password.expose());
                drop(password);
                if grant.is_err() {
                    self.host.presence.revoke();
                    return Err(Failure::Denied);
                }
                let result = if live() {
                    application::logins::reveal_login_secret_in_state(
                        state,
                        &self.host.presence,
                        id,
                    )
                    .map(|revealed| {
                        let mut secret = Secret::with_capacity(revealed.len());
                        secret.push_str(&revealed);
                        secret
                    })
                    .map_err(|_| Failure::Denied)
                } else {
                    Err(Failure::Conflict)
                };
                self.host.presence.revoke();
                result
            }
            _ => Err(Failure::Unsupported),
        }
    }

    fn unlock_recovery(
        &mut self,
        kit: Secret,
        live: &dyn Fn() -> bool,
    ) -> Result<Snapshot, Failure> {
        if !self.capable {
            return Err(Failure::Unsupported);
        }
        let _writer = self.host.writers.lock().map_err(|_| Failure::Storage)?;
        let state = &self.host.state;
        if !live() {
            return Err(Failure::Conflict);
        }
        let recovery = Zeroizing::new(kit.expose().to_owned());
        drop(kit);
        let snap =
            application::unlock::unlock_recovery_vault_in_state(state, self.host.as_ref(), recovery)
                .map_err(|_| Failure::Denied)?;
        if !live() {
            return Err(Failure::Conflict);
        }
        Self::snapshot(state, snap)
    }

    fn change_master_password(
        &mut self,
        current: Secret,
        next: Secret,
        live: &dyn Fn() -> bool,
    ) -> Result<(), Failure> {
        if !self.capable {
            return Err(Failure::Unsupported);
        }
        let _writer = self.host.writers.lock().map_err(|_| Failure::Storage)?;
        let state = &self.host.state;
        self.host.presence.revoke();
        if !live() {
            return Err(Failure::Conflict);
        }
        let has_recovery = state
            .session
            .lock()
            .ok()
            .and_then(|s| s.as_ref().map(|v| v.recovery_wrap.is_some()))
            .unwrap_or(false);
        let request = if has_recovery {
            sesame_app::vault::ChangeMasterPasswordRequest {
                current_password: None,
                recovery_kit: Some(current.expose().to_owned()),
                new_password: next.expose().to_owned(),
            }
        } else {
            sesame_app::vault::ChangeMasterPasswordRequest {
                current_password: Some(current.expose().to_owned()),
                recovery_kit: None,
                new_password: next.expose().to_owned(),
            }
        };
        drop(current);
        drop(next);
        let result = application::unlock::change_master_password_in_state(
            state,
            &self.host.presence,
            self.host.as_ref(),
            request,
        )
        .map(|_| ())
        .map_err(|_| Failure::Denied);
        self.host.presence.revoke();
        result
    }
}
