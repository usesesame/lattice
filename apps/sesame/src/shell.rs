use super::*;

pub(super) const TITLE_BAR: latticeui::platform::TitleBar = latticeui::platform::TitleBar {
    height: 36,
    button_width: 46,
};

#[derive(Default)]
pub(super) struct Unlock {
    pub(super) password: Secret,
    pub(super) error: Option<&'static str>,
}

pub(super) fn on_enter(msg: Msg) -> impl Fn(&KeyEvent) -> Option<Msg> + 'static {
    move |event| (event.key == Key::Enter && event.pressed && !event.repeat).then(|| msg.clone())
}

impl Desktop {
    pub(super) fn chrome(&self) -> El<Msg> {
        let button = |action, label: &str, glyph| {
            let button = el("button")
                .attr("type", "button")
                .class("window-control")
                .class_if("close", action == WindowCommand::Close)
                .class_if("native-hover", self.title_bar.hovered == Some(action))
                .attr("aria-label", label)
                .attr("title", label)
                .child(window_glyph(glyph));
            if cfg!(target_os = "windows") {
                button
                    .style(&format!("width:{}px", TITLE_BAR.button_width))
                    .on_click(Msg::Window(action))
            } else {
                button
            }
        };
        let header = el("header").class("app-chrome");
        let header = if cfg!(target_os = "windows") {
            header
                .class("windows-title-bar")
                .style(&format!("height:{}px", TITLE_BAR.height))
        } else {
            header
        };
        let header = header
            .child(
                el("div")
                    .class("chrome-brand")
                    .child(brand_mark("chrome-mark"))
                    .child(el("span").text("Sesame"))
                    .child(el("span").class("chrome-separator").text("/"))
                    .child(el("span").class("chrome-context").text("Preview mode")),
            )
            .child(el("div").class("chrome-drag-space"));
        if cfg!(target_os = "macos") {
            return header;
        }
        header.child(
            el("div")
                .class("window-controls")
                .attr("role", "group")
                .attr("aria-label", "Window controls")
                .child(button(WindowCommand::Minimize, "Minimize", "minimize"))
                .child(if self.title_bar.maximized {
                    button(WindowCommand::ToggleMaximize, "Restore", "restore")
                } else {
                    button(WindowCommand::ToggleMaximize, "Maximize", "maximize")
                })
                .child(button(WindowCommand::Close, "Close Sesame", "close")),
        )
    }

    pub(super) fn unlock_screen(&self) -> El<Msg> {
        if self.store.unlocking() {
            return opening_panel(
                el("section")
                    .class("unlock-card")
                    .attr("aria-labelledby", "unlock-heading")
                    .child(
                        el("h1")
                            .id("unlock-heading")
                            .attr("role", "status")
                            .text("Unlocking vault…"),
                    )
                    .child(
                        el("button")
                            .id("cancel-unlock")
                            .class("secondary-button")
                            .on_click(Msg::Lock)
                            .text("Cancel"),
                    ),
            );
        }
        if self.store.backed_by_vault() && !self.store.requires_password {
            let card = el("section")
                .class("unlock-card")
                .attr("aria-labelledby", "unlock-heading")
                .child(el("h1").id("unlock-heading").text("Test vault locked"))
                .child(el("p").text("Reopen this disposable vault to see your saved logins. Closing the window deletes the vault."))
                .children(self.unlock.error.map(|s| el("p").class("form-error").attr("role", "alert").text(s)))
                .child(
                    el("button")
                        .class("primary-button full")
                        .id(PASSWORD_ID)
                        .on_click(Msg::Reopen)
                        .text("Reopen test vault"),
                );
            return opening_panel(card);
        }
        let method = self.workflows.unlock_method;
        let methods = el("div").class("unlock-methods").children(
            [
                (
                    backend::UnlockMethod::Password,
                    "Password",
                    "unlock-method-password",
                ),
                (backend::UnlockMethod::Pin, "PIN", "unlock-method-pin"),
                (
                    backend::UnlockMethod::RecoveryKit,
                    "Recovery kit",
                    "unlock-method-recovery",
                ),
                (
                    backend::UnlockMethod::WindowsHello,
                    "Windows Hello",
                    "unlock-method-hello",
                ),
            ]
            .into_iter()
            .map(|(m, label, id)| {
                let pin_locked = m == backend::UnlockMethod::Pin
                    && self.workflows.security_prefs.pin_attempts >= workflows::MAX_PIN_ATTEMPTS;
                el("button")
                    .key(id)
                    .id(id)
                    .attr("type", "button")
                    .class("workflow-tab")
                    .class_if("active", method == m)
                    .attr_if("disabled", "", pin_locked)
                    .on_click(Msg::Workflow(WorkflowMsg::SelectUnlockMethod(m)))
                    .text(label)
            }),
        );
        let mut form = el("form").child(methods);
        match method {
            backend::UnlockMethod::Password => {
                form = form
                    .child(el("label").attr("for", PASSWORD_ID).text("Master password"))
                    .child(
                        el("input")
                            .id(PASSWORD_ID)
                            .attr("name", PASSWORD_ID)
                            .attr("type", "password")
                            .attr("spellcheck", "false")
                            .secret_value(&self.unlock.password)
                            .attr_if("aria-invalid", "true", self.unlock.error.is_some())
                            .on_key(on_enter(Msg::Unlock))
                            .on_secret_input(Msg::Password),
                    );
            }
            backend::UnlockMethod::Pin => {
                form = form
                    .child(el("label").attr("for", "unlock-pin").text("Vault PIN"))
                    .child(
                        el("input")
                            .id("unlock-pin")
                            .attr("type", "password")
                            .secret_value(&self.workflows.unlock_pin)
                            .on_key(on_enter(Msg::Workflow(WorkflowMsg::SubmitPinUnlock)))
                            .on_secret_input(|s| Msg::Workflow(WorkflowMsg::UnlockPinInput(s))),
                    );
            }
            backend::UnlockMethod::RecoveryKit => {
                form = form
                    .child(
                        el("label")
                            .attr("for", "unlock-recovery")
                            .text("Recovery kit"),
                    )
                    .child(
                        el("input")
                            .id("unlock-recovery")
                            .attr("type", "password")
                            .secret_value(&self.workflows.unlock_recovery)
                            .on_key(on_enter(Msg::Workflow(WorkflowMsg::SubmitRecoveryUnlock)))
                            .on_secret_input(|s| {
                                Msg::Workflow(WorkflowMsg::UnlockRecoveryInput(s))
                            }),
                    );
            }
            backend::UnlockMethod::WindowsHello => {
                form = form.child(el("p").class("workflow-meta").text(
                    if self.workflows.security_prefs.windows_hello_available {
                        "Use Windows Hello biometric or device verification."
                    } else {
                        "Windows Hello is unavailable on this platform. Use your master password."
                    },
                ));
            }
        }
        if let Some(error) = self.unlock.error {
            form = form.child(
                el("p")
                    .id("unlock-error")
                    .class("form-error")
                    .attr("role", "alert")
                    .text(error),
            );
        }
        let (submit_id, submit_msg, submit_label) = match method {
            backend::UnlockMethod::Password => ("unlock-vault", Msg::Unlock, "Unlock vault"),
            backend::UnlockMethod::Pin => (
                "unlock-pin-submit",
                Msg::Workflow(WorkflowMsg::SubmitPinUnlock),
                "Unlock with PIN",
            ),
            backend::UnlockMethod::RecoveryKit => (
                "unlock-recovery-submit",
                Msg::Workflow(WorkflowMsg::SubmitRecoveryUnlock),
                "Unlock with recovery kit",
            ),
            backend::UnlockMethod::WindowsHello => (
                "unlock-hello-submit",
                Msg::Workflow(WorkflowMsg::SubmitWindowsHello),
                "Verify with Windows Hello",
            ),
        };
        form = form
            .child(
                el("button")
                    .class("primary-button full")
                    .attr("type", "submit")
                    .id(submit_id)
                    .on_click(submit_msg)
                    .text(submit_label),
            )
            .children(
                (!self.store.requires_password && method == backend::UnlockMethod::Password).then(
                    || {
                        el("button")
                            .attr("type", "button")
                            .class("text-button unlock-alternative")
                            .on_click(Msg::Workflow(WorkflowMsg::SelectUnlockMethod(
                                backend::UnlockMethod::RecoveryKit,
                            )))
                            .text("Use recovery kit instead")
                    },
                ),
            );
        opening_panel(
            el("section")
                .class("unlock-card")
                .attr("aria-labelledby", "unlock-heading")
                .child(
                    el("h1")
                        .id("unlock-heading")
                        .text("Enter your master password"),
                )
                .child(el("p").text("This vault opens with the master password you chose."))
                .child(form)
                .children((!self.store.requires_password).then(|| {
                    el("p")
                        .class("tiny-note")
                        .text("Use fictional input. This preview creates no vault file.")
                })),
        )
    }

    pub(super) fn sidebar(&self) -> El<Msg> {
        let nav = el("nav")
            .attr("aria-label", "Primary navigation")
            .children((!self.list.pinned_list).then(marker))
            .children(navigation::GROUPS.iter().map(|(label, items)| {
                let mut group = el("div")
                    .key(items[0].item().0)
                    .class("nav-group")
                    .class_if("utility", label.is_empty());
                if !label.is_empty() {
                    group = group.child(el("p").class("sr-only").text(*label));
                }
                group.children(items.iter().map(|&page| {
                    let (id, label, glyph) = page.item();
                    el("button")
                        .key(id)
                        .id(&format!("nav-{id}"))
                        .attr("type", "button")
                        .class_if("active", self.page == Some(page))
                        .attr_if("aria-current", "page", self.page == Some(page))
                        .attr(
                            "aria-label",
                            &if page == Page::Security && self.findings() > 0 {
                                format!("{label}, {} findings", self.findings())
                            } else {
                                label.to_string()
                            },
                        )
                        .attr("title", label)
                        .on_click(Msg::Navigate(page))
                        .child(
                            el("span")
                                .class("nav-icon")
                                .attr("aria-hidden", "true")
                                .child(icon(glyph, 16, 1.9)),
                        )
                        .child(el("span").class("nav-text").text(label))
                        .children((page == Page::Security && self.findings() > 0).then(|| {
                            el("span")
                                .class("nav-count")
                                .attr("aria-hidden", "true")
                                .text(self.findings().to_string())
                        }))
                }))
            }));
        el("aside")
            .class("sidebar")
            .child(
                el("div")
                    .class("brand")
                    .child(brand_mark("sesame-mark"))
                    .child(el("span").text("Sesame")),
            )
            .child(nav)
            .child(
                el("div")
                    .class("sidebar-bottom")
                    .child(
                        el("div")
                            .class("sidebar-footer")
                            .child(
                                el("div")
                                    .class("sidebar-status")
                                    .child(
                                        el("p")
                                            .child(
                                                el("span")
                                                    .class("status-dot")
                                                    .attr("aria-hidden", "true"),
                                            )
                                            .text("Preview mode"),
                                    )
                                    .child(el("p").text(format!(
                                        "Auto-lock after {} min",
                                        self.workflows.security_prefs.auto_lock_minutes
                                    ))),
                            )
                            .child(
                                el("p")
                                    .class("sidebar-build")
                                    .attr("aria-label", "Sesame desktop version 0.7.1")
                                    .child(el("span").text("Sesame desktop"))
                                    .child(el("span").text("v0.7.1 · Beta")),
                            ),
                    )
                    .child(
                        el("button")
                            .attr("type", "button")
                            .class("lock-button")
                            .attr("aria-label", "Lock vault")
                            .attr(
                                "title",
                                if cfg!(target_os = "macos") {
                                    "Lock vault (Cmd+L)"
                                } else {
                                    "Lock vault (Ctrl+L)"
                                },
                            )
                            .attr(
                                "aria-keyshortcuts",
                                if cfg!(target_os = "macos") {
                                    "Meta+L"
                                } else {
                                    "Control+L"
                                },
                            )
                            .on_click(Msg::Lock)
                            .child(
                                el("span")
                                    .class("nav-icon")
                                    .attr("aria-hidden", "true")
                                    .child(icon("lock", 15, 1.8)),
                            )
                            .child(el("span").class("nav-text").text("Lock vault"))
                            .child(
                                el("kbd")
                                    .class("shortcut-hint")
                                    .attr("aria-hidden", "true")
                                    .text(if cfg!(target_os = "macos") {
                                        "Cmd+L"
                                    } else {
                                        "Ctrl+L"
                                    }),
                            ),
                    ),
            )
    }
}

pub(super) fn opening_panel(card: El<Msg>) -> El<Msg> {
    el("main").class("opening-frame").child(
        el("div")
            .class("opening-panel")
            .child(memo("illustration", (), opening::scene))
            .child(card),
    )
}
