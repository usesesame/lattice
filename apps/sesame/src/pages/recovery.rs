use super::*;
use crate::backend::{HistoryVersion, RecordKind};

fn details(class: &str, title: &str, description: &str) -> El<Msg> {
    el("div")
        .class(class)
        .child(el("strong").child(el("bdi").text(vault_text(title))))
        .child(el("small").child(el("bdi").text(vault_text(description))))
}

fn changes(version: &HistoryVersion, newer: Option<&HistoryVersion>, login: &Login) -> String {
    let fields = [
        (
            "title",
            &version.title,
            newer.map_or(&login.title, |v| &v.title),
        ),
        (
            "username",
            &version.username,
            newer.map_or(&login.username, |v| &v.username),
        ),
        (
            "website",
            &version.site,
            newer.map_or(&login.site, |v| &v.site),
        ),
        (
            "notes",
            &version.notes,
            newer.map_or(&login.notes, |v| &v.notes),
        ),
    ];
    let changed: Vec<_> = fields
        .into_iter()
        .filter_map(|(name, old, new)| (old != new).then_some(name))
        .collect();
    let mut label = match changed.as_slice() {
        [] => return "Saved login".into(),
        [one] => format!("{one} changed"),
        [others @ .., last] => format!("{} and {last} changed", others.join(", ")),
    };
    label[..1].make_ascii_uppercase();
    label
}

fn version_row(index: usize, version: &HistoryVersion, preview: bool, summary: &str) -> El<Msg> {
    let id = format!("history-preview-{index}");
    let toggle = WorkflowMsg::HistoryPreview(index);
    let actions = el("div").class("history-row-actions");
    let row = el("li").class("history-row").key(index);
    if preview {
        let detail = [version.username.as_str(), version.site.as_str()]
            .into_iter()
            .filter(|v| !v.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
        row.child(
            details("history-row-detail", &version.title, &detail).child(
                el("small").text("Restores login details and notes. Your password stays the same."),
            ),
        )
        .child(actions.child(button(&id, "Cancel", toggle)).child(primary(
            &format!("history-restore-{index}"),
            "Restore",
            WorkflowMsg::HistoryRestore(index),
        )))
    } else {
        row.child(details("history-row-detail", summary, &version.timestamp))
            .child(actions.child(symbol(&id, "eye", "Preview version", toggle)))
    }
}

impl Desktop {
    pub(crate) fn history_view(&self) -> El<Msg> {
        let state = &self.workflows;
        let mut groups = std::collections::BTreeMap::new();
        let mut count = 0;
        for (index, version) in state.history.iter().enumerate() {
            if self
                .logins
                .get(version.record_index)
                .is_some_and(|item| !item.deleted && item.kind == RecordKind::Login)
            {
                groups
                    .entry(version.record_index)
                    .or_insert_with(Vec::new)
                    .push((index, version));
                count += 1;
            }
        }
        if count == 0 || self.store.backed_by_vault() {
            return workspace(page(Page::History, "", None).child(empty(
                "refresh",
                if self.store.backed_by_vault() {
                    "History unavailable"
                } else {
                    "No saved versions yet"
                },
                if self.store.backed_by_vault() {
                    "This preview cannot read previous versions from this vault."
                } else {
                    "Edit a login to keep its previous details here."
                },
            )));
        }
        let panel = page(
            Page::History,
            "Preview a previous version before restoring it.",
            Some(
                el("span")
                    .class("view-count")
                    .text(quantity(count, "saved version")),
            ),
        )
        .children(state.history_notice.as_deref().map(notice));
        let list = el("ul")
            .class("history-groups utility-list")
            .children(groups.into_iter().map(|(i, versions)| {
                let open = state.history_group == Some(i);
                let login = &self.logins[i];
                let header = action(
                    &format!("history-group-{i}"),
                    "history-group-header",
                    WorkflowMsg::HistoryGroup(i),
                )
                .attr("aria-expanded", if open { "true" } else { "false" })
                .child(
                    el("span")
                        .class("item-symbol")
                        .child(icon(login.kind.icon(), 20, 1.8)),
                )
                .child(details(
                    "history-row-detail",
                    &login.title,
                    &format!("Login · {}", quantity(versions.len(), "saved version")),
                ))
                .child(
                    el("span")
                        .class("history-group-chevron")
                        .class_if("expanded", open)
                        .child(icon("chevron-right", 16, 1.8)),
                );
                el("li")
                    .key(i)
                    .class("history-group")
                    .child(header)
                    .children(open.then(|| {
                        el("ul")
                            .class("history-list")
                            .children(versions.iter().enumerate().map(
                                |(position, &(index, version))| {
                                    let newer = position.checked_sub(1).map(|p| versions[p].1);
                                    version_row(
                                        index,
                                        version,
                                        state.history_preview == Some(index),
                                        &changes(version, newer, login),
                                    )
                                },
                            ))
                    }))
            }));
        workspace(panel.child(list))
    }

    pub(crate) fn trash_view(&self) -> El<Msg> {
        let state = &self.workflows;
        let mut items = self
            .logins
            .iter()
            .enumerate()
            .filter(|(_, l)| l.deleted && !l.title.is_empty())
            .peekable();
        if self.store.backed_by_vault() || items.peek().is_none() {
            return workspace(page(Page::Trash, "", None).child(empty(
                "trash",
                if self.store.backed_by_vault() {
                    "Trash unavailable"
                } else {
                    "Trash is empty"
                },
                if self.store.backed_by_vault() {
                    "This preview cannot read deleted items from this vault."
                } else {
                    "Deleted items appear here until you restore or permanently delete them."
                },
            )));
        }
        let panel = page(
            Page::Trash,
            "Preview an item before restoring it.",
            state
                .trash_confirm_empty
                .is_none()
                .then(|| button("trash-empty", "Empty trash", WorkflowMsg::TrashRequestEmpty)),
        );
        if state.trash_confirm_empty.is_some() {
            return workspace(
                panel.child(
                    el("div")
                        .class("workflow-confirm")
                        .child(el("strong").text("Permanently delete every item in Trash?"))
                        .child(
                            el("div")
                                .class("workflow-actions")
                                .child(button(
                                    "trash-cancel-empty",
                                    "Cancel",
                                    WorkflowMsg::TrashCancelConfirm,
                                ))
                                .child(primary(
                                    "trash-confirm-empty",
                                    "Empty trash",
                                    WorkflowMsg::TrashConfirmEmpty,
                                )),
                        ),
                ),
            );
        }
        workspace(
            panel.child(
                el("ul")
                    .class("trash-list utility-list")
                    .children(items.map(|(i, login)| {
                        let preview = state.trash_preview == Some((i, login.rev));
                        let purge = state
                            .trash_confirm_purge
                            .is_some_and(|(index, _)| index == i);
                        let actions = el("div").class("trash-row-actions");
                        let actions = if purge {
                            actions
                                .child(button(
                                    "trash-cancel-purge",
                                    "Cancel",
                                    WorkflowMsg::TrashCancelConfirm,
                                ))
                                .child(primary(
                                    &format!("trash-confirm-purge-{i}"),
                                    "Delete forever",
                                    WorkflowMsg::TrashConfirmPurge,
                                ))
                        } else {
                            let actions = if preview {
                                actions
                                    .child(button(
                                        "trash-close",
                                        "Cancel",
                                        WorkflowMsg::TrashPreview(None),
                                    ))
                                    .child(primary(
                                        &format!("trash-restore-{i}"),
                                        "Restore",
                                        WorkflowMsg::TrashRestore(i),
                                    ))
                            } else {
                                actions.child(symbol(
                                    &format!("trash-preview-{i}"),
                                    "eye",
                                    "Preview item",
                                    WorkflowMsg::TrashPreview(Some(i)),
                                ))
                            };
                            actions.child(symbol(
                                &format!("trash-purge-{i}"),
                                "trash",
                                "Delete forever",
                                WorkflowMsg::TrashRequestPurge(i),
                            ))
                        };
                        let detail = if purge {
                            "You cannot undo this."
                        } else if preview && !login.username.is_empty() {
                            &login.username
                        } else {
                            login.kind.label()
                        };
                        el("li")
                            .class("trash-row")
                            .key(i)
                            .child(el("span").class("item-symbol").child(icon(
                                login.kind.icon(),
                                20,
                                1.8,
                            )))
                            .child(if preview {
                                details("trash-row-detail", &login.title, detail)
                            } else {
                                el("div")
                                    .class("trash-row-detail")
                                    .child(el("strong").text(format!(
                                        "Deleted {}",
                                        login.kind.label().to_lowercase()
                                    )))
                                    .children(purge.then(|| el("small").text(detail)))
                            })
                            .child(actions)
                    })),
            ),
        )
    }

    pub(crate) fn backups_view(&self) -> El<Msg> {
        if self.store.backed_by_vault() {
            return workspace(page(Page::Backups, "", None).child(empty(
                "archive",
                "Backups unavailable",
                "This preview cannot save or restore backups for this vault.",
            )));
        }
        let state = &self.workflows;
        let mut panel = page(
            Page::Backups,
            "Snapshots stay in memory while this demo is open.",
            None,
        )
        .children(state.backup_notice.as_deref().map(notice));
        if let Some(id) = &state.backup_restore_id {
            let older = state
                .backups
                .iter()
                .any(|b| &b.id == id && b.older_than_current);
            panel = panel.child(
                el("div")
                    .class("workflow-confirm")
                    .child(el("strong").text(format!("Replace the current items with {id}?")))
                    .children(older.then(|| {
                        button(
                            "backup-accept-rollback",
                            if state.backup_rollback_accepted {
                                "Older snapshot accepted"
                            } else {
                                "Allow this older snapshot"
                            },
                            WorkflowMsg::BackupAcceptRollback,
                        )
                        .attr(
                            "aria-pressed",
                            if state.backup_rollback_accepted {
                                "true"
                            } else {
                                "false"
                            },
                        )
                    }))
                    .child(
                        el("div")
                            .class("workflow-actions")
                            .child(button(
                                "backup-cancel-restore",
                                "Cancel",
                                WorkflowMsg::BackupCancelRestore,
                            ))
                            .child(primary(
                                "backup-confirm-restore",
                                "Restore snapshot",
                                WorkflowMsg::BackupConfirmRestore,
                            )),
                    ),
            );
            return workspace(panel);
        }
        let list = el("div")
            .class("backup-list utility-list")
            .child(
                el("article")
                    .child(icon("folder", 21, 1.8))
                    .child(setting(
                        "Save a snapshot",
                        "Keep a copy of your current demo items.",
                    ))
                    .child(primary(
                        "backup-create",
                        "Save snapshot",
                        WorkflowMsg::BackupCreate,
                    )),
            )
            .children(state.backups.iter().map(|b| {
                let id = &b.id;
                let label = format!(
                    "{} · {}",
                    quantity(b.item_count, "item"),
                    if b.verified {
                        "Verified"
                    } else {
                        "Verification failed"
                    }
                );
                el("article")
                    .key(id.as_str())
                    .child(icon(
                        if b.verified { "shield" } else { "shield-alert" },
                        21,
                        1.8,
                    ))
                    .child(setting(id, &label))
                    .child(
                        el("div")
                            .class("workflow-actions")
                            .child(button(
                                &format!("backup-verify-{id}"),
                                "Verify",
                                WorkflowMsg::BackupVerify(id.clone()),
                            ))
                            .child(
                                button(
                                    &format!("backup-restore-{id}"),
                                    "Restore",
                                    WorkflowMsg::BackupRequestRestore(id.clone()),
                                )
                                .attr_if(
                                    "disabled",
                                    "",
                                    !b.verified,
                                ),
                            ),
                    )
            }));
        workspace(panel.child(list))
    }
}
