use super::*;
use crate::integrations::{
    ApprovalDecision, BrowserApprovalKind, ForkChoice, IntegrationMsg, KeyRotationStage,
    UpdateStatus,
};
use crate::workflows::WorkflowMsg;

fn imsg(msg: IntegrationMsg) -> Msg {
    Msg::Workflow(WorkflowMsg::Integration(msg))
}

impl Desktop {
    pub(super) fn account_panel(&self) -> El<Msg> {
        let acct = &self.integrations.account;
        let status_text = if acct.linked {
            acct.account_label
                .as_deref()
                .unwrap_or("Linked to Sesame service")
        } else {
            "Local-only mode. Link a Sesame account or a self-hosted server to enable Sync."
        };
        let mut group = el("div").class("settings-groups").key("account");
        if let Some(notice) = &acct.notice {
            group = group.child(
                el("p")
                    .class("workflow-notice")
                    .attr("role", "status")
                    .text(notice),
            );
        }
        if let Some(err) = acct.error {
            group = group.child(
                el("p")
                    .class("workflow-notice danger")
                    .attr("role", "alert")
                    .text(err),
            );
        }
        group = group
            .child(
                el("section")
                    .class("settings-group")
                    .child(el("h3").text("Service connection"))
                    .child(
                        el("div").class("settings-list").child(
                            el("article")
                                .child(
                                    el("div")
                                        .class("setting-copy")
                                        .child(el("strong").text(if acct.linked {
                                            "Connected"
                                        } else {
                                            "Not linked"
                                        }))
                                        .child(el("p").text(status_text)),
                                )
                                .child(el("div").class("workflow-actions").child(if acct.linked {
                                    el("button")
                                        .id("account-disconnect")
                                        .attr("type", "button")
                                        .class("secondary-button")
                                        .on_click(imsg(IntegrationMsg::AccountDisconnect))
                                        .text("Disconnect")
                                } else {
                                    el("button")
                                        .id("account-link-default")
                                        .attr("type", "button")
                                        .class("primary-button")
                                        .on_click(imsg(IntegrationMsg::AccountLinkDefault))
                                        .text("Link Sesame account")
                                })),
                        ),
                    ),
            )
            .child(
                el("section")
                    .class("settings-group")
                    .child(el("h3").text("Self-hosted server"))
                    .child(
                        el("div")
                            .class("workflow-form")
                            .child(
                                el("div")
                                    .class("workflow-field")
                                    .child(
                                        el("label")
                                            .attr("for", "account-custom-server")
                                            .text("Server origin URL"),
                                    )
                                    .child(
                                        el("input")
                                            .id("account-custom-server")
                                            .attr("type", "text")
                                            .attr("placeholder", "https://vault.example")
                                            .attr("value", &acct.custom_server_input)
                                            .on_input(|v| {
                                                imsg(IntegrationMsg::AccountCustomInput(v))
                                            }),
                                    ),
                            )
                            .child(
                                el("div")
                                    .class("workflow-actions")
                                    .child(
                                        el("button")
                                            .id("account-inspect-custom")
                                            .attr("type", "button")
                                            .class("secondary-button")
                                            .on_click(imsg(IntegrationMsg::AccountInspectCustom))
                                            .text("Inspect server"),
                                    )
                                    .child(
                                        el("button")
                                            .id("account-link-custom")
                                            .attr("type", "button")
                                            .class("secondary-button")
                                            .on_click(imsg(IntegrationMsg::AccountLinkCustom))
                                            .text("Link custom server"),
                                    ),
                            ),
                    ),
            );
        group
    }

    pub(super) fn sync_panel(&self) -> El<Msg> {
        let sync = &self.integrations.sync;
        let mut group = el("div").class("settings-groups").key("sync");
        if let Some(notice) = &sync.notice {
            group = group.child(
                el("p")
                    .class("workflow-notice")
                    .attr("role", "status")
                    .text(notice),
            );
        }
        if let Some(err) = sync.error {
            group = group.child(
                el("p")
                    .class("workflow-notice danger")
                    .attr("role", "alert")
                    .text(err),
            );
        }
        let status_copy = if sync.enabled {
            format!(
                "Sync active. Last run: {}. Total runs: {}.",
                sync.last_sync.as_deref().unwrap_or("Never"),
                sync.sync_count
            )
        } else {
            "Sync is off on this device. Enable Sync to back up encrypted vault changes across paired devices.".into()
        };
        let mut status_actions = el("div").class("workflow-actions");
        if sync.enabled {
            status_actions = status_actions
                .child(
                    el("button")
                        .id("sync-now")
                        .attr("type", "button")
                        .class("primary-button")
                        .on_click(imsg(IntegrationMsg::SyncNow))
                        .text("Sync now"),
                )
                .child(
                    el("button")
                        .id("sync-disable")
                        .attr("type", "button")
                        .class("secondary-button")
                        .on_click(imsg(IntegrationMsg::SyncDisable))
                        .text("Disable Sync"),
                );
        } else {
            status_actions = status_actions.child(
                el("button")
                    .id("sync-enable")
                    .attr("type", "button")
                    .class("primary-button")
                    .on_click(imsg(IntegrationMsg::SyncEnable))
                    .text("Enable Sync"),
            );
        }
        status_actions = status_actions
            .child(
                el("button")
                    .id("sync-check-fork")
                    .attr("type", "button")
                    .class("secondary-button")
                    .on_click(imsg(IntegrationMsg::SyncCheckFork))
                    .text("Check for conflicts"),
            )
            .child(
                el("button")
                    .id("sync-request-reset")
                    .attr("type", "button")
                    .class("text-button")
                    .on_click(imsg(IntegrationMsg::SyncRequestReset))
                    .text("Reset Sync vault"),
            );
        group = group.child(
            el("section")
                .class("settings-group")
                .child(el("h3").text("Sync status"))
                .child(
                    el("div").class("settings-list").child(
                        el("article")
                            .child(
                                el("div")
                                    .class("setting-copy")
                                    .child(el("strong").text(if sync.enabled {
                                        "Sync enabled"
                                    } else {
                                        "Sync off"
                                    }))
                                    .child(el("p").text(status_copy)),
                            )
                            .child(status_actions),
                    ),
                ),
        );
        if sync.reset_confirm {
            group = group.child(
                el("div")
                    .class("workflow-confirm")
                    .child(el("strong").text("Reset remote Sync vault?"))
                    .child(el("p").text("This clears remote Sync history and unpairs other devices. Local vault entries stay intact."))
                    .child(
                        el("div")
                            .class("workflow-actions")
                            .child(
                                el("button")
                                    .id("sync-confirm-reset")
                                    .attr("type", "button")
                                    .class("secondary-button")
                                    .on_click(imsg(IntegrationMsg::SyncConfirmReset))
                                    .text("Confirm reset"),
                            )
                            .child(
                                el("button")
                                    .id("sync-cancel-reset")
                                    .attr("type", "button")
                                    .class("text-button")
                                    .on_click(imsg(IntegrationMsg::SyncCancelReset))
                                    .text("Cancel"),
                            ),
                    ),
            );
        }
        if sync.fork_detected {
            group = group.child(
                el("div")
                    .id("sync-fork-panel")
                    .class("workflow-confirm")
                    .child(el("strong").text("Sync conflict detected"))
                    .child(el("p").text(&sync.fork_local_summary))
                    .child(el("p").text(&sync.fork_remote_summary))
                    .child(
                        el("div")
                            .class("workflow-actions")
                            .child(
                                el("button")
                                    .id("sync-resolve-local")
                                    .attr("type", "button")
                                    .class("secondary-button")
                                    .on_click(imsg(IntegrationMsg::SyncResolveFork(
                                        ForkChoice::KeepLocal,
                                    )))
                                    .text("Keep local"),
                            )
                            .child(
                                el("button")
                                    .id("sync-resolve-remote")
                                    .attr("type", "button")
                                    .class("secondary-button")
                                    .on_click(imsg(IntegrationMsg::SyncResolveFork(
                                        ForkChoice::UseRemote,
                                    )))
                                    .text("Use remote"),
                            ),
                    ),
            );
        }
        let device_rows = el("ul")
            .class("workflow-list")
            .children(sync.devices.iter().map(|dev| {
                let mut actions = el("div").class("workflow-actions");
                if dev.key_version < 2 {
                    actions = actions.child(
                        el("button")
                            .id(&format!("sync-upgrade-{}", dev.id))
                            .attr("type", "button")
                            .class("secondary-button")
                            .on_click(imsg(IntegrationMsg::SyncUpgradeDeviceKey(dev.id.clone())))
                            .text("Upgrade key"),
                    );
                }
                if !dev.current {
                    actions = actions.child(
                        el("button")
                            .id(&format!("sync-remove-{}", dev.id))
                            .attr("type", "button")
                            .class("text-button")
                            .on_click(imsg(IntegrationMsg::SyncRemoveDevice(dev.id.clone())))
                            .text("Remove"),
                    );
                }
                el("li")
                    .key(dev.id.clone())
                    .class("workflow-row")
                    .child(
                        el("div")
                            .class("workflow-row-main")
                            .child(el("strong").text(&dev.name))
                            .child(el("small").text(format!(
                                "Key v{}{}",
                                dev.key_version,
                                if dev.current {
                                    " · Current device"
                                } else {
                                    ""
                                }
                            ))),
                    )
                    .child(actions)
            }));
        let mut pairing_section = el("section")
            .class("settings-group")
            .child(el("h3").text("Devices and key rotation"))
            .child(device_rows)
            .child(
                el("div")
                    .class("workflow-form")
                    .child(
                        el("div")
                            .class("workflow-field")
                            .child(
                                el("label")
                                    .attr("for", "sync-join-code")
                                    .text("Pairing code from second device"),
                            )
                            .child(
                                el("input")
                                    .id("sync-join-code")
                                    .attr("type", "password")
                                    .secret_value(&sync.join_code_input)
                                    .on_secret_input(|s| {
                                        imsg(IntegrationMsg::SyncJoinCodeInput(s))
                                    }),
                            ),
                    )
                    .child(
                        el("div")
                            .class("workflow-actions")
                            .child(
                                el("button")
                                    .id("sync-generate-pairing")
                                    .attr("type", "button")
                                    .class("secondary-button")
                                    .on_click(imsg(IntegrationMsg::SyncGeneratePairing))
                                    .text("Generate pairing code"),
                            )
                            .child(
                                el("button")
                                    .id("sync-approve-pairing")
                                    .attr("type", "button")
                                    .class("secondary-button")
                                    .on_click(imsg(IntegrationMsg::SyncApprovePairing))
                                    .text("Approve device"),
                            )
                            .child(
                                el("button")
                                    .id("sync-cancel-pairing")
                                    .attr("type", "button")
                                    .class("text-button")
                                    .on_click(imsg(IntegrationMsg::SyncCancelPairing))
                                    .text("Cancel pairing"),
                            ),
                    ),
            );
        if let Some(code) = &sync.pairing_code {
            pairing_section = pairing_section.child(
                el("p")
                    .id("sync-pairing-code-display")
                    .class("workflow-code")
                    .text(code.expose()),
            );
        }
        match &sync.key_rotation {
            KeyRotationStage::Idle => {
                pairing_section = pairing_section.child(
                    el("div").class("workflow-actions").child(
                        el("button")
                            .id("sync-prepare-rotation")
                            .attr("type", "button")
                            .class("secondary-button")
                            .on_click(imsg(IntegrationMsg::SyncPrepareKeyRotation))
                            .text("Rotate vault key"),
                    ),
                );
            }
            KeyRotationStage::Prepared { new_kit } => {
                pairing_section = pairing_section.child(
                    el("div")
                        .class("workflow-confirm")
                        .child(el("strong").text("Confirm your replacement recovery kit"))
                        .child(el("code").class("workflow-code").text(new_kit.expose()))
                        .child(
                            el("div")
                                .class("workflow-actions")
                                .child(
                                    el("button")
                                        .id("sync-confirm-rotation")
                                        .attr("type", "button")
                                        .class("secondary-button")
                                        .on_click(imsg(IntegrationMsg::SyncConfirmKeyRotation))
                                        .text("Confirm new kit"),
                                )
                                .child(
                                    el("button")
                                        .id("sync-cancel-rotation")
                                        .attr("type", "button")
                                        .class("text-button")
                                        .on_click(imsg(IntegrationMsg::SyncCancelKeyRotation))
                                        .text("Cancel rotation"),
                                ),
                        ),
                );
            }
        }
        group = group.child(pairing_section);
        if !sync.conflict_backups.is_empty() {
            group = group.child(
                el("section")
                    .class("settings-group")
                    .child(el("h3").text("Conflict backups"))
                    .child(el("ul").class("workflow-list").children(
                        sync.conflict_backups.iter().map(|b| {
                            el("li")
                                .key(b.id.clone())
                                .class("workflow-row")
                                .child(
                                    el("div")
                                        .class("workflow-row-main")
                                        .child(el("strong").text(&b.id))
                                        .child(
                                            el("small")
                                                .text(format!("{} · {}", b.summary, b.created_at)),
                                        ),
                                )
                                .child(
                                    el("button")
                                        .id(&format!("sync-restore-backup-{}", b.id))
                                        .attr("type", "button")
                                        .class("secondary-button")
                                        .on_click(imsg(IntegrationMsg::SyncRestoreConflictBackup(
                                            b.id.clone(),
                                        )))
                                        .text(if b.restored { "Restored" } else { "Restore" }),
                                )
                        }),
                    )),
            );
        }
        group
    }

    pub(super) fn browser_panel(&self) -> El<Msg> {
        let br = &self.integrations.browser;
        let mut group = el("div").class("settings-groups").key("browser");
        if let Some(notice) = &br.notice {
            group = group.child(
                el("p")
                    .class("workflow-notice")
                    .attr("role", "status")
                    .text(notice),
            );
        }
        if let Some(err) = br.error {
            group = group.child(
                el("p")
                    .class("workflow-notice danger")
                    .attr("role", "alert")
                    .text(err),
            );
        }
        group = group
            .child(
                el("section")
                    .class("settings-group")
                    .child(el("h3").text("Extension pairing"))
                    .child(
                        el("div").class("settings-list").child(
                            el("article")
                                .child(
                                    el("div")
                                        .class("setting-copy")
                                        .child(el("strong").text(if br.paired {
                                            br.paired_browser.as_deref().unwrap_or("Paired")
                                        } else {
                                            "Not paired"
                                        }))
                                        .child(el("p").text(format!(
                                            "Native host: {}. Resolved approvals: {}.",
                                            if br.installed {
                                                "Ready"
                                            } else {
                                                "Needs repair"
                                            },
                                            br.resolved_count
                                        ))),
                                )
                                .child(
                                    el("div")
                                        .class("workflow-actions")
                                        .child(
                                            el("button")
                                                .id("browser-toggle-pair")
                                                .attr("type", "button")
                                                .class("primary-button")
                                                .on_click(imsg(IntegrationMsg::BrowserTogglePair))
                                                .text(if br.paired {
                                                    "Unpair browser"
                                                } else {
                                                    "Pair browser"
                                                }),
                                        )
                                        .child(
                                            el("button")
                                                .id("browser-repair")
                                                .attr("type", "button")
                                                .class("secondary-button")
                                                .on_click(imsg(IntegrationMsg::BrowserRepair))
                                                .text("Repair host"),
                                        ),
                                ),
                        ),
                    ),
            )
            .child(
                el("section")
                    .class("settings-group")
                    .child(el("h3").text("Never-save sites"))
                    .child(
                        el("div")
                            .class("workflow-form")
                            .child(
                                el("div")
                                    .class("workflow-field")
                                    .child(
                                        el("label")
                                            .attr("for", "browser-never-save-input")
                                            .text("Site URL"),
                                    )
                                    .child(
                                        el("input")
                                            .id("browser-never-save-input")
                                            .attr("type", "text")
                                            .attr("placeholder", "https://site.example")
                                            .attr("value", &br.never_save_input)
                                            .on_input(|v| {
                                                imsg(IntegrationMsg::BrowserNeverSaveInput(v))
                                            }),
                                    ),
                            )
                            .child(
                                el("div").class("workflow-actions").child(
                                    el("button")
                                        .id("browser-add-never-save")
                                        .attr("type", "button")
                                        .class("secondary-button")
                                        .on_click(imsg(IntegrationMsg::BrowserAddNeverSave))
                                        .text("Add site"),
                                ),
                            ),
                    )
                    .child(el("ul").class("workflow-list").children(
                        br.never_save_sites.iter().enumerate().map(|(idx, site)| {
                            el("li")
                                .key(site.clone())
                                .class("workflow-row")
                                .child(
                                    el("div")
                                        .class("workflow-row-main")
                                        .child(el("strong").text(site)),
                                )
                                .child(
                                    el("button")
                                        .id(&format!("browser-remove-never-save-{idx}"))
                                        .attr("type", "button")
                                        .class("text-button")
                                        .on_click(imsg(IntegrationMsg::BrowserRemoveNeverSave(
                                            site.clone(),
                                        )))
                                        .text("Remove"),
                                )
                        }),
                    )),
            );
        if !br.pending_changes.is_empty() {
            group = group.child(
                el("section")
                    .class("settings-group")
                    .child(el("h3").text("Pending browser updates"))
                    .child(el("ul").class("workflow-list").children(
                        br.pending_changes.iter().map(|chg| {
                            el("li")
                                .key(chg.id)
                                .class("workflow-row")
                                .child(
                                    el("div")
                                        .class("workflow-row-main")
                                        .child(el("strong").text(&chg.title))
                                        .child(
                                            el("small")
                                                .text(format!("{} · {}", chg.origin, chg.detail)),
                                        ),
                                )
                                .child(
                                    el("div")
                                        .class("workflow-actions")
                                        .child(
                                            el("button")
                                                .id(&format!("browser-keep-change-{}", chg.id))
                                                .attr("type", "button")
                                                .class("secondary-button")
                                                .on_click(imsg(
                                                    IntegrationMsg::BrowserKeepPendingChange(
                                                        chg.id,
                                                    ),
                                                ))
                                                .text("Keep"),
                                        )
                                        .child(
                                            el("button")
                                                .id(&format!("browser-goback-change-{}", chg.id))
                                                .attr("type", "button")
                                                .class("secondary-button")
                                                .on_click(imsg(
                                                    IntegrationMsg::BrowserGoBackPendingChange(
                                                        chg.id,
                                                    ),
                                                ))
                                                .text("Go back"),
                                        )
                                        .child(
                                            el("button")
                                                .id(&format!("browser-discard-change-{}", chg.id))
                                                .attr("type", "button")
                                                .class("text-button")
                                                .on_click(imsg(
                                                    IntegrationMsg::BrowserDiscardPendingChange(
                                                        chg.id,
                                                    ),
                                                ))
                                                .text("Discard"),
                                        ),
                                )
                        }),
                    )),
            );
        }
        group
    }

    pub(super) fn extras_panel(&self) -> El<Msg> {
        let aliases = &self.integrations.aliases;
        let term = &self.integrations.terminal;
        let shell = &self.integrations.shell;
        let mut group = el("div").class("settings-groups").key("extras");
        for notice in [&shell.notice, &aliases.notice, &term.notice]
            .into_iter()
            .flatten()
        {
            group = group.child(
                el("p")
                    .class("workflow-notice")
                    .attr("role", "status")
                    .text(notice),
            );
        }
        for err in [shell.shortcut_error, aliases.error].into_iter().flatten() {
            group = group.child(
                el("p")
                    .class("workflow-notice danger")
                    .attr("role", "alert")
                    .text(err),
            );
        }
        group = group
            .child(
                el("section")
                    .class("settings-group")
                    .child(el("h3").text("Desktop shell and Quick Access"))
                    .child(
                        el("div")
                            .class("settings-list")
                            .child(
                                el("article")
                                    .child(
                                        el("div")
                                            .class("setting-copy")
                                            .child(el("strong").text("System tray"))
                                            .child(el("p").text("Keep Sesame in the system tray for quick reopening.")),
                                    )
                                    .child(
                                        el("button")
                                            .id("shell-toggle-tray")
                                            .attr("type", "button")
                                            .class("secondary-button")
                                            .on_click(imsg(IntegrationMsg::ShellToggleTray))
                                            .text(if shell.tray_enabled { "Enabled" } else { "Disabled" }),
                                    ),
                            )
                            .child(
                                el("article")
                                    .child(
                                        el("div")
                                            .class("setting-copy")
                                            .child(el("strong").text("Start at sign-in"))
                                            .child(el("p").text("Launch Sesame when you sign in to your desktop.")),
                                    )
                                    .child(
                                        el("div")
                                            .class("workflow-actions")
                                            .child(
                                                el("button")
                                                    .id("shell-toggle-autostart")
                                                    .attr("type", "button")
                                                    .class("secondary-button")
                                                    .on_click(imsg(
                                                        IntegrationMsg::ShellToggleAutostart,
                                                    ))
                                                    .text(if shell.autostart_enabled {
                                                        "Enabled"
                                                    } else {
                                                        "Disabled"
                                                    }),
                                            )
                                            .child(
                                                el("button")
                                                    .id("shell-toggle-minimized")
                                                    .attr("type", "button")
                                                    .class("secondary-button")
                                                    .on_click(imsg(
                                                        IntegrationMsg::ShellToggleMinimized,
                                                    ))
                                                    .text(if shell.start_minimized {
                                                        "Minimized: On"
                                                    } else {
                                                        "Minimized: Off"
                                                    }),
                                            ),
                                    ),
                            ),
                    )
                    .child(
                        el("div")
                            .class("workflow-form")
                            .child(
                                el("div")
                                    .class("workflow-field")
                                    .child(
                                        el("label")
                                            .attr("for", "shell-shortcut-input")
                                            .text("Quick Access shortcut"),
                                    )
                                    .child(
                                        el("input")
                                            .id("shell-shortcut-input")
                                            .attr("type", "text")
                                            .attr("value", &shell.shortcut_input)
                                            .on_input(|v| {
                                                imsg(IntegrationMsg::ShellShortcutInput(v))
                                            }),
                                    ),
                            )
                            .child(
                                el("button")
                                    .id("shell-apply-shortcut")
                                    .attr("type", "button")
                                    .class("secondary-button")
                                    .on_click(imsg(IntegrationMsg::ShellApplyShortcut))
                                    .text("Save shortcut"),
                            ),
                    ),
            )
            .child(
                el("section")
                    .class("settings-group")
                    .child(el("h3").text("Email aliases"))
                    .child(
                        el("div")
                            .class("workflow-form")
                            .child(
                                el("div")
                                    .class("workflow-form-row")
                                    .child(
                                        el("div")
                                            .class("workflow-field")
                                            .child(
                                                el("label")
                                                    .attr("for", "alias-provider")
                                                    .text("Provider"),
                                            )
                                            .child(
                                                el("input")
                                                    .id("alias-provider")
                                                    .attr("type", "text")
                                                    .attr("value", &aliases.provider)
                                                    .on_input(|v| {
                                                        imsg(IntegrationMsg::AliasProvider(v))
                                                    }),
                                            ),
                                    )
                                    .child(
                                        el("div")
                                            .class("workflow-field")
                                            .child(
                                                el("label")
                                                    .attr("for", "alias-endpoint")
                                                    .text("Endpoint URL"),
                                            )
                                            .child(
                                                el("input")
                                                    .id("alias-endpoint")
                                                    .attr("type", "text")
                                                    .attr("value", &aliases.endpoint)
                                                    .on_input(|v| {
                                                        imsg(IntegrationMsg::AliasEndpoint(v))
                                                    }),
                                            ),
                                    )
                                    .child(
                                        el("div")
                                            .class("workflow-field")
                                            .child(
                                                el("label")
                                                    .attr("for", "alias-token")
                                                    .text("API token"),
                                            )
                                            .child(
                                                el("input")
                                                    .id("alias-token")
                                                    .attr("type", "password")
                                                    .secret_value(&aliases.token_input)
                                                    .on_secret_input(|s| {
                                                        imsg(IntegrationMsg::AliasToken(s))
                                                    }),
                                            ),
                                    ),
                            )
                            .child(
                                el("div")
                                    .class("workflow-actions")
                                    .child(
                                        el("button")
                                            .id("alias-save")
                                            .attr("type", "button")
                                            .class("primary-button")
                                            .on_click(imsg(IntegrationMsg::AliasSave))
                                            .text("Save alias settings"),
                                    )
                                    .child(
                                        el("button")
                                            .id("alias-remove")
                                            .attr("type", "button")
                                            .class("text-button")
                                            .on_click(imsg(IntegrationMsg::AliasRemove))
                                            .text("Remove settings"),
                                    ),
                            )
                            .child(
                                el("div")
                                    .class("workflow-form-row")
                                    .child(
                                        el("div")
                                            .class("workflow-field")
                                            .child(
                                                el("label")
                                                    .attr("for", "alias-draft-label")
                                                    .text("New alias label"),
                                            )
                                            .child(
                                                el("input")
                                                    .id("alias-draft-label")
                                                    .attr("type", "text")
                                                    .attr("value", &aliases.draft_label)
                                                    .on_input(|v| {
                                                        imsg(IntegrationMsg::AliasDraftLabel(v))
                                                    }),
                                            ),
                                    )
                                    .child(
                                        el("button")
                                            .id("alias-create")
                                            .attr("type", "button")
                                            .class("secondary-button")
                                            .on_click(imsg(IntegrationMsg::AliasCreate))
                                            .text("Create alias"),
                                    ),
                            )
                            .children((!aliases.created_aliases.is_empty()).then(|| {
                                el("ul").class("workflow-list").children(
                                    aliases.created_aliases.iter().map(|addr| {
                                        el("li")
                                            .key(addr.as_str())
                                            .class("workflow-row")
                                            .child(
                                                el("div")
                                                    .class("workflow-row-main")
                                                    .child(el("strong").text(vault_text(addr))),
                                            )
                                    }),
                                )
                            })),
                    ),
            )
            .child(
                el("section")
                    .class("settings-group")
                    .child(el("h3").text("Terminal approvals"))
                    .child(
                        el("div")
                            .class("settings-list")
                            .child(
                                el("article")
                                    .child(
                                        el("div")
                                            .class("setting-copy")
                                            .child(el("strong").text("CLI access"))
                                            .child(el("p").text(format!(
                                                "Clears copied terminal secrets after {} seconds.",
                                                term.clipboard_clear_secs
                                            ))),
                                    )
                                    .child(
                                        el("div")
                                            .class("workflow-actions")
                                            .child(
                                                el("button")
                                                    .id("terminal-toggle")
                                                    .attr("type", "button")
                                                    .class("secondary-button")
                                                    .on_click(imsg(IntegrationMsg::TerminalToggle))
                                                    .text(if term.enabled {
                                                        "Enabled"
                                                    } else {
                                                        "Disabled"
                                                    }),
                                            )
                                            .children([15u32, 30, 60].into_iter().map(|secs| {
                                                el("button")
                                                    .key(secs)
                                                    .id(&format!("terminal-clip-{secs}"))
                                                    .attr("type", "button")
                                                    .class("workflow-tab")
                                                    .class_if(
                                                        "active",
                                                        term.clipboard_clear_secs == secs,
                                                    )
                                                    .on_click(imsg(
                                                        IntegrationMsg::TerminalClipboardSecs(secs),
                                                    ))
                                                    .text(format!("{secs} s"))
                                            }))
                                            .child(
                                                el("button")
                                                    .id("terminal-forget-all")
                                                    .attr("type", "button")
                                                    .class("text-button")
                                                    .on_click(imsg(
                                                        IntegrationMsg::TerminalForgetAll,
                                                    ))
                                                    .text("Forget all"),
                                            ),
                                    ),
                            ),
                    )
                    .child(el("ul").class("workflow-list").children(
                        term.permissions.iter().map(|perm| {
                            el("li")
                                .key(perm.id.clone())
                                .class("workflow-row")
                                .child(
                                    el("div")
                                        .class("workflow-row-main")
                                        .child(el("strong").text(&perm.label))
                                        .child(el("small").text(&perm.scope)),
                                )
                                .child(
                                    el("button")
                                        .id(&format!("terminal-revoke-{}", perm.id))
                                        .attr("type", "button")
                                        .class("text-button")
                                        .on_click(imsg(IntegrationMsg::TerminalRevokePermission(
                                            perm.id.clone(),
                                        )))
                                        .text("Revoke"),
                                )
                        }),
                    )),
            );
        group
    }

    pub(super) fn about_panel(&self) -> El<Msg> {
        let about = &self.integrations.about;
        let update_copy = match &about.update_status {
            UpdateStatus::UnsupportedOnLinux => {
                "In-app updates stay off on Linux. Update Sesame through your system package."
            }
            UpdateStatus::Idle => "Desktop update checks are not wired to a live server yet.",
            UpdateStatus::Checking => "Preview: checking update state.",
            UpdateStatus::UpToDate => {
                "Preview check finished. No live update server was contacted."
            }
            UpdateStatus::Available {
                receipt_verified: true,
                ..
            } => "A signed update receipt is ready to install.",
            UpdateStatus::Available {
                receipt_verified: false,
                ..
            } => "Update receipt verification is required before install.",
            UpdateStatus::Cancelled => "Update check cancelled.",
        };
        let mut group = el("div").class("settings-groups").key("about");
        if let Some(err) = about.link_error {
            group = group.child(
                el("p")
                    .class("workflow-notice danger")
                    .attr("role", "alert")
                    .text(err),
            );
        }
        let mut update_row = el("article").child(
            el("div")
                .class("setting-copy")
                .child(el("strong").text("Desktop updates"))
                .child(el("p").text(update_copy)),
        );
        if about.updates_supported {
            update_row = update_row.child(
                el("div")
                    .class("workflow-actions")
                    .child(
                        el("button")
                            .id("about-check-update")
                            .attr("type", "button")
                            .class("secondary-button")
                            .on_click(imsg(IntegrationMsg::UpdateCheck))
                            .text("Check for updates"),
                    )
                    .child(
                        el("button")
                            .id("about-cancel-update")
                            .attr("type", "button")
                            .class("text-button")
                            .on_click(imsg(IntegrationMsg::UpdateCancel))
                            .text("Cancel"),
                    ),
            );
        }
        group
            .child(
                el("section")
                    .class("settings-group")
                    .child(el("h3").text("About Sesame"))
                    .child(
                        el("div")
                            .class("settings-list")
                            .child(
                                el("article")
                                    .child(
                                        el("div")
                                            .class("setting-copy")
                                            .child(el("strong").text("Sesame native UI"))
                                            .child(el("p").text("Local-first encrypted password manager built on Lattice.")),
                                    )
                                    .child(
                                        el("button")
                                            .id("about-open-docs")
                                            .attr("type", "button")
                                            .class("secondary-button")
                                            .on_click(imsg(IntegrationMsg::OpenExternalUrl(
                                                "https://usesesame.com".into(),
                                            )))
                                            .text("Open website"),
                                    ),
                            )
                            .child(update_row),
                    ),
            )
    }

    pub(super) fn approval_dialog(&self) -> Option<El<Msg>> {
        if let Some(pending) = &self.integrations.browser.pending_approval {
            let id = pending.id;
            let mut footer = el("footer").class("login-actions-bar").child(
                el("button")
                    .id("approval-decline")
                    .attr("type", "button")
                    .class("text-button")
                    .on_click(imsg(IntegrationMsg::BrowserResolveApproval(
                        id,
                        ApprovalDecision::Decline,
                    )))
                    .text("Decline"),
            );
            if pending.kind.supports_never_save() {
                footer = footer.child(
                    el("button")
                        .id("approval-never-save")
                        .attr("type", "button")
                        .class("secondary-button")
                        .on_click(imsg(IntegrationMsg::BrowserResolveApproval(
                            id,
                            ApprovalDecision::NeverSave,
                        )))
                        .text("Never for this site"),
                );
            }
            footer = footer.child(
                el("button")
                    .id("approval-approve")
                    .attr("type", "button")
                    .class("primary-button")
                    .on_click(imsg(IntegrationMsg::BrowserResolveApproval(
                        id,
                        ApprovalDecision::Approve,
                    )))
                    .text("Approve"),
            );
            return Some(
                el("div")
                    .class("modal-backdrop native-editor")
                    .modal(
                        "approval-heading",
                        "approval-decline",
                        SEARCH_ID,
                        imsg(IntegrationMsg::BrowserResolveApproval(
                            id,
                            ApprovalDecision::Decline,
                        )),
                    )
                    .child(
                        el("section")
                            .class("modal login-editor confirm-edit")
                            .child(
                                el("header").class("editor-header").child(
                                    el("h2").id("approval-heading").text(pending.kind.label()),
                                ),
                            )
                            .child(
                                el("div")
                                    .class("editor-fields")
                                    .child(el("p").text(format!("Origin: {}", pending.origin)))
                                    .child(el("p").text(&pending.summary)),
                            )
                            .child(footer),
                    ),
            );
        }
        if let Some(req) = &self.integrations.terminal.pending_request {
            let id = req.id;
            return Some(
                el("div")
                    .class("modal-backdrop native-editor")
                    .modal(
                        "approval-heading",
                        "approval-decline",
                        SEARCH_ID,
                        imsg(IntegrationMsg::TerminalResolve(id, false)),
                    )
                    .child(
                        el("section")
                            .class("modal login-editor confirm-edit")
                            .child(
                                el("header").class("editor-header").child(
                                    el("h2").id("approval-heading").text("Terminal request"),
                                ),
                            )
                            .child(
                                el("div")
                                    .class("editor-fields")
                                    .child(el("p").text(format!("Command: {}", req.command)))
                                    .child(el("p").text(format!("Item: {}", req.item_label))),
                            )
                            .child(
                                el("footer")
                                    .class("login-actions-bar")
                                    .child(
                                        el("button")
                                            .id("approval-decline")
                                            .attr("type", "button")
                                            .class("text-button")
                                            .on_click(imsg(IntegrationMsg::TerminalResolve(
                                                id, false,
                                            )))
                                            .text("Deny"),
                                    )
                                    .child(
                                        el("button")
                                            .id("approval-approve")
                                            .attr("type", "button")
                                            .class("primary-button")
                                            .on_click(imsg(IntegrationMsg::TerminalResolve(
                                                id, true,
                                            )))
                                            .text("Approve"),
                                    ),
                            ),
                    ),
            );
        }
        None
    }

    pub(super) fn trigger_sample_browser_approval(&mut self) {
        self.integrations.browser.pending_approval =
            Some(crate::integrations::PendingBrowserApproval {
                id: 99,
                kind: BrowserApprovalKind::LoginFill,
                origin: "https://github.com".into(),
                summary: "Fill login GitHub for alex-example".into(),
            });
    }
}
