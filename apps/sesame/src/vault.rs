use super::*;
use crate::backend::RecordKind;
use crate::workflows::WorkflowMsg;

fn build_entry_row(login: &Login, i: usize, selected: bool, checked: Option<bool>) -> El<Msg> {
    let selecting = checked.is_some();
    let activate = if selecting {
        Msg::Bulk(BulkAction::Toggle(i))
    } else {
        Msg::Select(i)
    };
    let keys = move |event: &KeyEvent| {
        if !matches!(
            event.key,
            Key::Up | Key::Down | Key::Left | Key::Right | Key::Home | Key::End
        ) {
            return None;
        }
        if selecting
            && event.modifiers.shift
            && !event.modifiers.ctrl
            && !event.modifiers.alt
            && !event.modifiers.logo
        {
            Some(Msg::Bulk(BulkAction::Extend(i, event.key.clone())))
        } else if plain(event) {
            Some(Msg::Move(Some(i), event.key.clone()))
        } else {
            None
        }
    };
    let title = vault_text(&login.title);
    let subtitle = vault_text(if login.username.is_empty() {
        &login.site
    } else {
        &login.username
    });
    let label = format!("{title}, {subtitle}");
    let mut small = el("small").child(
        el("span")
            .class("entry-subtitle")
            .child(el("bdi").text(subtitle)),
    );
    if let Some(folder) = login.folder.as_ref().map(Destination::label) {
        small = small.child(
            el("span")
                .class("entry-folder")
                .child(el("bdi").text(vault_text(folder))),
        );
    }
    let mut heading = el("span")
        .class("entry-heading")
        .child(el("strong").child(el("bdi").text(title)));
    if login.needs_work {
        heading = heading.child(
            el("span")
                .class("entry-warning-label")
                .attr("aria-hidden", "true")
                .text("Needs attention"),
        );
    }
    let mut main = el("button")
        .attr("type", "button")
        .key("main")
        .id(&format!("account-{i}"))
        .class("entry-row-main")
        .on_context(move |r| Msg::Context(i, r))
        .attr("aria-label", &label)
        .attr_if("aria-current", "true", selected && !selecting)
        .attr_if(
            "aria-pressed",
            if checked == Some(true) {
                "true"
            } else {
                "false"
            },
            selecting,
        )
        .on_click(activate)
        .on_key(keys)
        .child(
            el("span")
                .class("entry-avatar")
                .attr("aria-hidden", "true")
                .child(
                    el("span")
                        .class("website-icon-content")
                        .text(vault_text(&login.initials)),
                ),
        )
        .child(el("span").class("entry-title").child(heading).child(small));
    if login.needs_work {
        main = main.child(
            el("span")
                .class("entry-warning")
                .attr("role", "img")
                .attr("aria-label", "Needs attention"),
        );
    }
    let favourite = if login.favourite {
        format!("Remove {label} from favourites")
    } else {
        format!("Add {label} to favourites")
    };
    el("div")
        .key(i)
        .class("entry-row")
        .attr("aria-label", &label)
        .attr("tabindex", "-1")
        .on_context(move |r| Msg::Context(i, r))
        .class_if("selected", selected && !selecting)
        .class_if("multi-selected", checked == Some(true))
        .attr("data-animate", "")
        .attr("role", "listitem")
        .child(
            el("input")
                .class("entry-select-box")
                .id(&format!("check-{i}"))
                .checkbox(checked.unwrap_or(false), false)
                .attr_if("disabled", "", !selecting)
                .on_click(Msg::Bulk(BulkAction::Toggle(i)))
                .on_key(keys)
                .attr("aria-label", &format!("Select {label}")),
        )
        .child(main)
        .child(
            el("button")
                .attr("type", "button")
                .key("favourite")
                .class("entry-favourite")
                .on_context(move |r| Msg::Context(i, r))
                .class_if("active", login.favourite)
                .attr("aria-label", &favourite)
                .attr(
                    "title",
                    if login.favourite {
                        "Remove from favourites"
                    } else {
                        "Add to favourites"
                    },
                )
                .attr(
                    "aria-pressed",
                    if login.favourite { "true" } else { "false" },
                )
                .on_click(Msg::ToggleFavourite(i))
                .child(icon(
                    if login.favourite {
                        "star-filled"
                    } else {
                        "star"
                    },
                    20,
                    1.8,
                )),
        )
}

impl Desktop {
    fn entry_row(login: Rc<Login>, i: usize, selected: bool, checked: Option<bool>) -> Child<Msg> {
        let dep = (i, selected, login.rev, checked);
        memo(i, dep, move || {
            build_entry_row(&login, i, selected, checked)
        })
    }

    pub(super) fn columns(&self) -> usize {
        if self.list.grid_preferred && self.wide && !self.list.detail {
            2
        } else {
            1
        }
    }

    pub(super) fn result_position(&self, i: usize) -> Option<usize> {
        self.list.order.position(i)
    }

    pub(super) fn shows_results(&self) -> bool {
        self.page == Some(Page::Vault) && (!self.list.detail || self.wide || self.list.pinned_list)
    }

    fn results(&self) -> El<Msg> {
        if self.list.order.keys().is_empty() {
            let filtered = self.list.collection != Collection::All || self.list.flagged;
            return el("div")
                .key("empty")
                .class("empty-vault state-panel")
                .child(icon("search", 24, 1.8))
                .child(el("h3").text("No matching items"))
                .child(
                    el("button")
                        .class("secondary-button")
                        .on_click(if filtered {
                            Msg::ClearFilters
                        } else {
                            Msg::ClearSearch
                        })
                        .text(if !filtered {
                            "Clear query"
                        } else if self.list.query.is_empty() {
                            "Show all items"
                        } else {
                            "Search all items"
                        }),
                );
        }
        let columns = self.columns();
        let indices = self.list.order.clone();
        let selection = self.bulk.as_ref().map(|bulk| bulk.selection.clone());
        let marks = selection.clone();
        let logins = self.logins.clone();
        let selected = self.list.selected;
        let grid = columns == 2;
        let height = if self.list.pinned_list {
            RowHeight::Fixed(58.)
        } else {
            RowHeight::Uniform(if grid { 72. } else { 56. })
        };
        let row_indices = indices.clone();
        let data = logins.clone();
        let dependency = move |row: usize| {
            let item = |pos: usize| {
                row_indices.keys().get(pos).map(|&i| {
                    (
                        i,
                        data[i].rev,
                        selected == Some(i),
                        marks.as_ref().map(|s| s.keys().contains(&i)),
                    )
                })
            };
            (item(row * columns), grid.then(|| item(row * columns + 1)))
        };
        let build_row = move |row: usize| {
            let indices = indices.keys();
            let first = row * columns;
            let item = |&i: &usize| {
                Self::entry_row(
                    logins[i].clone(),
                    i,
                    selected == Some(i),
                    selection.as_ref().map(|s| s.keys().contains(&i)),
                )
            };
            if !grid {
                return item(&indices[first]);
            }
            el("div").attr("role", "presentation")
                .style("display:grid;grid-template-columns:repeat(2,minmax(0,1fr));column-gap:var(--space-3)")
                .children(indices[first..].iter().take(columns).map(item)).into()
        };
        let mut list = virtual_list(self.shown_count().div_ceil(columns), height, build_row)
            .collection(&self.list.order, columns)
            .class_if("selecting", self.bulk.is_some())
            .key("list")
            .id("results")
            .class("entry-list")
            .class_if("grid", grid)
            .attr("role", "list")
            .attr(
                "aria-label",
                if self.bulk.is_some() {
                    "Select items"
                } else {
                    "Saved items"
                },
            );
        if !self.list.pinned_list {
            list = list.memoize_rows(dependency);
        }
        if grid {
            list = list.style("grid-template-columns:minmax(0,1fr)");
        }
        list
    }

    pub(super) fn vault(&self) -> El<Msg> {
        let count = self.shown_count();
        let findings = self.findings();
        let first = self.list.order.keys().first().copied();
        let editing_bulk = self
            .bulk
            .as_ref()
            .is_some_and(|b| !matches!(b.editor, bulk::Editor::Actions));
        let selecting = self.bulk.is_some();
        let has_query = !self.list.query.is_empty();
        let search = el("div")
            .class("search-box")
            .child(icon("search", 18, 1.8))
            .child(
                el("input")
                    .id(SEARCH_ID)
                    .attr("value", &self.list.query)
                    .attr(
                        "placeholder",
                        if self.wide {
                            "Search name, username or site"
                        } else {
                            "Search vault"
                        },
                    )
                    .attr("aria-label", "Search saved items")
                    .attr("aria-keyshortcuts", "Control+K Meta+K /")
                    .on_key(move |e| match e.key {
                        Key::Escape if editing_bulk || (selecting && !has_query) => {
                            Some(Msg::Bulk(BulkAction::Back))
                        }
                        Key::Escape => Some(Msg::ClearSearch),
                        Key::Down if plain(e) => Some(Msg::Move(None, Key::Home)),
                        Key::Enter if plain(e) => first.map(Msg::Select),
                        _ => None,
                    })
                    .on_click(Msg::FocusSearch)
                    .on_input(Msg::Search),
            )
            .child(if self.list.query.is_empty() {
                el("kbd").attr("aria-hidden", "true").text("/")
            } else {
                el("button")
                    .attr("aria-label", "Clear search")
                    .on_click(Msg::ClearSearch)
                    .text("×")
            });
        let mut search = Some(search);
        let header = el("header")
            .class("vault-view-header")
            .child(el("h2").text("Vault"))
            .child(
                el("button")
                    .class("security-summary-button")
                    .on_click(Msg::ShowFlagged)
                    .child(icon("shield-alert", 15, 1.8))
                    .text(match findings {
                        0 => "Checkup".to_string(),
                        1 => "1 finding".to_string(),
                        _ => format!("{findings} findings"),
                    }),
            )
            .children(if self.list.pinned_list {
                None
            } else {
                search.take()
            })
            .child(
                el("div")
                    .class("add-item-menu")
                    .child(
                        el("button")
                            .class("secondary-button")
                            .id("new-typed-item")
                            .attr("type", "button")
                            .on_click(Msg::Workflow(WorkflowMsg::OpenTypedCreate(
                                RecordKind::SecureNote,
                            )))
                            .attr_if("disabled", "", selecting)
                            .text("New type"),
                    )
                    .child(
                        el("button")
                            .class("add-login-button")
                            .id("add-login")
                            .on_click(Msg::BeginEdit(None))
                            .attr_if("disabled", "", selecting)
                            .child(icon("plus", 15, 2.2))
                            .child(
                                el("span")
                                    .text("Add")
                                    .child(el("span").class("add-item-suffix").text(" item")),
                            ),
                    ),
            );
        let kind_label = match self.workflows.kind_filter {
            Some(kind) => format!("Type: {}", kind.label()),
            None => "Types".to_string(),
        };
        let kind_bar = self.workflows.kind_panel_open.then(|| {
            el("div")
                .class("vault-kind-bar")
                .attr("role", "group")
                .attr("aria-label", "Filter by record type")
                .child(
                    el("button")
                        .id("kind-filter-all")
                        .attr("type", "button")
                        .class("workflow-chip")
                        .class_if("active", self.workflows.kind_filter.is_none())
                        .attr(
                            "aria-pressed",
                            if self.workflows.kind_filter.is_none() {
                                "true"
                            } else {
                                "false"
                            },
                        )
                        .on_click(Msg::Workflow(WorkflowMsg::SetKindFilter(None)))
                        .text("All types"),
                )
                .children(RecordKind::ALL.into_iter().map(|kind| {
                    let active = self.workflows.kind_filter == Some(kind);
                    el("button")
                        .id(&format!("kind-filter-{}", kind.id()))
                        .key(kind.id())
                        .attr("type", "button")
                        .class("workflow-chip")
                        .class_if("active", active)
                        .attr("aria-pressed", if active { "true" } else { "false" })
                        .on_click(Msg::Workflow(WorkflowMsg::SetKindFilter(Some(kind))))
                        .text(kind.label())
                }))
        });
        let folder_bar =
            (self.store.allows_folders() && self.workflows.folder_panel_open).then(|| {
                let mut bar = el("div")
                    .class("vault-folder-bar")
                    .child(
                        el("input")
                            .id("folder-name-input")
                            .attr("type", "text")
                            .attr("placeholder", "Folder name")
                            .attr("aria-label", "Folder name")
                            .attr("value", &self.workflows.folder_input)
                            .on_input(|v| Msg::Workflow(WorkflowMsg::FolderInput(v))),
                    )
                    .child(
                        el("button")
                            .id("create-folder")
                            .attr("type", "button")
                            .class("secondary-button")
                            .on_click(Msg::Workflow(WorkflowMsg::CreateFolder))
                            .text("Add folder"),
                    );
                if let Collection::Stored(folder) = &self.list.collection {
                    bar = bar
                        .child(
                            el("button")
                                .id("rename-folder")
                                .attr("type", "button")
                                .class("secondary-button")
                                .on_click(Msg::Workflow(WorkflowMsg::RenameFolder(
                                    folder.id.clone(),
                                    self.workflows.folder_input.clone(),
                                )))
                                .text("Rename"),
                        )
                        .child(
                            el("button")
                                .id("delete-folder")
                                .attr("type", "button")
                                .class("text-button")
                                .on_click(Msg::Workflow(WorkflowMsg::DeleteFolder(
                                    folder.id.clone(),
                                )))
                                .text("Delete folder"),
                        );
                }
                bar
            });
        let controls_row = el("div")
            .class("vault-controls-row")
            .child(
                el("button")
                    .id("toggle-kind-filter")
                    .attr("type", "button")
                    .class("workflow-chip")
                    .class_if(
                        "active",
                        self.workflows.kind_panel_open || self.workflows.kind_filter.is_some(),
                    )
                    .attr(
                        "aria-expanded",
                        if self.workflows.kind_panel_open {
                            "true"
                        } else {
                            "false"
                        },
                    )
                    .on_click(Msg::Workflow(WorkflowMsg::ToggleKindPanel))
                    .text(kind_label),
            )
            .children(self.store.allows_folders().then(|| {
                let folder_btn_label = if matches!(self.list.collection, Collection::Stored(_)) {
                    "Manage folder"
                } else {
                    "New folder"
                };
                el("button")
                    .id("toggle-folder-form")
                    .attr("type", "button")
                    .class("workflow-chip")
                    .class_if("active", self.workflows.folder_panel_open)
                    .attr(
                        "aria-expanded",
                        if self.workflows.folder_panel_open {
                            "true"
                        } else {
                            "false"
                        },
                    )
                    .on_click(Msg::Workflow(WorkflowMsg::ToggleFolderPanel))
                    .text(folder_btn_label)
            }));
        let mut panel = el("section")
            .class("entry-list-panel")
            .attr("aria-label", "Saved items")
            .child(
                el("div").class("panel-heading").child(
                    el("div")
                        .child(el("h2").child(el("bdi").text(self.list.collection.label())))
                        .child(el("p").attr("role", "status").text(if count == 1 {
                            "1 item".into()
                        } else {
                            format!("{count} items")
                        })),
                ),
            )
            .children(search)
            .child(self.list_tools())
            .children((!self.list.pinned_list && self.bulk.is_none()).then(|| {
                el("div")
                    .class("vault-controls-bar")
                    .child(controls_row)
                    .children(kind_bar)
                    .children(folder_bar)
            }));
        if self.list.collection != Collection::All
            || self.list.flagged
            || self.workflows.kind_filter.is_some()
        {
            let mut active_filters = el("div")
                .class("active-filters")
                .attr("role", "group")
                .attr("aria-label", "Active filters");
            if self.list.collection != Collection::All || self.list.flagged {
                let label = if self.list.flagged {
                    "Needs attention"
                } else {
                    self.list.collection.label()
                };
                active_filters = active_filters.child(
                    el("button")
                        .class("active-filter")
                        .attr("aria-label", &format!("Remove {label} filter"))
                        .on_click(Msg::ClearFilters)
                        .child(el("bdi").text(label))
                        .child(el("span").attr("aria-hidden", "true").text(" ×")),
                );
            }
            if let Some(kind) = self.workflows.kind_filter {
                let label = kind.label();
                active_filters = active_filters.child(
                    el("button")
                        .id("clear-kind-filter")
                        .class("active-filter")
                        .attr("aria-label", &format!("Remove {label} type filter"))
                        .on_click(Msg::Workflow(WorkflowMsg::SetKindFilter(None)))
                        .child(el("bdi").text(label))
                        .child(el("span").attr("aria-hidden", "true").text(" ×")),
                );
            }
            panel = panel.child(active_filters);
        }
        let mut layout = el("div")
            .class(if self.list.detail {
                "vault-layout pane-detail"
            } else {
                "vault-layout pane-list"
            })
            .children(self.shows_results().then(|| {
                panel
                    .children(self.bulk.as_ref().map(|b| self.bulk_bar(b)))
                    .child(self.results())
            }));
        if self.list.detail {
            if self.wide {
                layout = layout.style("grid-template-columns:340px auto minmax(0,1fr)");
            }
            layout = layout
                .child(
                    el("div")
                        .class("panel-resizer")
                        .attr("role", "separator")
                        .attr("aria-orientation", "vertical")
                        .attr("aria-label", "Resize the item list"),
                )
                .child(
                    el("section")
                        .class("login-card-area")
                        .child(
                            el("button")
                                .id("back")
                                .class("vault-back-button")
                                .on_click(Msg::Back)
                                .child(icon("chevron-left", 15, 1.8))
                                .text(" Back to items"),
                        )
                        .children(self.login_card()),
                );
        }
        el("section")
            .class("workspace vault-workspace")
            .attr("aria-labelledby", "workspace-heading")
            .child(
                el("h1")
                    .id("workspace-heading")
                    .class("sr-only")
                    .text("Your vault"),
            )
            .child(
                el("p")
                    .class("sr-only")
                    .attr("role", "status")
                    .text("Current section: Your vault"),
            )
            .child(header)
            .children(self.store.notice.map(|s| {
                el("p")
                    .class("editor-notice")
                    .attr("role", "status")
                    .text(s)
            }))
            .child(layout)
    }

    pub(super) fn collections(&self) -> Vec<Collection> {
        let mut options = vec![Collection::All, Collection::Favourites];
        if let Some(folders) = &self.store.folders {
            options.extend(folders.iter().cloned().map(Collection::Stored));
        } else {
            options.extend(self.folders.map(Collection::Folder));
        }
        options
    }

    fn choices(&self, filter: bool) -> El<Msg> {
        let options = self.collections();
        let (id, role, label, open, current) = if filter {
            (
                "filter",
                "menu",
                "Filter items",
                self.list.filter_open,
                options
                    .iter()
                    .position(|v| *v == self.list.collection)
                    .unwrap_or(0),
            )
        } else {
            (
                "sort",
                "listbox",
                "Sort items",
                self.list.sort_open,
                self.list.sort,
            )
        };
        let mut trigger = el("button")
            .id(id)
            .class("sort-select-trigger")
            .class_if("filter-trigger", filter)
            .class_if("filtered", filter && current != 0)
            .attr("aria-haspopup", role)
            .attr("aria-expanded", &open.to_string())
            .attr_if("aria-controls", &format!("{id}-options"), open)
            .on_click(if filter {
                Msg::ToggleFilter
            } else {
                Msg::ToggleSort
            })
            .on_key(move |e| {
                matches!(e.key, Key::Down | Key::Up).then_some(Msg::MenuFocus(filter, current))
            });
        trigger = if filter {
            trigger
                .attr(
                    "aria-label",
                    &format!("Filter items, currently {}", self.list.collection.label()),
                )
                .child(icon("custom", 16, 1.8))
                .child(el("span").text(if current == 0 {
                    "Filter"
                } else {
                    "Filter · 1"
                }))
        } else {
            trigger
                .attr("aria-label", label)
                .attr("aria-describedby", "sort-value")
                .child(
                    el("span")
                        .id("sort-value")
                        .child(el("bdi").text(SORT_MODES[current])),
                )
        };
        let mut root = el("div")
            .key(id)
            .class(if filter {
                "filter-menu"
            } else {
                "sort-control"
            })
            .child(trigger.child(chevron_down()));
        if open {
            let labels: Rc<Vec<String>> = Rc::new(if filter {
                options.iter().map(|c| c.label().to_owned()).collect()
            } else {
                SORT_MODES.into_iter().map(str::to_owned).collect()
            });
            let menu = el("div")
                .id(&format!("{id}-options"))
                .class(if filter {
                    "choice-menu filter-options"
                } else {
                    "choice-menu sort-menu"
                })
                .attr("role", role)
                .attr("aria-label", label)
                .children(labels.iter().enumerate().map(|(i, name)| {
                    let labels = labels.clone();
                    el("button")
                        .id(&format!("{id}-{i}"))
                        .attr("role", if filter { "menuitemradio" } else { "option" })
                        .attr(
                            if filter {
                                "aria-checked"
                            } else {
                                "aria-selected"
                            },
                            &(i == current).to_string(),
                        )
                        .attr("tabindex", "-1")
                        .on_click(if filter {
                            Msg::Collection(options[i].clone())
                        } else {
                            Msg::Sort(i)
                        })
                        .on_key(move |e| {
                            let n = labels.len();
                            let next = match e.key {
                                Key::Up => (i + n - 1) % n,
                                Key::Down => (i + 1) % n,
                                Key::Home => 0,
                                Key::End => n - 1,
                                Key::Char(c) if plain(e) => {
                                    (1..=n).map(|k| (i + k) % n).find(|&j| {
                                        labels[j].to_lowercase().starts_with(c.to_ascii_lowercase())
                                    })?
                                }
                                _ => return None,
                            };
                            Some(Msg::MenuFocus(filter, next))
                        })
                        .child(el("bdi").text(name.as_str()))
                        .child(el("span").class("menu-check").child(icon("check", 16, 1.8)))
                }));
            let menu = if filter {
                menu.style("padding:6px")
            } else {
                menu.style("width:13rem")
            };
            root = root.child(menu.overlay(Anchor::Element(id.into()), Msg::Dismiss));
        }
        root
    }

    fn list_tools(&self) -> El<Msg> {
        let mut tools = el("div").class("vault-list-tools");
        if self.wide && !self.list.detail {
            tools = tools.child(
                el("div")
                    .class("vault-segments collections")
                    .attr("role", "group")
                    .attr("aria-label", "Collections")
                    .child(selection::segment(self.segment_positions[0].clone()))
                    .children(self.collections().into_iter().take(4).map(|c| {
                        el("button")
                            .attr("aria-pressed", &(c == self.list.collection).to_string())
                            .on_click(Msg::Collection(c.clone()))
                            .child(el("bdi").text(c.label()))
                    })),
            );
        }
        tools = tools
            .child(self.choices(true))
            .child(self.choices(false))
            .child(
                el("button")
                    .class("select-logins-button")
                    .id("select")
                    .class_if("active", self.bulk.is_some())
                    .attr("aria-pressed", &self.bulk.is_some().to_string())
                    .on_click(Msg::Bulk(BulkAction::Mode))
                    .text(if self.bulk.is_some() {
                        "Done"
                    } else {
                        "Select"
                    }),
            );
        if self.wide && !self.list.detail {
            tools = tools.child(
                el("div")
                    .class("vault-segments")
                    .attr("role", "group")
                    .attr("aria-label", "Item layout")
                    .child(selection::segment(self.segment_positions[1].clone()))
                    .children(
                        [(true, "Grid view", "grid"), (false, "List view", "list")]
                            .into_iter()
                            .map(|(grid, label, name)| {
                                el("button")
                                    .attr("aria-label", label)
                                    .attr("title", label)
                                    .attr(
                                        "aria-pressed",
                                        &(grid == self.list.grid_preferred).to_string(),
                                    )
                                    .on_click(Msg::Grid(grid))
                                    .child(icon(name, 18, 1.8))
                            }),
                    ),
            );
        }
        tools
    }
}
