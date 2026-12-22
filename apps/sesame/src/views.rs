use super::*;
use crate::backend::{RecordKind, RetentionPolicy};
use crate::crypto_util::totp_code;
use crate::shell::opening_panel;
use crate::workflows::{SetupStage, WorkflowMsg};

fn setup_lock_button() -> El<Msg> {
    el("button")
        .id("setup-interrupt-recovery")
        .attr("type", "button")
        .class("text-button unlock-alternative")
        .on_click(Msg::Workflow(WorkflowMsg::SetupInterruptRecovery))
        .text("Lock and finish later")
}

impl Desktop {
    pub(super) fn setup_screen(&self) -> El<Msg> {
        let setup = &self.workflows.setup;
        let card = match setup.stage {
            SetupStage::CreatePassword => {
                let (strength, _) = self.strength_label_for(setup.password.expose());
                let mut form = el("form")
                    .child(el("label").attr("for", "setup-password").text("Master password"))
                    .child(
                        el("input")
                            .id("setup-password")
                            .attr("type", "password")
                            .secret_value(&setup.password)
                            .on_secret_input(|s| Msg::Workflow(WorkflowMsg::SetupPassword(s))),
                    )
                    .children((!setup.password.is_empty()).then(|| el("p")
                            .class("workflow-meta")
                            .text(format!("Strength: {strength}"))))
                    .child(
                        el("label")
                            .attr("for", "setup-confirm")
                            .text("Confirm master password"),
                    )
                    .child(
                        el("input")
                            .id("setup-confirm")
                            .attr("type", "password")
                            .secret_value(&setup.confirm)
                            .on_secret_input(|s| Msg::Workflow(WorkflowMsg::SetupConfirm(s))),
                    );
                if let Some(err) = setup.error {
                    form = form.child(
                        el("p")
                            .class("form-error")
                            .attr("role", "alert")
                            .text(err),
                    );
                }
                form = form.child(
                    el("button")
                        .id("setup-create")
                        .attr("type", "button")
                        .class("primary-button full")
                        .on_click(Msg::Workflow(WorkflowMsg::SetupCreateVault))
                        .text("Create vault"),
                );
                el("section")
                    .class("unlock-card")
                    .child(el("h1").text("Create your local vault"))
                    .child(el("p").text(
                        "Choose a master password of at least 12 characters. You will save a recovery kit next.",
                    ))
                    .child(form)
            }
            SetupStage::RecoveryKit if self.store.backed_by_vault() => el("section")
                .class("unlock-card")
                .child(el("h1").text("Save your recovery kit"))
                .child(el("p").text("Write down this kit with the hyphens and store it privately. Anyone with this kit can open your vault."))
                .child(el("div").class("setup-kit").id("setup-recovery-kit").attr("aria-hidden", "true")
                    .children(setup.recovery_kit.expose().split_inclusive('-').map(|group| el("code")
                        .children(group.chars().map(|ch| el("span").text(ch.to_string()))))))
                .children(self.can_copy_setup_kit().then(|| {
                    let keys = if cfg!(target_os = "macos") { "Command+Shift+C" } else { "Ctrl+Shift+C" };
                    el("p").id("kit-shortcut").text(format!("To use a private reader, press {keys} on the button below to copy the kit. Your clipboard history may keep it."))
                }))
                .child(el("button").id("setup-saved").class("primary-button full")
                    .attr_if("aria-describedby", "kit-shortcut", self.can_copy_setup_kit())
                    .on_key(|event| {
                        (matches!(event.key, Key::Char('c' | 'C'))
                            && !event.repeat && !event.modifiers.alt && event.modifiers.shift
                            && !event.modifiers.logo && event.modifiers.ctrl)
                            .then_some(Msg::Workflow(WorkflowMsg::SetupCopyKit))
                    })
                    .on_click(Msg::Workflow(WorkflowMsg::SetupCompleteRecovery)).text("I saved the kit"))
                .child(setup_lock_button())
                .children(self.copy.status()),
            SetupStage::RecoveryInterrupted if self.store.backed_by_vault() => el("section")
                .class("unlock-card")
                .child(el("h1").text("Confirm your kit"))
                .child(el("p").text("Enter your kit with the hyphens. If you replace a lost kit, the old one will stop working."))
                .child(el("form")
                    .child(el("label").attr("for","setup-proof").text("Recovery kit"))
                    .child(el("input").id("setup-proof").attr("type","password").secret_value(&setup.confirm)
                        .on_secret_input(|v| Msg::Workflow(WorkflowMsg::SetupProof(v))))
                    .children(setup.error.map(|error| el("p").id("setup-error").class("form-error").attr("role","alert").text(error)))
                    .child(el("button").id("setup-complete-recovery").attr("type","submit").class("primary-button full")
                        .on_click(Msg::Workflow(WorkflowMsg::SetupCompleteRecovery)).text("Open vault"))
                    .child(el("button").id("setup-resume-recovery").attr("type","button").class("secondary-button")
                        .on_click(Msg::Workflow(WorkflowMsg::SetupResumeRecovery)).text("Replace lost kit"))
                    .child(setup_lock_button())),
            SetupStage::RecoveryKit => el("section")
                .class("unlock-card")
                .child(el("h1").text("Save your recovery kit"))
                .child(el("p").text(
                    "Store this recovery kit offline. It unlocks your vault if you forget your master password.",
                ))
                .child(
                    el("code")
                        .id("setup-recovery-kit")
                        .class("workflow-code")
                        .text(setup.recovery_kit.expose()),
                )
                .child(
                    el("div")
                        .class("workflow-actions")
                        .child(
                            el("button")
                                .id("setup-complete-recovery")
                                .attr("type", "button")
                                .class("primary-button")
                                .on_click(Msg::Workflow(WorkflowMsg::SetupCompleteRecovery))
                                .text("I saved my recovery kit"),
                        )
                        .child(
                            el("button")
                                .id("setup-interrupt-recovery")
                                .attr("type", "button")
                                .class("text-button")
                                .on_click(Msg::Workflow(WorkflowMsg::SetupInterruptRecovery))
                                .text("Finish later"),
                        ),
                ),
            SetupStage::RecoveryInterrupted => el("section")
                .class("unlock-card")
                .child(el("h1").text("Finish recovery setup"))
                .child(el("p").text(
                    "Your vault was created, but recovery kit setup was interrupted. Resume now to confirm your kit.",
                ))
                .child(
                    el("button")
                        .id("setup-resume-recovery")
                        .attr("type", "button")
                        .class("primary-button full")
                        .on_click(Msg::Workflow(WorkflowMsg::SetupResumeRecovery))
                        .text("Resume recovery setup"),
                ),
            SetupStage::NotNeeded | SetupStage::Complete => self.unlock_screen(),
        };
        opening_panel(card)
    }

    pub(super) fn typed_create_dialog(&self) -> Option<El<Msg>> {
        let form = self.workflows.typed_create.as_ref()?;
        let rename = self.store.backed_by_vault();
        let pending = self.store.renaming_note();
        let (p_label, s_label, e_label, sec_label) = match form.kind {
            RecordKind::Login => ("Website", "Username", "Notes", Some("Password")),
            RecordKind::Identity => ("Full name", "Email", "Phone", None),
            RecordKind::Card => ("Cardholder", "Brand", "Expiry MM/YY", Some("Card number")),
            RecordKind::Wifi => ("Network name", "Security", "Notes", Some("Wi-Fi password")),
            RecordKind::SshKey => ("Key type", "Public key", "Fingerprint", Some("Private key")),
            RecordKind::SoftwareLicense => {
                ("Product", "Registered email", "Expiry", Some("License key"))
            }
            RecordKind::CustomRecord => (
                "Category",
                "Field label",
                "Field value",
                Some("Secret value"),
            ),
            RecordKind::SecureNote if form.locked => {
                ("Summary", "Tag", "Extra", Some("Locked note text"))
            }
            RecordKind::SecureNote => ("Note text", "Tag", "Extra", None),
            RecordKind::Document => ("Description", "Attachment filename", "Notes", None),
        };
        let mut fields = el("div").class("editor-fields");
        if form.editing.is_none() {
            fields = fields.child(el("div").class("kind-pills").children(
                RecordKind::ALL.into_iter().map(|kind| {
                    el("button")
                        .key(kind.id())
                        .id(&format!("create-kind-{}", kind.id()))
                        .attr("type", "button")
                        .class("workflow-tab")
                        .class_if("active", form.kind == kind)
                        .on_click(Msg::Workflow(WorkflowMsg::OpenTypedCreate(kind)))
                        .text(kind.label())
                }),
            ));
        }
        fields = fields.child(
            el("label")
                .child(el("span").text(if rename { "Title" } else { "Name" }))
                .child(
                    el("input")
                        .id("typed-title")
                        .attr_if("disabled", "", pending)
                        .attr("type", "text")
                        .attr("value", &form.title)
                        .on_input(|v| Msg::Workflow(WorkflowMsg::TypedTitle(v))),
                ),
        );
        if !rename {
            fields = fields
                .child(
                    el("label").child(el("span").text(p_label)).child(
                        el("input")
                            .id("typed-primary")
                            .attr("type", "text")
                            .attr("value", &form.primary)
                            .on_input(|v| Msg::Workflow(WorkflowMsg::TypedPrimary(v))),
                    ),
                )
                .child(
                    el("label").child(el("span").text(s_label)).child(
                        el("input")
                            .id("typed-secondary")
                            .attr("type", "text")
                            .attr("value", &form.secondary)
                            .on_input(|v| Msg::Workflow(WorkflowMsg::TypedSecondary(v))),
                    ),
                )
                .child(
                    el("label").child(el("span").text(e_label)).child(
                        el("input")
                            .id("typed-extra")
                            .attr("type", "text")
                            .attr("value", &form.extra)
                            .on_input(|v| Msg::Workflow(WorkflowMsg::TypedExtra(v))),
                    ),
                );
        }
        if let Some(label) = sec_label
            && !rename
        {
            fields = fields.child(
                el("label").child(el("span").text(label)).child(
                    el("input")
                        .id("typed-secret")
                        .attr("type", "password")
                        .secret_value(&form.secret)
                        .on_secret_input(|s| Msg::Workflow(WorkflowMsg::TypedSecret(s))),
                ),
            );
        }
        if form.kind == RecordKind::SecureNote && form.editing.is_none() {
            fields = fields.child(
                el("button")
                    .id("typed-note-lock")
                    .attr("type", "button")
                    .class("secondary-button")
                    .on_click(Msg::Workflow(WorkflowMsg::TypedToggleLocked))
                    .text(if form.locked {
                        "Note lock enabled"
                    } else {
                        "Enable note lock"
                    }),
            );
        }
        if let Some(err) = form.error {
            fields = fields.child(el("p").class("login-error").attr("role", "alert").text(err));
        }
        let heading_text = if rename {
            "Rename secure note".into()
        } else if form.editing.is_some() {
            format!("Edit {}", form.kind.label())
        } else {
            format!("New {}", form.kind.label())
        };
        let return_focus = if form.editing.is_some() {
            "edit-login"
        } else {
            SEARCH_ID
        };
        Some(
            el("div")
                .class("modal-backdrop native-editor")
                .modal(
                    "typed-heading",
                    "typed-title",
                    return_focus,
                    Msg::Workflow(WorkflowMsg::CancelTypedCreate),
                )
                .child(
                    el("section")
                        .class("modal login-editor")
                        .class_if("note-rename", rename)
                        .child(
                            el("header")
                                .class("editor-header")
                                .child(el("h2").id("typed-heading").text(heading_text)),
                        )
                        .child(fields)
                        .child(
                            el("footer")
                                .class("login-actions-bar")
                                .child(
                                    el("button")
                                        .id("typed-cancel")
                                        .attr_if("disabled", "", pending)
                                        .attr("type", "button")
                                        .class("text-button")
                                        .on_click(Msg::Workflow(WorkflowMsg::CancelTypedCreate))
                                        .text("Cancel"),
                                )
                                .child(
                                    el("button")
                                        .id("typed-save")
                                        .attr_if("disabled", "", pending)
                                        .attr("type", "button")
                                        .class("primary-button")
                                        .on_click(Msg::Workflow(WorkflowMsg::SaveTypedCreate))
                                        .text(if pending {
                                            "Saving…"
                                        } else if rename {
                                            "Save title"
                                        } else {
                                            "Save item"
                                        }),
                                ),
                        ),
                ),
        )
    }

    pub(super) fn authenticator_view(&self) -> El<Msg> {
        let auth = &self.workflows.auth;
        let rows = el("ul")
            .class("workflow-list")
            .children(auth.entries.iter().map(|entry| {
                let (code, remaining) = totp_code(
                    entry.secret_b32.expose(),
                    auth.now_secs,
                    entry.period,
                    entry.digits,
                )
                .unwrap_or_else(|_| ("------".into(), 0));
                el("li")
                    .key(entry.id)
                    .class("workflow-row")
                    .child(
                        el("div")
                            .class("workflow-row-main")
                            .child(el("strong").text(vault_text(&entry.issuer)))
                            .child(el("small").text(format!(
                                "{} · refreshes in {} s",
                                vault_text(&entry.account),
                                remaining
                            ))),
                    )
                    .child(
                        el("div")
                            .class("workflow-actions")
                            .child(el("code").class("workflow-code").text(code))
                            .child(
                                el("button")
                                    .id(&format!("totp-copy-{}", entry.id))
                                    .attr("type", "button")
                                    .class("secondary-button")
                                    .on_click(Msg::Workflow(WorkflowMsg::CopyTotp(entry.id)))
                                    .text("Copy"),
                            )
                            .child(
                                el("button")
                                    .id(&format!("totp-remove-{}", entry.id))
                                    .attr("type", "button")
                                    .class("text-button")
                                    .on_click(Msg::Workflow(WorkflowMsg::RemoveTotp(entry.id)))
                                    .text("Remove"),
                            ),
                    )
            }));
        let mut form = el("div").class("workflow-form").child(
            el("div")
                .class("workflow-form-row")
                .child(
                    el("div")
                        .class("workflow-field")
                        .child(el("label").attr("for", "totp-issuer").text("Issuer"))
                        .child(
                            el("input")
                                .id("totp-issuer")
                                .attr("type", "text")
                                .attr("value", &auth.issuer_input)
                                .on_input(|v| Msg::Workflow(WorkflowMsg::TotpIssuer(v))),
                        ),
                )
                .child(
                    el("div")
                        .class("workflow-field")
                        .child(el("label").attr("for", "totp-account").text("Account"))
                        .child(
                            el("input")
                                .id("totp-account")
                                .attr("type", "text")
                                .attr("value", &auth.account_input)
                                .on_input(|v| Msg::Workflow(WorkflowMsg::TotpAccount(v))),
                        ),
                )
                .child(
                    el("div")
                        .class("workflow-field")
                        .child(el("label").attr("for", "totp-secret").text("Base32 secret"))
                        .child(
                            el("input")
                                .id("totp-secret")
                                .attr("type", "password")
                                .secret_value(&auth.secret_input)
                                .on_secret_input(|s| Msg::Workflow(WorkflowMsg::TotpSecret(s))),
                        ),
                )
                .child(
                    el("button")
                        .id("totp-add")
                        .attr("type", "button")
                        .class("primary-button")
                        .on_click(Msg::Workflow(WorkflowMsg::AddTotp))
                        .text("Add code"),
                ),
        );
        if let Some(err) = auth.error {
            form = form.child(
                el("p")
                    .class("workflow-notice danger")
                    .attr("role", "alert")
                    .text(err),
            );
        }
        el("section").class("workspace utility-workspace").child(
            el("section")
                .class("workflow-panel")
                .child(
                    el("header")
                        .class("workflow-header")
                        .child(el("h2").text("Authenticator"))
                        .child(
                            el("span")
                                .class("workflow-meta")
                                .text(format!("{} codes", auth.entries.len())),
                        ),
                )
                .child(form)
                .child(rows),
        )
    }

    pub(super) fn tools_view(&self) -> El<Msg> {
        let tools = &self.workflows.tools;
        let (strength, score) = self.strength_label_for(tools.generated.expose());
        let mode_tabs = el("div")
            .class("workflow-tabs")
            .child(
                el("button")
                    .id("tools-mode-password")
                    .attr("type", "button")
                    .class("workflow-tab")
                    .class_if("active", !tools.passphrase_mode)
                    .on_click(Msg::Workflow(WorkflowMsg::ToolsMode(false)))
                    .text("Password"),
            )
            .child(
                el("button")
                    .id("tools-mode-passphrase")
                    .attr("type", "button")
                    .class("workflow-tab")
                    .class_if("active", tools.passphrase_mode)
                    .on_click(Msg::Workflow(WorkflowMsg::ToolsMode(true)))
                    .text("Passphrase"),
            );
        let controls = if tools.passphrase_mode {
            el("div")
                .class("workflow-actions")
                .child(
                    el("button")
                        .id("tools-words-minus")
                        .attr("type", "button")
                        .class("secondary-button")
                        .on_click(Msg::Workflow(WorkflowMsg::ToolsWords(
                            tools.passphrase_opts.words.saturating_sub(1),
                        )))
                        .text("- Word"),
                )
                .child(
                    el("span")
                        .class("workflow-meta")
                        .text(format!("{} words", tools.passphrase_opts.words)),
                )
                .child(
                    el("button")
                        .id("tools-words-plus")
                        .attr("type", "button")
                        .class("secondary-button")
                        .on_click(Msg::Workflow(WorkflowMsg::ToolsWords(
                            tools.passphrase_opts.words + 1,
                        )))
                        .text("+ Word"),
                )
                .child(
                    el("button")
                        .id("tools-toggle-cap")
                        .attr("type", "button")
                        .class("secondary-button")
                        .on_click(Msg::Workflow(WorkflowMsg::ToolsToggleCapitalize))
                        .text(if tools.passphrase_opts.capitalize {
                            "Capitalize: On"
                        } else {
                            "Capitalize: Off"
                        }),
                )
                .child(
                    el("button")
                        .id("tools-toggle-num")
                        .attr("type", "button")
                        .class("secondary-button")
                        .on_click(Msg::Workflow(WorkflowMsg::ToolsToggleNumber))
                        .text(if tools.passphrase_opts.include_number {
                            "Number: On"
                        } else {
                            "Number: Off"
                        }),
                )
        } else {
            el("div")
                .class("workflow-actions")
                .child(
                    el("button")
                        .id("tools-len-minus")
                        .attr("type", "button")
                        .class("secondary-button")
                        .on_click(Msg::Workflow(WorkflowMsg::ToolsLength(
                            tools.password_opts.length.saturating_sub(2),
                        )))
                        .text("-2"),
                )
                .child(
                    el("span")
                        .class("workflow-meta")
                        .text(format!("{} characters", tools.password_opts.length)),
                )
                .child(
                    el("button")
                        .id("tools-len-plus")
                        .attr("type", "button")
                        .class("secondary-button")
                        .on_click(Msg::Workflow(WorkflowMsg::ToolsLength(
                            tools.password_opts.length + 2,
                        )))
                        .text("+2"),
                )
                .child(
                    el("button")
                        .id("tools-toggle-lower")
                        .attr("type", "button")
                        .class("secondary-button")
                        .on_click(Msg::Workflow(WorkflowMsg::ToolsToggleLower))
                        .text(if tools.password_opts.lowercase {
                            "a-z: On"
                        } else {
                            "a-z: Off"
                        }),
                )
                .child(
                    el("button")
                        .id("tools-toggle-upper")
                        .attr("type", "button")
                        .class("secondary-button")
                        .on_click(Msg::Workflow(WorkflowMsg::ToolsToggleUpper))
                        .text(if tools.password_opts.uppercase {
                            "A-Z: On"
                        } else {
                            "A-Z: Off"
                        }),
                )
                .child(
                    el("button")
                        .id("tools-toggle-digits")
                        .attr("type", "button")
                        .class("secondary-button")
                        .on_click(Msg::Workflow(WorkflowMsg::ToolsToggleDigits))
                        .text(if tools.password_opts.digits {
                            "0-9: On"
                        } else {
                            "0-9: Off"
                        }),
                )
                .child(
                    el("button")
                        .id("tools-toggle-symbols")
                        .attr("type", "button")
                        .class("secondary-button")
                        .on_click(Msg::Workflow(WorkflowMsg::ToolsToggleSymbols))
                        .text(if tools.password_opts.symbols {
                            "Symbols: On"
                        } else {
                            "Symbols: Off"
                        }),
                )
                .child(
                    el("button")
                        .id("tools-toggle-ambiguous")
                        .attr("type", "button")
                        .class("secondary-button")
                        .on_click(Msg::Workflow(WorkflowMsg::ToolsToggleAmbiguous))
                        .text(if tools.password_opts.exclude_ambiguous {
                            "No ambiguous: On"
                        } else {
                            "No ambiguous: Off"
                        }),
                )
        };
        let mut panel = el("section")
            .class("workflow-panel")
            .child(
                el("header")
                    .class("workflow-header")
                    .child(el("h2").text("Generator"))
                    .child(
                        el("span")
                            .class("workflow-meta")
                            .text(format!("{strength} · {score} bits")),
                    ),
            )
            .child(mode_tabs)
            .child(el("code").id("tools-output").class("workflow-code").text(
                if tools.generated.is_empty() {
                    "No secret generated"
                } else {
                    tools.generated.expose()
                },
            ))
            .child(
                el("div")
                    .class("workflow-actions")
                    .child(
                        el("button")
                            .id("tools-copy")
                            .attr("type", "button")
                            .class("primary-button")
                            .on_click(Msg::Workflow(WorkflowMsg::ToolsCopyGenerated))
                            .text("Copy secret"),
                    )
                    .child(
                        el("button")
                            .id("tools-regenerate")
                            .attr("type", "button")
                            .class("secondary-button")
                            .on_click(Msg::Workflow(WorkflowMsg::ToolsRegenerate))
                            .text("Generate new"),
                    ),
            )
            .child(controls);
        if let Some(err) = tools.error {
            panel = panel.child(
                el("p")
                    .class("workflow-notice danger")
                    .attr("role", "alert")
                    .text(err),
            );
        }
        el("section")
            .class("workspace utility-workspace")
            .child(panel)
    }

    pub(super) fn activity_view(&self) -> El<Msg> {
        let retention_controls = el("div").class("workflow-actions").children(
            [
                RetentionPolicy::Days7,
                RetentionPolicy::Days30,
                RetentionPolicy::Days90,
                RetentionPolicy::Off,
            ]
            .into_iter()
            .map(|policy| {
                let id = match policy {
                    RetentionPolicy::Off => "retention-off",
                    RetentionPolicy::Days7 => "retention-7",
                    RetentionPolicy::Days30 => "retention-30",
                    RetentionPolicy::Days90 => "retention-90",
                };
                el("button")
                    .key(policy.label())
                    .id(id)
                    .attr("type", "button")
                    .class("workflow-tab")
                    .class_if("active", self.workflows.retention == policy)
                    .on_click(Msg::Workflow(WorkflowMsg::ActivityRetention(policy)))
                    .text(policy.label())
            }),
        );
        let list = if self.workflows.activity.is_empty() {
            el("p")
                .class("workflow-meta")
                .text("No recorded release activity.")
        } else {
            el("ul")
                .class("workflow-list")
                .children(self.workflows.activity.iter().map(|entry| {
                    el("li").key(entry.id).class("workflow-row").child(
                        el("div")
                            .class("workflow-row-main")
                            .child(el("strong").text(format!(
                                "{} · {}",
                                entry.kind.label(),
                                entry.target
                            )))
                            .child(el("small").text(format!("{} · {}", entry.outcome, entry.when))),
                    )
                }))
        };
        el("section").class("workspace utility-workspace").child(
            el("section")
                .class("workflow-panel")
                .child(
                    el("header")
                        .class("workflow-header")
                        .child(el("h2").text("Activity"))
                        .child(
                            el("button")
                                .id("activity-clear")
                                .attr("type", "button")
                                .class("secondary-button")
                                .on_click(Msg::Workflow(WorkflowMsg::ActivityClear))
                                .text("Clear activity"),
                        ),
                )
                .child(el("p").class("workflow-meta").text(
                    "Release history records event types and targets only. Secret values are never stored.",
                ))
                .child(retention_controls)
                .child(list),
        )
    }

    pub(super) fn history_view(&self) -> El<Msg> {
        let mut panel = el("section").class("workflow-panel").child(
            el("header")
                .class("workflow-header")
                .child(el("h2").text("History"))
                .child(
                    el("span")
                        .class("workflow-meta")
                        .text(format!("{} revisions", self.workflows.history.len())),
                ),
        );
        if let Some(notice) = &self.workflows.history_notice {
            panel = panel.child(
                el("p")
                    .class("workflow-notice")
                    .attr("role", "status")
                    .text(notice),
            );
        }
        let rows = el("ul").class("workflow-list").children(
            self.workflows.history.iter().enumerate().map(|(idx, ver)| {
                el("li")
                    .key(idx)
                    .class("workflow-row")
                    .child(
                        el("div")
                            .class("workflow-row-main")
                            .child(el("strong").text(format!(
                                "{} · revision {}",
                                vault_text(&ver.title),
                                ver.revision
                            )))
                            .child(el("small").text(format!(
                                "{} · {}",
                                vault_text(&ver.username),
                                ver.timestamp
                            ))),
                    )
                    .child(
                        el("div")
                            .class("workflow-actions")
                            .child(
                                el("button")
                                    .id(&format!("history-preview-{idx}"))
                                    .attr("type", "button")
                                    .class("secondary-button")
                                    .on_click(Msg::Workflow(WorkflowMsg::HistoryPreview(idx)))
                                    .text("Preview"),
                            )
                            .child(
                                el("button")
                                    .id(&format!("history-restore-{idx}"))
                                    .attr("type", "button")
                                    .class("secondary-button")
                                    .on_click(Msg::Workflow(WorkflowMsg::HistoryRestore(idx)))
                                    .text("Restore"),
                            ),
                    )
            }),
        );
        panel = panel.child(rows);
        if let Some(idx) = self.workflows.history_preview
            && let Some(ver) = self.workflows.history.get(idx)
        {
            panel = panel.child(
                el("div")
                    .class("workflow-confirm")
                    .child(el("strong").text(format!("Previewing {}", vault_text(&ver.title))))
                    .child(el("p").text(format!(
                        "Username: {} · Website: {}",
                        vault_text(&ver.username),
                        vault_text(&ver.site)
                    )))
                    .child(el("p").text(vault_text(&ver.notes))),
            );
        }
        el("section")
            .class("workspace utility-workspace")
            .child(panel)
    }

    pub(super) fn trash_view(&self) -> El<Msg> {
        let trashed: Vec<(usize, &Rc<Login>)> = self
            .logins
            .iter()
            .enumerate()
            .filter(|(_, l)| l.deleted && !l.title.is_empty())
            .collect();
        let mut panel = el("section").class("workflow-panel").child(
            el("header")
                .class("workflow-header")
                .child(el("h2").text("Trash"))
                .child(
                    el("button")
                        .id("trash-empty")
                        .attr("type", "button")
                        .class("secondary-button")
                        .attr_if("disabled", "", trashed.is_empty())
                        .on_click(Msg::Workflow(WorkflowMsg::TrashRequestEmpty))
                        .text("Empty trash"),
                ),
        );
        if self.workflows.trash_confirm_empty {
            panel = panel.child(
                el("div")
                    .class("workflow-confirm")
                    .child(el("strong").text("Permanently remove every item in Trash?"))
                    .child(
                        el("div")
                            .class("workflow-actions")
                            .child(
                                el("button")
                                    .id("trash-confirm-empty")
                                    .attr("type", "button")
                                    .class("primary-button")
                                    .on_click(Msg::Workflow(WorkflowMsg::TrashConfirmEmpty))
                                    .text("Empty trash permanently"),
                            )
                            .child(
                                el("button")
                                    .attr("type", "button")
                                    .class("text-button")
                                    .on_click(Msg::Workflow(WorkflowMsg::TrashCancelConfirm))
                                    .text("Cancel"),
                            ),
                    ),
            );
        } else if let Some(idx) = self.workflows.trash_confirm_purge {
            panel = panel.child(
                el("div")
                    .class("workflow-confirm")
                    .child(el("strong").text("Permanently delete this trashed item?"))
                    .child(
                        el("div")
                            .class("workflow-actions")
                            .child(
                                el("button")
                                    .id(&format!("trash-confirm-purge-{idx}"))
                                    .attr("type", "button")
                                    .class("primary-button")
                                    .on_click(Msg::Workflow(WorkflowMsg::TrashConfirmPurge))
                                    .text("Delete permanently"),
                            )
                            .child(
                                el("button")
                                    .attr("type", "button")
                                    .class("text-button")
                                    .on_click(Msg::Workflow(WorkflowMsg::TrashCancelConfirm))
                                    .text("Cancel"),
                            ),
                    ),
            );
        }
        if trashed.is_empty() {
            panel = panel.child(el("p").class("workflow-meta").text("Trash is empty."));
        } else {
            panel = panel.child(
                el("ul")
                    .class("workflow-list")
                    .children(trashed.into_iter().map(|(idx, item)| {
                        el("li")
                            .key(idx)
                            .class("workflow-row")
                            .child(
                                el("div")
                                    .class("workflow-row-main")
                                    .child(el("strong").text(vault_text(&item.title)))
                                    .child(el("small").text(item.kind.label())),
                            )
                            .child(
                                el("div")
                                    .class("workflow-actions")
                                    .child(
                                        el("button")
                                            .id(&format!("trash-restore-{idx}"))
                                            .attr("type", "button")
                                            .class("secondary-button")
                                            .on_click(Msg::Workflow(WorkflowMsg::TrashRestore(idx)))
                                            .text("Restore"),
                                    )
                                    .child(
                                        el("button")
                                            .id(&format!("trash-purge-{idx}"))
                                            .attr("type", "button")
                                            .class("text-button")
                                            .on_click(Msg::Workflow(
                                                WorkflowMsg::TrashRequestPurge(idx),
                                            ))
                                            .text("Delete"),
                                    ),
                            )
                    })),
            );
        }
        el("section")
            .class("workspace utility-workspace")
            .child(panel)
    }

    pub(super) fn backups_view(&self) -> El<Msg> {
        let mut panel = el("section").class("workflow-panel").child(
            el("header")
                .class("workflow-header")
                .child(el("h2").text("Backups"))
                .child(
                    el("button")
                        .id("backup-create")
                        .attr("type", "button")
                        .class("primary-button")
                        .on_click(Msg::Workflow(WorkflowMsg::BackupCreate))
                        .text("Create backup"),
                ),
        );
        if let Some(notice) = &self.workflows.backup_notice {
            panel = panel.child(
                el("p")
                    .class("workflow-notice")
                    .attr("role", "status")
                    .text(notice),
            );
        }
        if let Some(id) = &self.workflows.backup_restore_id {
            let older = self
                .workflows
                .backups
                .iter()
                .find(|b| &b.id == id)
                .is_some_and(|b| b.older_than_current);
            let mut confirm = el("div")
                .class("workflow-confirm")
                .child(el("strong").text(format!("Restore backup {id}")));
            if older {
                confirm = confirm
                    .child(el("p").text(
                        "Rollback notice: this backup is older than your current vault revision.",
                    ))
                    .child(
                        el("button")
                            .id("backup-accept-rollback")
                            .attr("type", "button")
                            .class("secondary-button")
                            .on_click(Msg::Workflow(WorkflowMsg::BackupAcceptRollback))
                            .text(if self.workflows.backup_rollback_accepted {
                                "Rollback accepted"
                            } else {
                                "Accept rollback warning"
                            }),
                    );
            }
            confirm = confirm.child(
                el("div")
                    .class("workflow-actions")
                    .child(
                        el("button")
                            .id("backup-confirm-restore")
                            .attr("type", "button")
                            .class("primary-button")
                            .on_click(Msg::Workflow(WorkflowMsg::BackupConfirmRestore))
                            .text("Confirm restore"),
                    )
                    .child(
                        el("button")
                            .attr("type", "button")
                            .class("text-button")
                            .on_click(Msg::Workflow(WorkflowMsg::BackupCancelRestore))
                            .text("Cancel"),
                    ),
            );
            panel = panel.child(confirm);
        }
        panel = panel.child(el("ul").class("workflow-list").children(
            self.workflows.backups.iter().map(|b| {
                let id_v = b.id.clone();
                let id_r = b.id.clone();
                el("li")
                    .key(b.id.as_str())
                    .class("workflow-row")
                    .child(
                        el("div")
                            .class("workflow-row-main")
                            .child(el("strong").text(&b.id))
                            .child(el("small").text(format!(
                                "{} · {} items · {}",
                                b.created_at,
                                b.item_count,
                                if b.verified { "Verified" } else { "Unverified" }
                            ))),
                    )
                    .child(
                        el("div")
                            .class("workflow-actions")
                            .child(
                                el("button")
                                    .id(&format!("backup-verify-{}", b.id))
                                    .attr("type", "button")
                                    .class("secondary-button")
                                    .on_click(Msg::Workflow(WorkflowMsg::BackupVerify(id_v)))
                                    .text("Verify"),
                            )
                            .child(
                                el("button")
                                    .id(&format!("backup-restore-{}", b.id))
                                    .attr("type", "button")
                                    .class("text-button")
                                    .on_click(Msg::Workflow(WorkflowMsg::BackupRequestRestore(
                                        id_r,
                                    )))
                                    .text("Restore"),
                            ),
                    )
            }),
        ));
        el("section")
            .class("workspace utility-workspace")
            .child(panel)
    }
}
