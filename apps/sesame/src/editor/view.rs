use super::*;

impl Editor {
    fn msg(&self, action: Action) -> Msg {
        Msg::Edit(self.serial, action)
    }

    fn label(&self, id: &str, label: &str, field: El<Msg>) -> El<Msg> {
        let error = self.error.filter(|e| e.0 == id);
        el("label")
            .key(id)
            .attr("for", id)
            .child(el("span").text(label))
            .child(
                field
                    .id(id)
                    .attr("aria-label", label)
                    .attr_if("aria-invalid", "true", error.is_some())
                    .attr_if("aria-describedby", "login-error", error.is_some())
                    .attr_if("disabled", "", self.pending.is_some()),
            )
            .children(error.map(|(_, message)| {
                el("span")
                    .class("login-error")
                    .id("login-error")
                    .attr("role", "alert")
                    .text(message)
            }))
    }

    fn input(&self, field: Field, value: &str, placeholder: &str) -> El<Msg> {
        let (id, label, max) = field.spec();
        let serial = self.serial;
        let multiline = matches!(field, Field::Notes);
        let mut input = el(if multiline { "textarea" } else { "input" })
            .attr("value", value)
            .attr("placeholder", placeholder)
            .attr("dir", "auto")
            .attr_if("required", "", matches!(field, Field::Name))
            .attr("maxlength", &max.to_string())
            .on_input(move |s| Msg::Edit(serial, Action::Change(field, s)));
        if !multiline {
            input = input.on_key(on_enter(self.msg(Action::Save)));
        }
        self.label(id, label, input)
    }

    fn form(&self, folder: El<Msg>, aliases: bool) -> El<Msg> {
        let serial = self.serial;
        let f = &self.fields;
        let password = el("input")
            .attr("type", "password")
            .attr("maxlength", "8192")
            .attr(
                "placeholder",
                if self.target.is_some() {
                    "Blank keeps the password"
                } else {
                    ""
                },
            )
            .secret_value(&self.password)
            .on_key(on_enter(self.msg(Action::Save)))
            .on_secret_input(move |s| Msg::Edit(serial, Action::Password(s)));
        let folder = if self.missing_folder {
            folder
                .attr("aria-valuetext", "Choose a folder")
                .child(el("span").text("Choose a folder"))
        } else {
            folder
        };
        let folder = folder.class("sort-select-trigger").child(chevron_down());
        el("div")
            .class("editor-fields")
            .id("login-fields")
            .child(self.input(Field::Name, &f.name, "e.g. Northwind"))
            .child(self.input(Field::Website, &f.website, "e.g. northwind.example"))
            .child(self.input(Field::Username, &f.username, ""))
            .children((aliases && f.username.is_empty()).then(|| {
                el("button")
                    .id("login-create-alias")
                    .attr("type", "button")
                    .class("text-button")
                    .on_click(self.msg(Action::CreateAlias))
                    .text("Create email alias")
            }))
            .child(self.label("login-password", "Password", password))
            .child(self.label("login-folder", "Folder", folder))
            .child(self.input(Field::Tags, &f.tags, "Separate tags with commas"))
            .child(self.input(Field::Notes, &f.notes, ""))
    }

    pub(super) fn dialog(&self, refresh_required: bool, aliases: bool) -> El<Msg> {
        let folder = self.folders.view(
            (!self.missing_folder).then_some(&self.fields.folder),
            |event| self.msg(Action::Folder(event)),
        );
        let discard = matches!(self.step, Step::Discard);
        let verifying = matches!(self.step, Step::Verify(_));
        let (title, initial) = if verifying {
            ("Confirm password", "confirm-password")
        } else if discard {
            ("Discard changes?", "keep-editing")
        } else if self.target.is_some() {
            ("Edit login", "login-title")
        } else {
            ("Add a login", "login-title")
        };
        let pending = self.pending.is_some();
        let close = if discard {
            Action::Keep
        } else {
            Action::Cancel
        };
        let header = el("div")
            .class("editor-header")
            .child(el("h2").id("editor-heading").text(title))
            .child(
                el("button")
                    .id("editor-close")
                    .class("modal-close")
                    .attr("aria-label", "Close")
                    .attr_if("disabled", "", pending)
                    .on_click(self.msg(close))
                    .text("×"),
            );
        let actions = el("div").class("login-actions-bar");
        let body =
            el("div")
                .class("modal login-editor")
                .class_if("confirm-edit", discard || verifying)
                .child(header)
                .child(if let Step::Verify(value) = &self.step {
                    let serial = self.serial;
                    let input = el("input")
                        .attr("type", "password")
                        .attr("spellcheck", "false")
                        .attr("required", "")
                        .secret_value(value)
                        .on_key(on_enter(self.msg(Action::Verify)))
                        .on_secret_input(move |s| Msg::Edit(serial, Action::Proof(s)));
                    el("div")
                        .class("editor-fields")
                        .key("confirmation")
                        .child(el("p").class("confirmation-copy").text(
                            "Use only the fictional password for this disposable test vault.",
                        ))
                        .child(self.label("confirm-password", "Test vault password", input))
                } else {
                    self.form(folder.trigger, aliases)
                        .attr_if("hidden", "", discard)
                })
                .children(discard.then(|| {
                    el("p")
                        .class("discard-copy")
                        .text("Your changes to this login will be lost.")
                }))
                .children((refresh_required && !discard).then(|| {
                    el("div")
                        .class("login-error")
                        .id("refresh-error")
                        .attr("role", "alert")
                        .text(store::REFRESH_FAILED)
                }))
                .child(if discard {
                    actions
                        .child(
                            el("button")
                                .class("secondary-button")
                                .id("discard")
                                .on_click(self.msg(Action::Discard))
                                .text("Discard"),
                        )
                        .child(
                            el("button")
                                .class("primary-button")
                                .id("keep-editing")
                                .on_click(self.msg(Action::Keep))
                                .text("Keep editing"),
                        )
                } else {
                    actions
                        .child(
                            el("button")
                                .class("secondary-button")
                                .id(if verifying {
                                    "cancel-confirm"
                                } else {
                                    "cancel-login"
                                })
                                .attr_if("disabled", "", pending)
                                .on_click(self.msg(Action::Cancel))
                                .text("Cancel"),
                        )
                        .child(if refresh_required {
                            el("button")
                                .key("refresh-vault")
                                .class("primary-button")
                                .id("refresh-vault")
                                .attr("aria-describedby", "refresh-error")
                                .on_click(Msg::Refresh)
                                .text("Refresh vault")
                        } else {
                            el("button")
                                .key("save-login")
                                .class("primary-button")
                                .id(if verifying {
                                    "confirm-save"
                                } else {
                                    "save-login"
                                })
                                .attr_if("disabled", "", pending)
                                .on_click(self.msg(if verifying {
                                    Action::Verify
                                } else {
                                    Action::Save
                                }))
                                .text(match (verifying, pending) {
                                    (true, false) => "Confirm and save",
                                    (_, true) => "Saving…",
                                    _ => "Save login",
                                })
                        })
                });
        el("div")
            .key(format!("editor-{}", self.serial))
            .class("modal-backdrop native-editor")
            .modal(
                "editor-heading",
                initial,
                SEARCH_ID,
                self.msg(Action::Cancel),
            )
            .attr_if("aria-busy", "true", pending)
            .on_key(|e| {
                (matches!(e.key, Key::Char('l' | 'L'))
                    && (e.modifiers.ctrl || e.modifiers.logo)
                    && !e.modifiers.alt)
                    .then_some(Msg::Lock)
            })
            .child(body)
            .children(folder.popup.map(|p| p.class("choice-menu editor-folders")))
    }
}
