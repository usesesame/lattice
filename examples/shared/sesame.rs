#![allow(dead_code)]

use latticeui::css::sheet::{FontFace, FontSource, MediaEnv, Stylesheet};
use latticeui::layout::TextMeasure;
use latticeui::platform::{Key, KeyEvent};
use latticeui::secret::Secret;
use latticeui::style::cascade::Stylist;
use latticeui::text::SystemText;
use latticeui::ui::{Context, El, Program, Runtime, el};
use std::path::{Path, PathBuf};

struct Login {
    title: &'static str,
    site: &'static str,
    username: &'static str,
    initials: &'static str,
    folder: Option<&'static str>,
    needs_work: bool,
}

const LOGINS: [Login; 7] = [
    Login {
        title: "Northwind Mail",
        site: "mail.northwind.example",
        username: "alex@northwind.example",
        initials: "NM",
        folder: None,
        needs_work: false,
    },
    Login {
        title: "Contoso Bank",
        site: "contoso.example",
        username: "a.rivera",
        initials: "CB",
        folder: Some("Money"),
        needs_work: false,
    },
    Login {
        title: "Fabrikam Cloud",
        site: "fabrikam.example",
        username: "alex@fabrikam.example",
        initials: "FC",
        folder: Some("Work"),
        needs_work: false,
    },
    Login {
        title: "Tailspin Air",
        site: "tailspin.example",
        username: "ARIVERA42",
        initials: "TA",
        folder: None,
        needs_work: true,
    },
    Login {
        title: "Woodgrove Library",
        site: "woodgrove.example",
        username: "alex.rivera",
        initials: "WL",
        folder: None,
        needs_work: false,
    },
    Login {
        title: "Litware Forum",
        site: "forum.litware.example",
        username: "riverside",
        initials: "LF",
        folder: None,
        needs_work: true,
    },
    Login {
        title: "Adatum Energy",
        site: "adatum.example",
        username: "",
        initials: "AE",
        folder: Some("Home"),
        needs_work: false,
    },
];

const NAVIGATION: [(&str, &[(&str, &str)]); 3] = [
    (
        "Workspace",
        &[
            ("vault", "Vault"),
            ("authenticator", "Authenticator"),
            ("security", "Security"),
        ],
    ),
    (
        "Manage",
        &[
            ("tools", "Tools"),
            ("backups", "Backups"),
            ("history", "History"),
            ("trash", "Trash"),
        ],
    ),
    ("", &[("settings", "Settings")]),
];

const NAV_ICONS: [(&str, &str); 8] = [
    ("vault", "vault"),
    ("authenticator", "shield"),
    ("security", "shield"),
    ("tools", "key"),
    ("backups", "archive"),
    ("history", "refresh"),
    ("trash", "trash"),
    ("settings", "settings"),
];

struct CheckupLogin {
    login: Option<usize>,
}

const TWO_FACTOR_LOGINS: [usize; 2] = [1, 2];
const BREACHED: [CheckupLogin; 2] = [
    CheckupLogin { login: Some(3) },
    CheckupLogin { login: None },
];

fn icon(name: &str, size: u32, stroke_width: f32) -> El<Msg> {
    let size = size.to_string();
    let mut svg = el("svg")
        .class("svelte-icon")
        .attr("width", &size)
        .attr("height", &size)
        .attr("viewBox", "0 0 24 24")
        .attr("preserveAspectRatio", "xMidYMid meet")
        .attr("fill", "none")
        .attr("stroke", "currentColor")
        .attr("stroke-width", &stroke_width.to_string())
        .attr("stroke-linecap", "round")
        .attr("stroke-linejoin", "round")
        .attr("aria-hidden", "true")
        .attr("focusable", "false");
    if let Some(graphic) = crate::icons::graphic(name) {
        svg = svg.graphic(graphic);
    }
    svg
}

fn chevron_down() -> El<Msg> {
    let mut svg = el("svg")
        .attr("viewBox", "0 0 12 12")
        .attr("aria-hidden", "true");
    if let Some(graphic) = crate::icons::graphic("chevron-down") {
        svg = svg.graphic(graphic);
    }
    svg
}

const SEARCH_ID: &str = "vault-search";
const PASSWORD_ID: &str = "master-password";

#[derive(Clone, Debug)]
pub enum Msg {
    Password(Secret),
    Unlock,
    Lock,
    Navigate(&'static str),
    Search(String),
    ClearSearch,
    Select(usize),
    CopyUsername(usize),
    CopyPassword(usize),
    ToggleSort,
    Filter(bool),
    ToggleRefresh,
    Sort(usize),
    ShowFlagged,
    OpenLogin(usize),
    ToggleClear,
    ToggleDiagnostics,
}

const SORT_MODES: [&str; 4] = ["Name", "Recently used", "Recently changed", "Weakest first"];

const CLEAR_COPIED_PASSWORD: std::time::Duration = std::time::Duration::from_secs(30);

fn demo_password(login: &Login) -> Secret {
    let mut s = Secret::with_capacity(32);
    s.push_str("demo-");
    s.push_str(login.initials);
    s.push_str("-correct-horse-42");
    s
}

pub struct Preview {
    unlocked: bool,
    password: Secret,
    error: Option<&'static str>,
    view: &'static str,
    query: String,
    selected: Option<usize>,
    sort: usize,
    sort_open: bool,
    flagged: bool,
    refreshing: bool,
    clear_open: bool,
    diagnostics_open: bool,
    pub dark: bool,
}

fn on_enter(msg: Msg) -> impl Fn(&KeyEvent) -> Option<Msg> + 'static {
    move |event| (event.key == Key::Enter && event.pressed).then(|| msg.clone())
}

fn on_escape(msg: Msg) -> impl Fn(&KeyEvent) -> Option<Msg> + 'static {
    move |event| (event.key == Key::Escape && event.pressed).then(|| msg.clone())
}

impl Preview {
    pub fn new(dark: bool) -> Preview {
        Preview {
            unlocked: false,
            password: Secret::new(),
            error: None,
            view: "vault",
            query: String::new(),
            selected: None,
            sort: 0,
            sort_open: false,
            flagged: false,
            refreshing: false,
            clear_open: false,
            diagnostics_open: false,
            dark,
        }
    }

    fn shown(&self) -> Vec<usize> {
        let q = self.query.trim().to_lowercase();
        (0..LOGINS.len())
            .filter(|i| !self.flagged || LOGINS[*i].needs_work)
            .filter(|i| {
                let l = &LOGINS[*i];
                q.is_empty()
                    || l.title.to_lowercase().contains(&q)
                    || l.site.contains(&q)
                    || l.username.to_lowercase().contains(&q)
            })
            .collect()
    }

    fn chrome(&self) -> El<Msg> {
        el("header")
            .class("app-chrome")
            .child(
                el("div")
                    .class("chrome-brand")
                    .child(el("span").text("Sesame"))
                    .child(el("span").class("chrome-separator").text("/"))
                    .child(el("span").class("chrome-context").text("Preview mode")),
            )
            .child(el("div").class("chrome-drag-space"))
    }

    fn unlock_screen(&self) -> El<Msg> {
        let mut form = el("form")
            .child(el("label").attr("for", PASSWORD_ID).text("Master password"))
            .child(
                el("input")
                    .id(PASSWORD_ID)
                    .attr("name", PASSWORD_ID)
                    .attr("type", "password")
                    .attr("spellcheck", "false")
                    .secret_value(&self.password)
                    .attr_if("aria-invalid", "true", self.error.is_some())
                    .on_key(on_enter(Msg::Unlock))
                    .on_secret_input(Msg::Password),
            );
        if let Some(error) = self.error {
            form = form.child(
                el("p")
                    .id("unlock-error")
                    .class("form-error")
                    .attr("role", "alert")
                    .text(error),
            );
        }
        form = form
            .child(
                el("button")
                    .class("primary-button full")
                    .attr("type", "submit")
                    .on_click(Msg::Unlock)
                    .text("Unlock vault"),
            )
            .child(
                el("button")
                    .attr("type", "button")
                    .class("text-button unlock-alternative")
                    .text("Use recovery kit instead"),
            );
        el("main").class("welcome-shell").child(
            el("section")
                .class("unlock-card")
                .attr("aria-labelledby", "unlock-heading")
                .child(
                    el("div")
                        .class("card-topline")
                        .child(el("span").text("Unlock Sesame"))
                        .child(el("span").class("beta-chip").text("BETA")),
                )
                .child(
                    el("h1")
                        .id("unlock-heading")
                        .text("Enter your master password"),
                )
                .child(el("p").text("This vault opens with the master password you chose."))
                .child(form),
        )
    }

    fn sidebar(&self) -> El<Msg> {
        let nav =
            el("nav")
                .attr("aria-label", "Primary navigation")
                .children(NAVIGATION.iter().map(|(label, items)| {
                    let mut group = el("div")
                        .key(items[0].0)
                        .class("nav-group")
                        .class_if("utility", label.is_empty());
                    if !label.is_empty() {
                        group = group.child(el("p").class("nav-label").text(*label));
                    }
                    group.children(items.iter().map(|(id, label)| {
                        el("button")
                            .key(*id)
                            .attr("type", "button")
                            .class_if("active", self.view == *id)
                            .attr_if("aria-current", "page", self.view == *id)
                            .attr("aria-label", label)
                            .on_click(Msg::Navigate(id))
                            .child(
                                el("span")
                                    .class("nav-icon")
                                    .attr("aria-hidden", "true")
                                    .child(icon(
                                        NAV_ICONS
                                            .iter()
                                            .find(|(view, _)| view == id)
                                            .map_or("fallback", |(_, name)| *name),
                                        16,
                                        1.9,
                                    )),
                            )
                            .child(el("span").class("nav-text").text(*label))
                    }))
                }));
        el("aside")
            .class("sidebar")
            .child(el("div").class("brand").child(el("span").text("Sesame")))
            .child(nav)
            .child(
                el("div")
                    .class("sidebar-bottom")
                    .child(
                        el("button")
                            .attr("type", "button")
                            .class("lock-button")
                            .attr("aria-label", "Lock vault")
                            .on_click(Msg::Lock)
                            .child(
                                el("span")
                                    .class("nav-icon")
                                    .attr("aria-hidden", "true")
                                    .child(icon("lock", 15, 1.8)),
                            )
                            .child(el("span").class("nav-text").text("Lock vault")),
                    )
                    .child(
                        el("div").class("sidebar-footer").child(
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
                                .child(el("p").text("Auto-lock after 5 min")),
                        ),
                    ),
            )
    }

    fn entry_row(&self, i: usize) -> El<Msg> {
        let login = &LOGINS[i];
        let selected = self.selected == Some(i);
        let mut small = el("small").child(el("span").class("entry-subtitle").text(login.site));
        if let Some(folder) = login.folder {
            small = small.child(el("span").class("entry-folder").text(folder));
        }
        let mut main = el("button")
            .attr("type", "button")
            .class("entry-row-main")
            .attr_if("aria-current", "true", selected)
            .on_click(Msg::Select(i))
            .child(
                el("span").class("entry-avatar").child(
                    el("span")
                        .class("website-icon-content")
                        .text(login.initials),
                ),
            )
            .child(
                el("span")
                    .class("entry-title")
                    .child(el("strong").text(login.title))
                    .child(small),
            );
        if login.needs_work {
            main = main.child(
                el("span")
                    .class("entry-warning")
                    .attr("role", "img")
                    .attr("aria-label", "Needs attention")
                    .child(
                        el("span")
                            .class("entry-warning-label")
                            .text("Needs attention"),
                    ),
            );
        }
        el("div")
            .key(login.title)
            .class("entry-row")
            .class_if("selected", selected)
            .attr("role", "listitem")
            .child(main)
    }

    fn login_card(&self) -> El<Msg> {
        let area = el("section").class("login-card-area");
        let Some(login) = self.selected.map(|i| &LOGINS[i]) else {
            return area.child(
                el("div")
                    .class("select-entry state-panel")
                    .child(el("h2").text("Select an item"))
                    .child(el("p").text("Its details will appear here.")),
            );
        };
        let mut meta = el("div").class("login-meta").child(
            el("a")
                .attr("href", &format!("https://{}", login.site))
                .text(login.site),
        );
        if let Some(folder) = login.folder {
            meta = meta
                .child(
                    el("span")
                        .class("login-meta-sep")
                        .attr("aria-hidden", "true")
                        .text("·"),
                )
                .child(
                    el("button")
                        .attr("type", "button")
                        .class("login-folder")
                        .text(folder),
                );
        }
        let username = if login.username.is_empty() {
            "No username saved"
        } else {
            login.username
        };
        area.child(
            el("div")
                .class("login-title-row")
                .child(
                    el("div").class("entry-avatar large-entry").child(
                        el("span")
                            .class("website-icon-content")
                            .text(login.initials),
                    ),
                )
                .child(el("div").child(el("h2").text(login.title)).child(meta)),
        )
        .child(
            el("section")
                .class("credentials-panel")
                .attr("aria-label", "Login details")
                .child(credential(
                    "Username",
                    username,
                    false,
                    Msg::CopyUsername(self.selected.unwrap_or(0)),
                ))
                .child(credential(
                    "Password",
                    "••••••••••••••••",
                    true,
                    Msg::CopyPassword(self.selected.unwrap_or(0)),
                )),
        )
    }

    fn filter(&self) -> El<Msg> {
        let x = if self.flagged { 85 } else { 3 };
        el("div")
            .class("auto-lock-options")
            .child(
                el("span")
                    .class("segment-marker")
                    .attr("data-placed", "")
                    .style(&format!(
                        "width:80px;height:30px;transform:translate({x}px,3px)"
                    )),
            )
            .children(
                [(false, "All"), (true, "Flagged")]
                    .into_iter()
                    .map(|(flag, label)| {
                        el("button")
                            .class(if flag == self.flagged { "active" } else { "" })
                            .attr(
                                "aria-pressed",
                                if flag == self.flagged {
                                    "true"
                                } else {
                                    "false"
                                },
                            )
                            .style(
                                "width:80px;display:flex;align-items:center;justify-content:center",
                            )
                            .text(label)
                            .on_click(Msg::Filter(flag))
                    }),
            )
    }

    fn refresh_notice(&self) -> El<Msg> {
        el("div")
            .class("toast")
            .child(
                el("span")
                    .class("inline-spinner")
                    .attr("aria-hidden", "true"),
            )
            .child(el("div").child(el("strong").text("Refreshing preview items")))
            .child(
                el("button")
                    .attr("aria-label", "Dismiss")
                    .text("×")
                    .on_click(Msg::ToggleRefresh),
            )
            .child(el("div").class("toast-timer"))
    }

    fn vault(&self) -> El<Msg> {
        let shown = self.shown();
        let count = match shown.len() {
            1 => "1 item".to_string(),
            n => format!("{n} items"),
        };
        let findings = LOGINS.iter().filter(|l| l.needs_work).count();
        let mut search = el("label")
            .class("search-box")
            .child(icon("search", 15, 1.8))
            .child(
                el("input")
                    .id(SEARCH_ID)
                    .attr("value", &self.query)
                    .attr("placeholder", "Search every item…")
                    .attr("aria-label", "Search every saved item")
                    .attr("maxlength", "200")
                    .on_key(on_escape(Msg::ClearSearch))
                    .on_input(Msg::Search),
            );
        search = if self.query.is_empty() {
            search.child(el("kbd").attr("aria-hidden", "true").text("/"))
        } else {
            search.child(
                el("button")
                    .attr("type", "button")
                    .attr("aria-label", "Clear search")
                    .on_click(Msg::ClearSearch)
                    .text("×"),
            )
        };
        let list = if shown.is_empty() {
            el("div")
                .class("empty-vault state-panel")
                .child(el("h3").text("No matching items"))
                .child(el("p").text("Try another search, category, or collection."))
                .child(
                    el("button")
                        .class("secondary-button")
                        .on_click(Msg::ClearSearch)
                        .text("Show everything"),
                )
        } else {
            el("div")
                .class("entry-list")
                .attr("role", "list")
                .attr("aria-label", "Saved items")
                .children(shown.into_iter().map(|i| self.entry_row(i)))
        };
        el("section")
            .class("workspace vault-workspace")
            .child(
                el("header")
                    .class("vault-view-header")
                    .style("flex-wrap:wrap")
                    .child(el("div").child(el("h2").text("Vault")))
                    .child(self.filter())
                    .child(
                        el("button")
                            .class("secondary-button")
                            .text(if self.refreshing {
                                "Stop refresh"
                            } else {
                                "Refresh"
                            })
                            .on_click(Msg::ToggleRefresh),
                    )
                    .child(
                        el("button")
                            .attr("type", "button")
                            .class("security-summary-button")
                            .text(format!("{findings} findings")),
                    ),
            )
            .child(
                el("div")
                    .class("vault-layout pane-list")
                    .style("grid-template-columns: 340px auto minmax(0, 1fr)")
                    .child(
                        el("section")
                            .class("entry-list-panel")
                            .attr("aria-label", "Saved items")
                            .child(
                                el("div").class("panel-heading").child(
                                    el("div")
                                        .child(el("h2").text("All items"))
                                        .child(el("p").text(count)),
                                ),
                            )
                            .child(search)
                            .child(self.sort_control())
                            .child(list),
                    )
                    .child(
                        el("div")
                            .class("panel-resizer")
                            .attr("role", "separator")
                            .attr("aria-orientation", "vertical"),
                    )
                    .child(self.login_card()),
            )
    }

    fn sort_control(&self) -> El<Msg> {
        let mut control = el("div").class("sort-control").child(
            el("button")
                .attr("type", "button")
                .class("sort-select-trigger")
                .attr("aria-haspopup", "listbox")
                .attr(
                    "aria-expanded",
                    if self.sort_open { "true" } else { "false" },
                )
                .on_click(Msg::ToggleSort)
                .child(el("span").text(SORT_MODES[self.sort]))
                .child(chevron_down()),
        );
        if self.sort_open {
            control = control.child(
                el("div")
                    .class("sort-menu")
                    .attr("role", "listbox")
                    .attr("aria-label", "Sort items")
                    .children(SORT_MODES.iter().enumerate().map(|(i, label)| {
                        el("button")
                            .attr("type", "button")
                            .attr("role", "option")
                            .class_if("selected", i == self.sort)
                            .on_click(Msg::Sort(i))
                            .text(*label)
                    })),
            );
        }
        el("div").class("vault-list-tools").child(control)
    }

    fn other_view(&self) -> El<Msg> {
        let label = NAVIGATION
            .iter()
            .flat_map(|(_, items)| items.iter())
            .find(|(id, _)| *id == self.view)
            .map_or("Vault", |(_, label)| *label);
        el("section").class("workspace").child(
            el("div")
                .class("select-entry state-panel")
                .child(el("h2").text(label))
                .child(
                    el("p").text("This preview builds the Vault, Security and Settings screens."),
                ),
        )
    }

    fn checkup_login(&self, entry: &CheckupLogin) -> El<Msg> {
        let login = entry.login.map(|i| &LOGINS[i]);
        let mut button = el("button")
            .attr("type", "button")
            .class("checkup-login")
            .attr_if("disabled", "", login.is_none());
        if let Some(i) = entry.login {
            button = button.on_click(Msg::OpenLogin(i));
        }
        el("li").key(login.map_or("deleted", |l| l.title)).child(
            button
                .child(
                    el("span").class("entry-avatar checkup-login-avatar").child(
                        el("span")
                            .class("website-icon-content")
                            .text(login.map_or("?", |l| l.initials)),
                    ),
                )
                .child(
                    el("span")
                        .class("checkup-login-text")
                        .child(el("strong").text(login.map_or("Deleted login", |l| l.title)))
                        .child(
                            el("small").text(
                                login
                                    .map(|l| l.site)
                                    .filter(|s| !s.is_empty())
                                    .unwrap_or("No website saved"),
                            ),
                        ),
                )
                .child(icon("chevron-right", 15, 1.8)),
        )
    }

    fn clear_row(icon_name: &str, title: &str, text: &str) -> El<Msg> {
        el("li")
            .key(title)
            .class("finding-row clear")
            .child(
                el("span")
                    .class("finding-icon")
                    .child(icon(icon_name, 15, 1.8)),
            )
            .child(
                el("div")
                    .child(el("h3").text(title))
                    .child(el("p").text(text)),
            )
    }

    fn checkup(&self) -> El<Msg> {
        let weak = LOGINS.iter().filter(|l| l.needs_work).count();
        let good = LOGINS.len() - weak;
        let mut clear = el("details")
            .class("clear-findings")
            .attr_if("open", "", self.clear_open)
            .child(
                el("summary")
                    .on_click(Msg::ToggleClear)
                    .child(icon("chevron-right", 15, 1.8))
                    .child(el("span").text("No issues"))
                    .child(
                        el("span")
                            .class("clear-findings-count")
                            .text("3 categories clear"),
                    ),
            );
        if self.clear_open {
            clear = clear.child(
                el("ul")
                    .class("clear-list")
                    .child(Self::clear_row(
                        "copy",
                        "Reused passwords",
                        "No reused passwords found",
                    ))
                    .child(Self::clear_row(
                        "alert",
                        "Common passwords",
                        "No common passwords found",
                    ))
                    .child(Self::clear_row(
                        "globe",
                        "Missing websites",
                        "Every login has a website",
                    )),
            );
        }
        let findings = el("section")
            .class("findings-list")
            .attr("aria-label", "Security findings")
            .child(
                el("button")
                    .key("weak")
                    .class("finding-row")
                    .on_click(Msg::ShowFlagged)
                    .child(el("span").class("finding-icon").child(icon("key", 15, 1.8)))
                    .child(
                        el("div")
                            .child(el("h3").text("Weak passwords"))
                            .child(el("p").text("Short or low-variety passwords to replace")),
                    )
                    .child(el("strong").text(weak.to_string()))
                    .child(icon("chevron-right", 18, 1.8)),
            )
            .child(
                el("div")
                    .key("two-factor")
                    .class("finding-row")
                    .child(
                        el("span")
                            .class("finding-icon")
                            .child(icon("shield", 15, 1.8)),
                    )
                    .child(
                        el("div")
                            .child(el("h3").text("Sites that offer 2FA"))
                            .child(el("p").text("These sites support 2FA or passkeys.")),
                    )
                    .child(el("strong").text(TWO_FACTOR_LOGINS.len().to_string()))
                    .child(
                        el("span")
                            .class("finding-chevron-space")
                            .attr("aria-hidden", "true"),
                    ),
            )
            .child(
                el("ul")
                    .key("two-factor-logins")
                    .class("checkup-logins finding-logins")
                    .attr("aria-label", "Sites that offer 2FA")
                    .children(
                        TWO_FACTOR_LOGINS
                            .iter()
                            .map(|i| self.checkup_login(&CheckupLogin { login: Some(*i) })),
                    ),
            )
            .child(clear.key("clear"));
        let breach = el("section")
            .class("breach-check")
            .attr("aria-label", "Breach check")
            .child(
                el("div")
                    .class("breach-check-head")
                    .child(el("span").class("breach-check-icon found").child(icon(
                        "shield-alert",
                        17,
                        1.8,
                    )))
                    .child(
                        el("div").child(el("h3").text("Breach check")).child(
                            el("p")
                                .class("breach-check-found")
                                .text("2 passwords appear in known breaches. Replace these first:"),
                        ),
                    ),
            )
            .child(
                el("ul")
                    .class("checkup-logins breach-check-list")
                    .attr("aria-label", "Logins with breached passwords")
                    .children(BREACHED.iter().map(|b| self.checkup_login(b))),
            )
            .child(
                el("button")
                    .attr("type", "button")
                    .class("secondary-button")
                    .text("Check again"),
            );
        el("section").class("workspace").child(
            el("section")
                .class("checkup-view")
                .child(
                    el("header")
                        .class("view-header")
                        .child(el("div").child(el("h2").text("Review your vault")))
                        .child(
                            el("div")
                                .class("view-header-aside")
                                .child(el("strong").text(format!("{good} of {}", LOGINS.len())))
                                .child(el("span").text("logins in good shape")),
                        ),
                )
                .child(findings)
                .child(breach),
        )
    }

    fn settings(&self) -> El<Msg> {
        let mut detail = el("details")
            .class("diagnostics-detail")
            .attr_if("open", "", self.diagnostics_open)
            .child(
                el("summary")
                    .on_click(Msg::ToggleDiagnostics)
                    .child(icon("chevron-right", 14, 1.8))
                    .text("Recent activity"),
            );
        if self.diagnostics_open {
            let breakdown = |title: &str, rows: &[(&str, &str)]| {
                el("div")
                    .class("diagnostics-breakdown")
                    .child(el("strong").text(title))
                    .child(el("ul").children(rows.iter().map(|(name, count)| {
                        el("li")
                            .key(*name)
                            .child(el("span").text(*name))
                            .child(el("small").text(*count))
                    })))
            };
            detail = detail.child(
                el("div")
                    .class("diagnostics-columns")
                    .child(breakdown(
                        "By area",
                        &[("unlock", "4 events"), ("sync", "3 events · 1 flagged")],
                    ))
                    .child(breakdown(
                        "Codes",
                        &[("vault.opened", "4 times"), ("sync.retry", "1 time")],
                    )),
            );
        }
        el("section").class("workspace").child(
            el("section")
                .class("settings-view")
                .child(
                    el("header")
                        .class("view-header")
                        .child(el("div").child(el("h2").text("Settings"))),
                )
                .child(
                    el("div").class("settings-groups").child(
                        el("section")
                            .class("settings-group")
                            .attr("aria-labelledby", "settings-group-data-diagnostics")
                            .child(
                                el("h3")
                                    .id("settings-group-data-diagnostics")
                                    .text("Diagnostics"),
                            )
                            .child(
                                el("div").class("settings-list").child(
                                    el("article")
                                        .class("settings-row-expandable")
                                        .child(
                                            el("div")
                                                .class("setting-copy")
                                                .child(el("strong").text("Local diagnostics"))
                                                .child(el("p").text(
                                                    "7 events stored, 1 flagged. Events record categories and timing only.",
                                                )),
                                        )
                                        .child(
                                            el("div")
                                                .class("diagnostic-actions")
                                                .child(
                                                    el("button")
                                                        .attr("type", "button")
                                                        .class("secondary-button settings-manage")
                                                        .text("Export"),
                                                )
                                                .child(
                                                    el("button")
                                                        .attr("type", "button")
                                                        .class("text-button")
                                                        .text("Clear"),
                                                ),
                                        )
                                        .child(detail),
                                ),
                            ),
                    ),
                ),
        )
    }
}

fn credential(label: &str, value: &str, concealed: bool, copy: Msg) -> El<Msg> {
    el("div")
        .key(label)
        .class("credential-row")
        .child(
            el("div")
                .class("credential-label")
                .child(el("span").text(label)),
        )
        .child(el("code").class_if("concealed", concealed).text(value))
        .child(
            el("button")
                .attr("type", "button")
                .class("credential-button")
                .attr("aria-label", &format!("Copy {label}"))
                .text("Copy")
                .on_click(copy),
        )
}

impl Program for Preview {
    type Msg = Msg;

    fn view(&self) -> El<Msg> {
        let screen = if !self.unlocked {
            self.unlock_screen()
        } else {
            let body = match self.view {
                "vault" => self.vault(),
                "security" => self.checkup(),
                "settings" => self.settings(),
                _ => self.other_view(),
            };
            el("main")
                .class("app-shell")
                .child(self.sidebar())
                .child(body)
        };
        el("body").child(
            el("div")
                .id("app")
                .child(self.chrome())
                .child(screen.key(if self.unlocked { "shell" } else { "unlock" }))
                .children((self.unlocked && self.refreshing).then(|| self.refresh_notice())),
        )
    }

    fn update(&mut self, msg: Msg, cx: &mut Context) {
        match msg {
            Msg::Password(value) => {
                self.password = value;
                self.error = None;
            }
            Msg::Unlock if self.password.is_empty() => {
                self.error = Some("Enter your master password.");
                cx.focus(PASSWORD_ID);
            }
            Msg::Unlock => {
                self.unlocked = true;
                self.password.wipe();
                self.error = None;
                self.view = "vault";
                cx.focus(SEARCH_ID);
            }
            Msg::Lock => {
                self.unlocked = false;
                self.flagged = false;
                self.refreshing = false;
                self.query.clear();
                self.selected = None;
                cx.focus(PASSWORD_ID);
            }
            Msg::Navigate(view) => self.view = view,
            Msg::Search(query) => self.query = query,
            Msg::ClearSearch => {
                self.query.clear();
                cx.focus(SEARCH_ID);
            }
            Msg::Select(i) => self.selected = Some(i.min(LOGINS.len() - 1)),
            Msg::Filter(flag) => self.flagged = flag,
            Msg::ToggleRefresh => self.refreshing = !self.refreshing,
            Msg::ToggleSort => self.sort_open = !self.sort_open,
            Msg::Sort(i) => {
                self.sort = i.min(SORT_MODES.len() - 1);
                self.sort_open = false;
            }
            Msg::ShowFlagged => {
                self.flagged = true;
                self.view = "vault";
            }
            Msg::OpenLogin(i) => {
                self.selected = Some(i.min(LOGINS.len() - 1));
                self.view = "vault";
            }
            Msg::ToggleClear => self.clear_open = !self.clear_open,
            Msg::ToggleDiagnostics => self.diagnostics_open = !self.diagnostics_open,
            Msg::CopyUsername(i) => cx.copy_text(LOGINS[i.min(LOGINS.len() - 1)].username),
            Msg::CopyPassword(i) => cx.copy_secret(
                &demo_password(&LOGINS[i.min(LOGINS.len() - 1)]),
                Some(CLEAR_COPIED_PASSWORD),
            ),
        }
    }
}

fn readable_copy(face: &FontFace, dir: &Path) -> FontFace {
    let sources = face
        .sources
        .iter()
        .filter_map(|source| {
            let name = source.url.rsplit('/').next()?;
            let stem = name
                .strip_suffix(".woff2")
                .or_else(|| name.strip_suffix(".woff"))?;
            Some(FontSource {
                url: dir
                    .join(format!("{stem}.ttf"))
                    .to_string_lossy()
                    .into_owned(),
                format: Some("truetype".into()),
            })
        })
        .collect();
    FontFace {
        family: face.family.clone(),
        sources,
    }
}

pub fn font_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("SESAME_FONTS") {
        return dir.into();
    }
    let cache = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".cache")))
        .unwrap_or_default();
    cache.join("lattice").join("fonts")
}

pub struct Loaded {
    pub sheet: Stylesheet,
    pub text: SystemText,
    pub warnings: Vec<String>,
}

pub fn load(checkout: &Path, fonts: &Path) -> Result<Loaded, String> {
    let mut css = String::new();
    for file in ["design/tokens.css", "src/app.css"] {
        let text = std::fs::read_to_string(checkout.join(file))
            .map_err(|e| format!("could not read {file}: {e}"))?;
        css.push_str(&text);
        css.push('\n');
    }
    css.push_str(crate::icons::SCOPED_RULE);
    css.push('\n');
    let sheet = Stylesheet::parse(&css);
    let faces: Vec<FontFace> = sheet
        .font_faces
        .iter()
        .map(|f| readable_copy(f, fonts))
        .collect();
    let mut text = SystemText::new();
    let mut warnings = text.load_font_faces(&faces, |source| std::fs::read(&source.url).ok());
    warnings.extend(sheet.warnings.iter().cloned());
    Ok(Loaded {
        sheet,
        text,
        warnings,
    })
}

pub fn stylist(sheet: Stylesheet, width: f32, height: f32, dark: bool) -> Stylist {
    let mut stylist = Stylist::new(MediaEnv {
        width,
        height,
        dark,
        ..MediaEnv::default()
    });
    stylist.add_stylesheet(sheet);
    stylist
}

pub fn start<M: TextMeasure>(runtime: &mut Runtime<Preview, M>) {
    let root = runtime.view().doc.root();
    if let Some(el) = runtime.view_mut().doc.element_mut(root) {
        el.tag = "html".into();
    }
    apply_theme(runtime);
}

pub fn apply_theme<M: TextMeasure>(runtime: &mut Runtime<Preview, M>) {
    let dark = runtime.program.dark;
    let view = runtime.view_mut();
    view.stylist.env.dark = dark;
    let root = view.doc.root();
    view.doc.set_attr(
        root,
        "data-theme",
        Some(if dark { "dark" } else { "light" }),
    );
}
