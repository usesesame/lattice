use super::*;
use super::{program::demo_password, shell::on_enter};
use backend::{Draft, Failure, Fields, Password, Row};
use worker::{Outcome, ResultData};
mod view;

impl Failure {
    fn message(self) -> (&'static str, &'static str) {
        match self {
            Self::Busy => ("login-title", "Sesame is busy. Try saving again."),
            Self::InvalidSite => ("login-url", "Enter a valid http or https website address."),
            Self::Denied => (
                "login-password",
                "Confirm your identity before changing the password.",
            ),
            Self::Conflict => (
                "login-title",
                "This login changed or was removed. Close the editor and reopen it.",
            ),
            Self::Storage => ("login-title", "Sesame couldn't save this login. Try again."),
            Self::Unsupported => (
                "login-title",
                "Sesame can't edit this login without losing information.",
            ),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Field {
    Name,
    Website,
    Username,
    Tags,
    Notes,
}

impl Field {
    fn spec(self) -> (&'static str, &'static str, usize) {
        match self {
            Self::Name => ("login-title", "Login name", 160),
            Self::Website => ("login-url", "Website", 2048),
            Self::Username => ("login-username", "Username", 2048),
            Self::Tags => ("login-tags", "Tags", 10000),
            Self::Notes => ("login-notes", "Notes", 20000),
        }
    }
    fn value(self, fields: &mut Fields<Destination>) -> &mut String {
        match self {
            Self::Name => &mut fields.name,
            Self::Website => &mut fields.website,
            Self::Username => &mut fields.username,
            Self::Tags => &mut fields.tags,
            Self::Notes => &mut fields.notes,
        }
    }
}

#[derive(Clone, Debug)]
pub enum Action {
    CreateAlias,
    Change(Field, String),
    Password(Secret),
    Proof(Secret),
    Verify,
    Folder(PickerEvent),
    Cancel,
    Keep,
    Discard,
    Save,
}

const MISSING_FOLDER: (&str, &str) = (
    "login-folder",
    "The folder was removed. Choose another or select \"No folder\".",
);

enum Step {
    Edit,
    Discard,
    Verify(Secret),
}

struct Editor {
    serial: u64,
    target: Option<(usize, u64)>,
    fields: Fields<Destination>,
    missing_folder: bool,
    password: Secret,
    dirty: bool,
    step: Step,
    folders: Picker<Option<Destination>>,
    error: Option<(&'static str, &'static str)>,
    pending: Option<u64>,
}

#[derive(Default)]
pub(super) struct Session {
    form: Option<Editor>,
}

impl Session {
    pub fn active(&self) -> bool {
        self.form.is_some()
    }
    pub fn retire(&mut self) {
        self.form = None;
    }
}

impl Login {
    fn fields(&self) -> Fields<Destination> {
        Fields {
            name: self.title.clone(),
            website: self.site.clone(),
            username: self.username.clone(),
            folder: self.folder.clone(),
            tags: self.tags.join(", "),
            notes: self.notes.clone(),
        }
    }

    pub(super) fn from_row(row: Row<Destination>) -> Self {
        let mut login = Self {
            rev: row.revision,
            has_password: row.has_password,
            favourite: row.favourite,
            ..Default::default()
        };
        login.replace(row.fields);
        login
    }

    fn replace(&mut self, fields: Fields<Destination>) {
        self.tags = fields.tags();
        self.folder = fields.folder;
        self.replace_details(fields.name, fields.website, fields.username, fields.notes);
    }

    pub(super) fn replace_details(
        &mut self,
        title: String,
        site: String,
        username: String,
        notes: String,
    ) {
        self.title = title;
        self.title_lower = self.title.to_lowercase();
        self.initials = self
            .title
            .split_whitespace()
            .take(2)
            .filter_map(|s| s.chars().next())
            .collect::<String>()
            .to_uppercase();
        self.site = site;
        self.username = username;
        self.username_lower = self.username.to_lowercase();
        self.notes = notes;
    }
}

impl Desktop {
    pub fn editing(&self) -> bool {
        self.editor.active()
    }
    pub fn saving(&self) -> bool {
        self.editor
            .form
            .as_ref()
            .is_some_and(|e| e.pending.is_some())
    }
    pub fn editor_error(&self) -> bool {
        self.editor
            .form
            .as_ref()
            .is_some_and(|e| self.store.refresh_required || e.error.is_some())
    }
    pub(super) fn begin_generated_login(&mut self) {
        self.begin_edit(None);
        if let Some(editor) = self.editor.form.as_mut() {
            editor.password = self.workflows.tools.generated.clone();
            editor.dirty = true;
        }
    }

    pub(super) fn begin_edit(&mut self, key: Option<usize>) {
        if self.editor.active() || self.bulk.is_some() || self.page != Some(Page::Vault) {
            return;
        }
        let (target, fields) = if let Some(i) = key {
            let Some(login) = self.logins.get(i).filter(|l| {
                !l.deleted
                    && l.kind == backend::RecordKind::Login
                    && self.list.detail
                    && self.list.selected == key
            }) else {
                return;
            };
            (Some((i, login.rev)), login.fields())
        } else {
            (None, Fields::default())
        };
        self.store.notice = None;
        self.editor.form = Some(Editor {
            serial: self.store.ticket(),
            target,
            fields,
            password: Secret::new(),
            dirty: false,
            step: Step::Edit,
            folders: self.editor_folders(),
            missing_folder: false,
            error: None,
            pending: None,
        });
    }

    pub(super) fn editor_action(&mut self, serial: u64, action: Action, cx: &mut Context<Msg>) {
        let Some(form) = self
            .editor
            .form
            .as_mut()
            .filter(|e| e.serial == serial && e.pending.is_none())
        else {
            return;
        };
        if let Step::Verify(value) = &mut form.step {
            match action {
                Action::Proof(proof) => {
                    *value = proof;
                    form.error = None;
                }
                Action::Cancel => {
                    form.step = Step::Edit;
                    form.error = None;
                    cx.focus("login-password");
                }
                Action::Verify if value.is_empty() => {
                    form.error = Some(("confirm-password", "Enter the test vault password."));
                    cx.focus("confirm-password");
                }
                Action::Verify => self.submit(cx),
                _ => {}
            }
            return;
        }
        if matches!(form.step, Step::Discard) {
            match action {
                Action::Discard => self.editor.form = None,
                Action::Keep | Action::Cancel => {
                    form.step = Step::Edit;
                    cx.focus("login-title");
                }
                _ => {}
            }
            return;
        }
        if form.folders.is_open() && !matches!(action, Action::Folder(_)) {
            return;
        }
        match action {
            Action::Cancel if form.dirty => {
                form.step = Step::Discard;
                cx.focus("keep-editing");
                return;
            }
            Action::Cancel => {
                self.editor.form = None;
                return;
            }
            Action::Folder(event) => {
                let Some(folder) = form.folders.update(event, cx) else {
                    return;
                };
                if folder == form.fields.folder && !form.missing_folder {
                    return;
                }
                form.fields.folder = folder;
                form.missing_folder = false;
            }
            Action::CreateAlias => {
                if self.store.backed_by_vault()
                    || !self.integrations.aliases.configured
                    || !form.fields.username.is_empty()
                {
                    return;
                }
                let label = if form.fields.name.trim().is_empty() {
                    "login"
                } else {
                    &form.fields.name
                };
                match self.integrations.aliases.create(label) {
                    Ok(alias) => form.fields.username = alias,
                    Err(message) => {
                        form.error = Some(("login-username", message));
                        return;
                    }
                }
                cx.focus("login-username");
            }
            Action::Change(field, value) => *field.value(&mut form.fields) = value,
            Action::Password(value) => form.password = value,
            Action::Save => {
                self.submit(cx);
                return;
            }
            _ => return,
        }
        form.dirty = true;
        form.error = form.missing_folder.then_some(MISSING_FOLDER);
    }

    pub(super) fn refresh_error(&mut self, cx: &mut Context<Msg>) {
        if let Some(form) = self.editor.form.as_mut() {
            form.folders.dismiss();
            form.step = Step::Edit;
            form.error = form.missing_folder.then_some(MISSING_FOLDER);
            cx.focus("refresh-vault");
        }
    }

    pub(super) fn check_edit_after_refresh(&mut self, cx: &mut Context<Msg>) {
        let Some(form) = &self.editor.form else {
            return;
        };
        let valid = self.valid_target(form.target);
        let choices = self.editor_folders();
        let form = self.editor.form.as_mut().unwrap();
        if form.folders.is_open() {
            cx.focus("login-folder");
        }
        form.folders = choices;
        if let Some(Destination::Stored(selected)) = &form.fields.folder {
            let current = self
                .store
                .folders
                .iter()
                .flatten()
                .find(|f| f.id == selected.id);
            form.missing_folder = current.is_none();
            form.fields.folder = current.cloned().map(Destination::Stored);
        }
        if !valid {
            form.failed(Failure::Conflict, cx);
        } else if form.missing_folder {
            form.step = Step::Edit;
            form.error = Some(MISSING_FOLDER);
            cx.focus("login-folder");
        }
    }

    fn valid_target(&self, target: Option<(usize, u64)>) -> bool {
        target.is_none_or(|(i, rev)| {
            self.logins
                .get(i)
                .is_some_and(|l| !l.deleted && l.rev == rev)
        })
    }

    fn submit(&mut self, cx: &mut Context<Msg>) {
        if self.store.refresh_required {
            self.refresh_vault(cx);
            return;
        }
        let form = self.editor.form.as_ref().unwrap();
        let problem = if !self.valid_target(form.target) {
            Some(Failure::Conflict.message())
        } else if form.missing_folder
            || form
                .fields
                .folder
                .as_ref()
                .is_some_and(|folder| !self.editor_destinations().contains(folder))
        {
            Some(MISSING_FOLDER)
        } else {
            form.validate()
        };
        if let Some(error) = problem {
            let form = self.editor.form.as_mut().unwrap();
            form.step = Step::Edit;
            form.error = Some(error);
            cx.focus(error.0);
            return;
        }
        let ticket = self.store.ticket();
        let form = self.editor.form.as_mut().unwrap();
        let proof = match &mut form.step {
            Step::Verify(value) => Some(std::mem::take(value)),
            Step::Edit if self.store.backed_by_vault() && !form.password.is_empty() => {
                form.serial = ticket;
                form.step = Step::Verify(Secret::new());
                form.error = None;
                cx.focus("confirm-password");
                return;
            }
            _ => None,
        };
        let request = Draft {
            target: form.target,
            fields: form.fields.normalized(),
            password: match form.target {
                None => Password::Create(form.password.clone()),
                Some(_) if form.password.is_empty() => Password::Unchanged,
                Some(_) => Password::Replace(form.password.clone()),
            },
        };
        let sent = self.store.save(ticket, request, proof, cx);
        match sent {
            Ok(()) => {
                form.error = None;
                form.pending = Some(ticket);
            }
            Err(error) => {
                form.failed(error, cx);
            }
        }
    }

    pub(super) fn finish_save(&mut self, ticket: u64, result: Outcome, cx: &mut Context<Msg>) {
        let Some(form) = self
            .editor
            .form
            .as_ref()
            .filter(|e| e.pending == Some(ticket))
        else {
            return;
        };
        let result = if self.valid_target(form.target) {
            result
        } else {
            Err(Failure::Conflict)
        };
        let row = match result {
            Ok(ResultData::Memory) if !self.store.backed_by_vault() => Row {
                fields: form.fields.normalized(),
                has_password: !form.password.is_empty()
                    || form
                        .target
                        .is_some_and(|(key, _)| self.logins[key].has_password),
                revision: form.target.map_or(1, |(_, rev)| rev + 1),
                favourite: false,
            },
            Ok(ResultData::Saved(row, snapshot)) if self.store.backed_by_vault() => {
                match snapshot {
                    Some(Ok(all)) => {
                        let key = form.target.map_or(self.logins.len(), |(key, _)| key);
                        self.editor.form = None;
                        self.list.open(key);
                        self.apply_snapshot(Arc::unwrap_or_clone(all), cx);
                        cx.focus("edit-login");
                        return;
                    }
                    Some(Err(_)) => self.refresh_failed(cx),
                    None => {}
                }
                row
            }
            other => {
                let error = other.err().unwrap_or(Failure::Storage);
                let form = self.editor.form.as_mut().unwrap();
                form.pending = None;
                form.failed(error, cx);
                if error == Failure::Conflict {
                    self.store.queue_refresh();
                }
                return;
            }
        };
        let form = self.editor.form.take().unwrap();
        let items = Rc::make_mut(&mut self.logins);
        let key = if let Some((i, _)) = form.target {
            let login = Rc::make_mut(&mut items[i]);
            if !self.store.backed_by_vault() {
                self.workflows.remember_login(i, login, "Before edit");
                if !form.password.is_empty() {
                    self.passwords.insert(i, form.password);
                } else {
                    self.passwords
                        .entry(i)
                        .or_insert_with(|| demo_password(login));
                }
            }
            login.replace(row.fields);
            if self.store.backed_by_vault() {
                login.favourite = row.favourite;
            }
            login.rev = row.revision;
            login.has_password = row.has_password;
            login.changed = u32::MAX;
            i
        } else {
            let mut login = Login::from_row(row);
            if !self.store.backed_by_vault() {
                self.passwords.insert(items.len(), form.password);
            }
            login.changed = u32::MAX;
            items.push(Rc::new(login));
            cx.forget_item();
            items.len() - 1
        };
        self.search_vault(cx);
        let shown = self.shown();
        if shown != self.list.order.keys() {
            self.set_order(shown);
        }
        self.markers_dirty = true;
        self.list.open(key);
        cx.focus("edit-login");
    }
}

impl Editor {
    fn validate(&self) -> Option<(&'static str, &'static str)> {
        let f = &self.fields;
        if f.name.trim().is_empty() {
            return Some((
                "login-title",
                "Give this login a name so you can find it again.",
            ));
        }
        for (id, value, max) in [
            ("login-title", f.name.as_str(), 160),
            ("login-url", &f.website, 2048),
            ("login-username", &f.username, 2048),
            ("login-password", self.password.expose(), 8192),
            ("login-tags", &f.tags, 10000),
            ("login-notes", &f.notes, 20000),
        ] {
            if value.encode_utf16().count() > max {
                return Some((id, "This value is too long to save."));
            }
        }
        if f.tags().iter().any(|t| t.chars().count() > 100) {
            return Some(("login-tags", "Keep each tag under 101 characters."));
        }
        None
    }
    fn failed(&mut self, failure: Failure, cx: &mut Context<Msg>) {
        let error = if failure == Failure::Denied && matches!(self.step, Step::Verify(_)) {
            (
                "confirm-password",
                "Sesame couldn't confirm the password. Try again.",
            )
        } else {
            self.step = Step::Edit;
            failure.message()
        };
        self.error = Some(error);
        cx.focus(error.0);
    }
}

impl Desktop {
    pub(super) fn editor_view(&self) -> Option<El<Msg>> {
        self.editor.form.as_ref().map(|form| {
            form.dialog(
                self.store.refresh_required,
                !self.store.backed_by_vault() && self.integrations.aliases.configured,
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use latticeui::layout::FixedAdvance;

    #[test]
    fn replayed_reply_cannot_finish_a_different_edit() {
        let model = Desktop::overview(false, true, 100);
        let style = stylist(Stylesheet::parse(""), 1100., 800., false);
        let mut rt = Application::new(model).into_runtime(style, FixedAdvance);
        rt.program.begin_edit(None);
        let stale = rt.program.store.ticket();
        rt.program.editor.retire();
        rt.program.begin_edit(None);
        let current = rt.program.store.ticket();
        rt.program.editor.form.as_mut().unwrap().pending = Some(current);
        rt.sender()
            .send(Msg::Finished(ReplyMessage(stale, Ok(ResultData::Memory))))
            .unwrap();
        rt.advance(std::time::Duration::ZERO);
        assert!(rt.program.saving());
        assert_eq!(rt.program.entry_count(), 100);
    }
}
