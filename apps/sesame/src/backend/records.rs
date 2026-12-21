use super::*;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

#[derive(Clone, PartialEq, Eq)]
pub struct Folder {
    pub id: String,
    pub name: String,
}

impl std::fmt::Debug for Folder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Folder")
    }
}

pub struct Record {
    pub id: String,
    pub row: Row<String>,
}

#[derive(Default)]
pub struct Snapshot {
    pub folders: Vec<Folder>,
    pub records: Vec<Record>,
}

pub trait RecordVault: Send + 'static {
    fn capabilities(&self) -> VaultCapabilities {
        VaultCapabilities::default()
    }
    fn save(
        &mut self,
        draft: Draft<String, String>,
        proof: Option<Secret>,
        live: &dyn Fn() -> bool,
    ) -> Result<Record, Failure>;
    fn refresh(&mut self) -> Result<Snapshot, Failure>;
    fn unlock(&mut self, _password: Secret, _live: &dyn Fn() -> bool) -> Result<Snapshot, Failure> {
        Err(Failure::Unsupported)
    }
    fn unlock_pin(&mut self, _pin: Secret, _live: &dyn Fn() -> bool) -> Result<Snapshot, Failure> {
        Err(Failure::Unsupported)
    }
    fn unlock_recovery(
        &mut self,
        _kit: Secret,
        _live: &dyn Fn() -> bool,
    ) -> Result<Snapshot, Failure> {
        Err(Failure::Unsupported)
    }
    fn unlock_windows_hello(&mut self, _live: &dyn Fn() -> bool) -> Result<Snapshot, Failure> {
        Err(Failure::Unsupported)
    }
    fn reopen(&mut self) -> Result<Snapshot, Failure> {
        Err(Failure::Unsupported)
    }
    fn search(&mut self, query: &str) -> Result<Vec<String>, Failure>;
    fn manage_folder(
        &mut self,
        _op: FolderOp,
        _live: &dyn Fn() -> bool,
    ) -> Result<Snapshot, Failure> {
        Err(Failure::Unsupported)
    }
    fn set_favourite(
        &mut self,
        _id: &str,
        _favourite: bool,
        _live: &dyn Fn() -> bool,
    ) -> Result<Snapshot, Failure> {
        Err(Failure::Unsupported)
    }
    fn bulk_mutate(
        &mut self,
        _op: BulkMutation,
        _live: &dyn Fn() -> bool,
    ) -> Result<Snapshot, Failure> {
        Err(Failure::Unsupported)
    }
    fn release_secret(
        &mut self,
        _id: &str,
        _field: SecretField,
        _kind: ReleaseKind,
        _proof: Option<Secret>,
        _live: &dyn Fn() -> bool,
    ) -> Result<Secret, Failure> {
        Err(Failure::Unsupported)
    }
    fn change_master_password(
        &mut self,
        _current: Secret,
        _next: Secret,
        _live: &dyn Fn() -> bool,
    ) -> Result<(), Failure> {
        Err(Failure::Unsupported)
    }
    fn delete_local_vault(
        &mut self,
        _proof: Secret,
        _live: &dyn Fn() -> bool,
    ) -> Result<(), Failure> {
        Err(Failure::Unsupported)
    }
    fn session_revoker(&self) -> Option<Box<dyn Fn() + Send>> {
        None
    }
    fn lock(&mut self);
}

#[derive(Clone)]
pub(crate) enum BulkRequest {
    SetFavourite {
        keys: Vec<usize>,
        favourite: bool,
    },
    MoveFolder {
        keys: Vec<usize>,
        folder: Option<Destination>,
    },
    AddTag {
        keys: Vec<usize>,
        tag: String,
    },
    Delete {
        keys: Vec<usize>,
    },
}

#[derive(Clone, Default)]
pub(crate) struct Loaded {
    pub folders: Option<Vec<Arc<Folder>>>,
    pub rows: Vec<Option<Row<Destination>>>,
}

impl Loaded {
    pub(crate) fn legacy(rows: Vec<Row>) -> Self {
        Self {
            folders: None,
            rows: rows.into_iter().map(|row| Some(legacy_row(row))).collect(),
        }
    }
}

fn legacy_row(row: Row) -> Row<Destination> {
    let folder = row.fields.folder.map(Destination::Named);
    row.map_folder(folder)
}

pub(crate) trait Source: Send + 'static {
    fn capabilities(&self) -> VaultCapabilities {
        VaultCapabilities::default()
    }
    fn save(
        &mut self,
        draft: Draft<usize, Destination>,
        proof: Option<Secret>,
        live: &dyn Fn() -> bool,
    ) -> Result<Row<Destination>, Failure>;
    fn refresh(&mut self) -> Result<Loaded, Failure> {
        Err(Failure::Unsupported)
    }
    fn unlock(&mut self, _password: Secret, _live: &dyn Fn() -> bool) -> Result<Loaded, Failure> {
        Err(Failure::Unsupported)
    }
    fn unlock_pin(&mut self, _pin: Secret, _live: &dyn Fn() -> bool) -> Result<Loaded, Failure> {
        Err(Failure::Unsupported)
    }
    fn unlock_recovery(
        &mut self,
        _kit: Secret,
        _live: &dyn Fn() -> bool,
    ) -> Result<Loaded, Failure> {
        Err(Failure::Unsupported)
    }
    fn unlock_windows_hello(&mut self, _live: &dyn Fn() -> bool) -> Result<Loaded, Failure> {
        Err(Failure::Unsupported)
    }
    fn reopen(&mut self) -> Result<Loaded, Failure>;
    fn search(&mut self, query: &str) -> Result<Vec<usize>, Failure>;
    fn manage_folder(
        &mut self,
        _op: FolderOp,
        _live: &dyn Fn() -> bool,
    ) -> Result<Loaded, Failure> {
        Err(Failure::Unsupported)
    }
    fn set_favourite(
        &mut self,
        _key: usize,
        _favourite: bool,
        _live: &dyn Fn() -> bool,
    ) -> Result<Loaded, Failure> {
        Err(Failure::Unsupported)
    }
    fn bulk_mutate(
        &mut self,
        _op: BulkRequest,
        _live: &dyn Fn() -> bool,
    ) -> Result<Loaded, Failure> {
        Err(Failure::Unsupported)
    }
    fn release_secret(
        &mut self,
        _key: usize,
        _field: SecretField,
        _kind: ReleaseKind,
        _proof: Option<Secret>,
        _live: &dyn Fn() -> bool,
    ) -> Result<Secret, Failure> {
        Err(Failure::Unsupported)
    }
    fn change_master_password(
        &mut self,
        _current: Secret,
        _next: Secret,
        _live: &dyn Fn() -> bool,
    ) -> Result<(), Failure> {
        Err(Failure::Unsupported)
    }
    fn delete_local_vault(
        &mut self,
        _proof: Secret,
        _live: &dyn Fn() -> bool,
    ) -> Result<(), Failure> {
        Err(Failure::Unsupported)
    }
    fn session_revoker(&self) -> Option<Box<dyn Fn() + Send>> {
        None
    }
    fn lock(&mut self);
}

impl<V: Vault> Source for V {
    fn save(
        &mut self,
        draft: Draft<usize, Destination>,
        proof: Option<Secret>,
        live: &dyn Fn() -> bool,
    ) -> Result<Row<Destination>, Failure> {
        let folder = match &draft.fields.folder {
            None => None,
            Some(Destination::Named(name)) => Some(*name),
            _ => return Err(Failure::Conflict),
        };
        let request = Draft {
            target: draft.target,
            fields: draft.fields.map_folder(folder),
            password: draft.password,
        };
        Vault::save(self, request, proof, live).map(legacy_row)
    }
    fn reopen(&mut self) -> Result<Loaded, Failure> {
        Vault::reopen(self).map(Loaded::legacy)
    }
    fn search(&mut self, query: &str) -> Result<Vec<usize>, Failure> {
        Vault::search(self, query)
    }
    fn lock(&mut self) {
        Vault::lock(self)
    }
}

#[derive(Default)]
struct Index {
    slots: Vec<Option<Arc<str>>>,
    keys: HashMap<Arc<str>, (usize, Row<String>)>,
    folders: HashMap<String, Arc<Folder>>,
}

impl Index {
    fn resolve(&self, row: &Row<String>) -> Result<Row<Destination>, Failure> {
        let folder = row
            .fields
            .folder
            .as_ref()
            .map(|id| {
                self.folders
                    .get(id)
                    .cloned()
                    .map(Destination::Stored)
                    .ok_or(Failure::Conflict)
            })
            .transpose()?;
        Ok(row.clone().map_folder(folder))
    }

    fn snapshot(&self, snapshot: Snapshot) -> Result<(Self, Loaded), Failure> {
        let mut next = Self {
            slots: vec![None; self.slots.len()],
            keys: HashMap::with_capacity(snapshot.records.len()),
            folders: HashMap::new(),
        };
        let mut labels = HashSet::from([
            "no folder".to_owned(),
            "all items".to_owned(),
            "favourites".to_owned(),
        ]);
        let mut folders = Vec::new();
        for folder in snapshot.folders {
            let name = &folder.name;
            if folder.id.trim().is_empty()
                || name.trim().is_empty()
                || name.trim() != name
                || name.chars().any(char::is_control)
                || crate::vault_text(name) != *name
                || !labels.insert(name.to_lowercase())
            {
                return Err(Failure::Conflict);
            }
            let folder = Arc::new(folder);
            if next
                .folders
                .insert(folder.id.clone(), folder.clone())
                .is_some()
            {
                return Err(Failure::Conflict);
            }
            folders.push(folder);
        }
        let mut rows = vec![None; self.slots.len()];
        for Record { id, row } in snapshot.records {
            if id.trim().is_empty() || next.keys.contains_key(id.as_str()) {
                return Err(Failure::Conflict);
            }
            let key = if let Some((key, prior)) = self.keys.get(id.as_str()) {
                if row.revision < prior.revision || row.revision == prior.revision && row != *prior
                {
                    return Err(Failure::Conflict);
                }
                *key
            } else {
                rows.push(None);
                next.slots.push(None);
                rows.len() - 1
            };
            let id: Arc<str> = id.into();
            rows[key] = Some(next.resolve(&row)?);
            next.keys.insert(id.clone(), (key, row));
            next.slots[key] = Some(id);
        }
        Ok((
            next,
            Loaded {
                folders: Some(folders),
                rows,
            },
        ))
    }
}

pub(crate) struct Indexed<V> {
    vault: V,
    index: Index,
}

impl<V: RecordVault> Indexed<V> {
    fn install(&mut self, records: Result<Snapshot, Failure>) -> Result<Loaded, Failure> {
        let (next, loaded) = records
            .and_then(|snapshot| Index::default().snapshot(snapshot))
            .inspect_err(|_| self.lock())?;
        self.index = next;
        Ok(loaded)
    }

    pub(crate) fn locked(mut vault: V) -> Self {
        vault.lock();
        Self {
            vault,
            index: Index::default(),
        }
    }

    pub(crate) fn new(snapshot: Snapshot, mut vault: V) -> Result<(Self, Loaded), Failure> {
        let (index, loaded) = Index::default()
            .snapshot(snapshot)
            .inspect_err(|_| vault.lock())?;
        Ok((Self { vault, index }, loaded))
    }
}

impl<V: RecordVault> Source for Indexed<V> {
    fn capabilities(&self) -> VaultCapabilities {
        self.vault.capabilities()
    }

    fn refresh(&mut self) -> Result<Loaded, Failure> {
        let (next, loaded) = self.index.snapshot(self.vault.refresh()?)?;
        self.index = next;
        Ok(loaded)
    }

    fn save(
        &mut self,
        draft: Draft<usize, Destination>,
        proof: Option<Secret>,
        live: &dyn Fn() -> bool,
    ) -> Result<Row<Destination>, Failure> {
        let target = if let Some((key, expected)) = draft.target {
            let id = self
                .index
                .slots
                .get(key)
                .and_then(Option::as_ref)
                .ok_or(Failure::Conflict)?;
            if self.index.keys[id].1.revision != expected {
                return Err(Failure::Conflict);
            }
            Some((id.to_string(), expected))
        } else {
            None
        };
        let folder = match &draft.fields.folder {
            None => None,
            Some(Destination::Stored(f)) if self.index.folders.get(&f.id) == Some(f) => {
                Some(f.id.clone())
            }
            _ => return Err(Failure::Conflict),
        };
        let request = Draft {
            target,
            fields: draft.fields.map_folder(folder.clone()),
            password: draft.password,
        };
        if !live() {
            return Err(Failure::Conflict);
        }
        let Record { id, row } = self.vault.save(request, proof, live)?;
        if !live() || id.trim().is_empty() || row.fields.folder != folder {
            return Err(Failure::Conflict);
        }
        let resolved = self.index.resolve(&row)?;
        match (draft.target, self.index.keys.get_mut(id.as_str())) {
            (Some((key, revision)), Some((actual, prior)))
                if key == *actual && row.revision > revision =>
            {
                *prior = row;
            }
            (None, None) => {
                let id: Arc<str> = id.into();
                self.index
                    .keys
                    .insert(id.clone(), (self.index.slots.len(), row));
                self.index.slots.push(Some(id));
            }
            _ => return Err(Failure::Conflict),
        }
        Ok(resolved)
    }

    fn unlock(&mut self, password: Secret, live: &dyn Fn() -> bool) -> Result<Loaded, Failure> {
        let records = self.vault.unlock(password, live);
        self.install(records)
    }

    fn unlock_pin(&mut self, pin: Secret, live: &dyn Fn() -> bool) -> Result<Loaded, Failure> {
        let records = self.vault.unlock_pin(pin, live);
        self.install(records)
    }

    fn unlock_recovery(&mut self, kit: Secret, live: &dyn Fn() -> bool) -> Result<Loaded, Failure> {
        let records = self.vault.unlock_recovery(kit, live);
        self.install(records)
    }

    fn unlock_windows_hello(&mut self, live: &dyn Fn() -> bool) -> Result<Loaded, Failure> {
        let records = self.vault.unlock_windows_hello(live);
        self.install(records)
    }

    fn reopen(&mut self) -> Result<Loaded, Failure> {
        let records = self.vault.reopen();
        self.install(records)
    }

    fn manage_folder(&mut self, op: FolderOp, live: &dyn Fn() -> bool) -> Result<Loaded, Failure> {
        if !live() {
            return Err(Failure::Conflict);
        }
        let snapshot = self.vault.manage_folder(op, live)?;
        if !live() {
            return Err(Failure::Conflict);
        }
        let (next, loaded) = self.index.snapshot(snapshot)?;
        self.index = next;
        Ok(loaded)
    }

    fn set_favourite(
        &mut self,
        key: usize,
        favourite: bool,
        live: &dyn Fn() -> bool,
    ) -> Result<Loaded, Failure> {
        if !live() {
            return Err(Failure::Conflict);
        }
        let id = self
            .index
            .slots
            .get(key)
            .and_then(Option::as_ref)
            .ok_or(Failure::Conflict)?
            .to_string();
        let snapshot = self.vault.set_favourite(&id, favourite, live)?;
        if !live() {
            return Err(Failure::Conflict);
        }
        let (next, loaded) = self.index.snapshot(snapshot)?;
        self.index = next;
        Ok(loaded)
    }

    fn bulk_mutate(&mut self, op: BulkRequest, live: &dyn Fn() -> bool) -> Result<Loaded, Failure> {
        if !live() {
            return Err(Failure::Conflict);
        }
        let resolve_ids = |keys: &[usize]| -> Result<Vec<String>, Failure> {
            keys.iter()
                .map(|&k| {
                    self.index
                        .slots
                        .get(k)
                        .and_then(Option::as_ref)
                        .map(|id| id.to_string())
                        .ok_or(Failure::Conflict)
                })
                .collect()
        };
        let mapped = match op {
            BulkRequest::SetFavourite { keys, favourite } => BulkMutation::SetFavourite {
                ids: resolve_ids(&keys)?,
                favourite,
            },
            BulkRequest::MoveFolder { keys, folder } => {
                let folder_id = match folder {
                    None => None,
                    Some(Destination::Stored(f)) if self.index.folders.get(&f.id) == Some(&f) => {
                        Some(f.id.clone())
                    }
                    _ => return Err(Failure::Conflict),
                };
                BulkMutation::MoveFolder {
                    ids: resolve_ids(&keys)?,
                    folder_id,
                }
            }
            BulkRequest::AddTag { keys, tag } => BulkMutation::AddTag {
                ids: resolve_ids(&keys)?,
                tag,
            },
            BulkRequest::Delete { keys } => BulkMutation::Delete {
                ids: resolve_ids(&keys)?,
            },
        };
        let snapshot = self.vault.bulk_mutate(mapped, live)?;
        if !live() {
            return Err(Failure::Conflict);
        }
        let (next, loaded) = self.index.snapshot(snapshot)?;
        self.index = next;
        Ok(loaded)
    }

    fn release_secret(
        &mut self,
        key: usize,
        field: SecretField,
        kind: ReleaseKind,
        proof: Option<Secret>,
        live: &dyn Fn() -> bool,
    ) -> Result<Secret, Failure> {
        if !live() {
            return Err(Failure::Conflict);
        }
        let id = self
            .index
            .slots
            .get(key)
            .and_then(Option::as_ref)
            .ok_or(Failure::Conflict)?
            .to_string();
        let secret = self.vault.release_secret(&id, field, kind, proof, live)?;
        if !live() {
            return Err(Failure::Conflict);
        }
        Ok(secret)
    }

    fn change_master_password(
        &mut self,
        current: Secret,
        next: Secret,
        live: &dyn Fn() -> bool,
    ) -> Result<(), Failure> {
        if !live() {
            return Err(Failure::Conflict);
        }
        self.vault.change_master_password(current, next, live)
    }

    fn delete_local_vault(
        &mut self,
        proof: Secret,
        live: &dyn Fn() -> bool,
    ) -> Result<(), Failure> {
        if !live() {
            return Err(Failure::Conflict);
        }
        self.vault.delete_local_vault(proof, live)
    }

    fn search(&mut self, query: &str) -> Result<Vec<usize>, Failure> {
        let mut seen = HashSet::new();
        self.vault
            .search(query)?
            .into_iter()
            .map(|id| {
                self.index
                    .keys
                    .get(id.as_str())
                    .map(|(key, _)| *key)
                    .filter(|key| seen.insert(*key))
                    .ok_or(Failure::Conflict)
            })
            .collect()
    }

    fn session_revoker(&self) -> Option<Box<dyn Fn() + Send>> {
        self.vault.session_revoker()
    }

    fn lock(&mut self) {
        self.index = Index::default();
        self.vault.lock();
    }
}
