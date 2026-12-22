use latticeui::secret::Secret;

mod records;
pub mod types;
pub(crate) use records::{BulkRequest, Indexed, Loaded, Source};
pub use records::{Folder, NoteCatalog, NoteSummary, Record, RecordVault, SecureNotes, Snapshot};
pub use types::*;

#[derive(Clone, PartialEq)]
pub struct Fields<F = &'static str> {
    pub name: String,
    pub website: String,
    pub username: String,
    pub folder: Option<F>,
    pub tags: String,
    pub notes: String,
}

impl<F> Default for Fields<F> {
    fn default() -> Self {
        Self {
            name: String::new(),
            website: String::new(),
            username: String::new(),
            folder: None,
            tags: String::new(),
            notes: String::new(),
        }
    }
}

impl<F> Fields<F> {
    fn map_folder<T>(self, folder: Option<T>) -> Fields<T> {
        Fields {
            name: self.name,
            website: self.website,
            username: self.username,
            folder,
            tags: self.tags,
            notes: self.notes,
        }
    }
    pub fn tags(&self) -> Vec<String> {
        let mut tags = Vec::new();
        for tag in self
            .tags
            .split([',', ';', '\n'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if !tags.iter().any(|t| t == tag) {
                tags.push(tag.to_owned());
            }
        }
        tags
    }
    pub(super) fn normalized(&self) -> Self
    where
        F: Clone,
    {
        Self {
            name: self.name.trim().into(),
            website: self.website.trim().into(),
            username: self.username.trim().into(),
            notes: self.notes.trim().into(),
            tags: self.tags().join(", "),
            folder: self.folder.clone(),
        }
    }
}

#[derive(Clone)]
pub enum Password {
    Create(Secret),
    Unchanged,
    Replace(Secret),
}

#[derive(Clone)]
pub struct Draft<K = usize, F = &'static str> {
    pub target: Option<(K, u64)>,
    pub fields: Fields<F>,
    pub password: Password,
}

#[derive(Clone, PartialEq)]
pub struct Row<F = &'static str> {
    pub has_password: bool,
    pub fields: Fields<F>,
    pub revision: u64,
    pub favourite: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Failure {
    Busy,
    InvalidSite,
    Denied,
    Conflict,
    Storage,
    Unsupported,
}

pub trait Vault: Send + 'static {
    fn save(
        &mut self,
        draft: Draft,
        proof: Option<Secret>,
        live: &dyn Fn() -> bool,
    ) -> Result<Row, Failure>;
    fn reopen(&mut self) -> Result<Vec<Row>, Failure>;
    fn search(&mut self, query: &str) -> Result<Vec<usize>, Failure>;
    fn lock(&mut self);
}

#[derive(Clone, PartialEq)]
pub(crate) enum Destination {
    Named(&'static str),
    Stored(std::sync::Arc<Folder>),
}

impl Destination {
    pub(crate) fn label(&self) -> &str {
        match self {
            Self::Named(label) => label,
            Self::Stored(folder) => &folder.name,
        }
    }

    pub(crate) fn named(&self) -> Option<&'static str> {
        match self {
            Self::Named(label) => Some(label),
            Self::Stored(_) => None,
        }
    }
}

impl<F> Row<F> {
    fn map_folder<T>(self, folder: Option<T>) -> Row<T> {
        Row {
            fields: self.fields.map_folder(folder),
            has_password: self.has_password,
            favourite: self.favourite,
            revision: self.revision,
        }
    }
}

pub enum SetupRequest {
    Create(Secret),
    ReplaceKit,
    Confirm(Secret),
}

pub enum PinChange {
    Set { password: Secret, pin: Secret },
    Remove { password: Secret, kit: Secret },
}

#[derive(Clone, Copy)]
pub enum PinOutcome {
    Enabled,
    Removed {
        key_changed: bool,
        backups_remaining: Option<usize>,
    },
}

pub enum Admission {
    Complete,
    NeedsKit,
}

pub trait SignIn: Send + 'static {
    fn open(&mut self, password: Secret, live: &dyn Fn() -> bool) -> Result<Admission, Failure>;
    fn create(&mut self, password: Secret, live: &dyn Fn() -> bool) -> Result<Secret, Failure>;
    fn replace_pending_kit(&mut self, live: &dyn Fn() -> bool) -> Result<Secret, Failure>;
    fn confirm(&mut self, kit: Secret, live: &dyn Fn() -> bool) -> Result<(), Failure>;
    fn pin_enabled(&self) -> Result<bool, Failure>;
    fn change_pin(
        &mut self,
        change: PinChange,
        live: &dyn Fn() -> bool,
    ) -> Result<PinOutcome, Failure>;
}
