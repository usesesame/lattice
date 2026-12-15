#![allow(dead_code)]

use latticeui::css::sheet::{MediaEnv, Stylesheet};
use latticeui::layout::TextMeasure;
use latticeui::platform::{Key, KeyEvent};
use latticeui::secret::Secret;
use latticeui::style::cascade::Stylist;
use latticeui::svg::{Graphic, Paint, Shape, ViewBox};
use latticeui::text::SystemText;
use latticeui::ui::{Child, Context, El, Program, RowHeight, Runtime, el, memo, virtual_list};
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

#[derive(Clone)]
pub struct Login {
    title: String,
    title_lower: String,
    site: String,
    username: String,
    username_lower: String,
    initials: String,
    folder: Option<&'static str>,
    needs_work: bool,
    favourite: bool,
    used: u32,
    changed: u32,
    score: u8,
    rev: u64,
}

type Seed = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    Option<&'static str>,
    bool,
    bool,
);

const SEEDS: [Seed; 7] = [
    (
        "Northwind Mail",
        "mail.northwind.example",
        "alex@northwind.example",
        "NM",
        None,
        false,
        true,
    ),
    (
        "Contoso Bank",
        "contoso.example",
        "a.rivera",
        "CB",
        Some("Money"),
        false,
        false,
    ),
    (
        "Fabrikam Cloud",
        "fabrikam.example",
        "alex@fabrikam.example",
        "FC",
        Some("Work"),
        false,
        false,
    ),
    (
        "Tailspin Air",
        "tailspin.example",
        "ARIVERA42",
        "TA",
        None,
        true,
        false,
    ),
    (
        "Woodgrove Library",
        "woodgrove.example",
        "alex.rivera",
        "WL",
        None,
        false,
        false,
    ),
    (
        "Litware Forum",
        "forum.litware.example",
        "riverside",
        "LF",
        None,
        true,
        false,
    ),
    (
        "Adatum Energy",
        "adatum.example",
        "",
        "AE",
        Some("Home"),
        false,
        true,
    ),
];

const LONG_FIRST: [&str; 20] = [
    "Northwind",
    "Contoso",
    "Fabrikam",
    "Tailspin",
    "Woodgrove",
    "Litware",
    "Adatum",
    "Proseware",
    "Lucerne",
    "Wingtip",
    "Alpine",
    "Coho",
    "Fourth",
    "Humongous",
    "Margie",
    "Relecloud",
    "Trey",
    "Wide World",
    "Blue Yonder",
    "Graphic",
];
const LONG_SECOND: [&str; 20] = [
    "Mail",
    "Bank",
    "Cloud",
    "Air",
    "Library",
    "Forum",
    "Energy",
    "Travel",
    "Games",
    "Studio",
    "Health",
    "Market",
    "Press",
    "Hosting",
    "Insurance",
    "School",
    "Music",
    "Photos",
    "Shop",
    "Notes",
];
const FOLDERS: [&str; 3] = ["Money", "Work", "Home"];
pub const LONG_LIST: usize = 2000;

fn seeded() -> Vec<Rc<Login>> {
    SEEDS
        .iter()
        .enumerate()
        .map(
            |(i, (title, site, username, initials, folder, needs_work, favourite))| {
                Rc::new(Login {
                    title: title.to_string(),
                    title_lower: title.to_lowercase(),
                    site: site.to_string(),
                    username: username.to_string(),
                    username_lower: username.to_lowercase(),
                    initials: initials.to_string(),
                    folder: *folder,
                    needs_work: *needs_work,
                    favourite: *favourite,
                    used: ((i * 5 + 3) % 7) as u32,
                    changed: ((i * 3 + 1) % 7) as u32,
                    score: if *needs_work {
                        20 + i as u8
                    } else {
                        70 + i as u8
                    },
                    rev: 0,
                })
            },
        )
        .collect()
}

fn fictional_list(count: usize) -> Vec<Rc<Login>> {
    (0..count)
        .map(|i| {
            let first = LONG_FIRST[i % 20];
            let second = LONG_SECOND[(i / 20) % 20];
            let round = i / 400 + 1;
            let slug: String = first
                .chars()
                .chain(second.chars())
                .filter(|c| c.is_ascii_alphanumeric())
                .collect::<String>()
                .to_lowercase();
            let initials: String = [first, second]
                .iter()
                .filter_map(|w| w.chars().next())
                .collect();
            let title = format!("{first} {second} {round}");
            let title_lower = title.to_lowercase();
            let username = format!("user{i:04}");
            let username_lower = username.clone();
            Rc::new(Login {
                title,
                title_lower,
                site: format!("{slug}{round}.example"),
                username,
                username_lower,
                initials,
                folder: (i % 3 == 0).then_some(FOLDERS[i % 9 / 3]),
                needs_work: i % 11 == 0,
                favourite: i % 17 == 0,
                used: ((i * 7919) % 2003) as u32,
                changed: ((i * 104729) % 2011) as u32,
                score: ((i * 37) % 100) as u8,
                rev: 0,
            })
        })
        .collect()
}

fn long_list() -> Vec<Rc<Login>> {
    fictional_list(LONG_LIST)
}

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
            ("activity", "Activity"),
            ("history", "History"),
            ("trash", "Trash"),
        ],
    ),
    ("", &[("settings", "Settings")]),
];

const NAV_ICONS: [(&str, &str); 9] = [
    ("vault", "vault"),
    ("authenticator", "shield"),
    ("security", "shield-alert"),
    ("tools", "key"),
    ("backups", "archive"),
    ("activity", "eye"),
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

fn window_glyph(kind: &str) -> El<Msg> {
    let view = ViewBox::new(0.0, 0.0, 10.0, 10.0).ok();
    let graphic = view.and_then(|v| {
        let g = Graphic::new(v);
        match kind {
            "minimize" => g.path("M2 5h6").ok(),
            "maximize" => g
                .with(Shape::rect(2.2, 2.2, 5.6, 5.6, Some(0.4), None).ok()?)
                .ok(),
            _ => g.path("M2.2 2.2 7.8 7.8M7.8 2.2 2.2 7.8").ok(),
        }
    });
    let mut svg = el("svg")
        .attr("viewBox", "0 0 10 10")
        .attr("aria-hidden", "true")
        .attr("focusable", "false");
    if let Some(graphic) = graphic {
        svg = svg.graphic(Arc::new(graphic));
    }
    svg
}

fn brand_mark(class: &str) -> El<Msg> {
    let gold = Paint::Color(latticeui::style::value::Rgba::from_u8(
        0xf1, 0xc7, 0x58, 255,
    ));
    let ink = Paint::Color(latticeui::style::value::Rgba::from_u8(
        0x29, 0x40, 0x33, 255,
    ));
    let shine = Paint::Color(latticeui::style::value::Rgba::from_u8(
        0xf8, 0xdc, 0x91, 230,
    ));
    let graphic = ViewBox::new(0.0, 0.0, 512.0, 512.0).ok().and_then(|v| {
        Graphic::new(v)
            .with(
                Shape::rect(42.0, 42.0, 428.0, 428.0, Some(126.0), None)
                    .ok()?
                    .fill(gold),
            )
            .ok()?
            .with(Shape::circle(256.0, 207.0, 58.0).ok()?.fill(ink))
            .ok()?
            .with(
                Shape::path("M226 247h60l27 126a22 22 0 0 1-22 27h-70a22 22 0 0 1-22-27l27-126Z")
                    .ok()?
                    .fill(ink),
            )
            .ok()?
            .with(
                Shape::path("M118 138c-18 32-27 67-28 105")
                    .ok()?
                    .fill(Paint::None)
                    .stroke(shine),
            )
            .ok()
    });
    let mut svg = el("svg")
        .class(class)
        .attr("viewBox", "0 0 512 512")
        .attr("width", "512")
        .attr("height", "512")
        .attr("stroke-width", "16")
        .attr("stroke-linecap", "round")
        .attr("aria-hidden", "true");
    if let Some(graphic) = graphic {
        svg = svg.graphic(Arc::new(graphic));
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
    Back,
    CopyUsername(usize),
    CopyPassword(usize),
    ToggleSort,
    Sort(usize),
    ToggleFavourite(usize),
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
    s.push_str(&login.initials);
    s.push_str("-correct-horse-42");
    s
}

fn build_entry_row(login: &Login, i: usize, selected: bool) -> El<Msg> {
    let mut small = el("small").child(
        el("span")
            .class("entry-subtitle")
            .child(el("bdi").text(login.site.as_str())),
    );
    if let Some(folder) = login.folder {
        small = small.child(
            el("span")
                .class("entry-folder")
                .child(el("bdi").text(folder)),
        );
    }
    let mut main = el("button")
        .attr("type", "button")
        .key("main")
        .class("entry-row-main")
        .attr_if("aria-current", "true", selected)
        .on_click(Msg::Select(i))
        .child(
            el("span").class("entry-avatar").child(
                el("span")
                    .class("website-icon-content")
                    .text(login.initials.as_str()),
            ),
        )
        .child(
            el("span")
                .class("entry-title")
                .child(el("strong").child(el("bdi").text(login.title.as_str())))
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
                        .attr("aria-hidden", "true")
                        .text("Needs attention"),
                ),
        );
    }
    let favourite = if login.favourite {
        format!("Remove {} from favourites", login.title)
    } else {
        format!("Add {} to favourites", login.title)
    };
    el("div")
        .key(&login.title)
        .class("entry-row")
        .class_if("selected", selected)
        .attr("role", "listitem")
        .child(
            el("input")
                .class("entry-select-box")
                .attr("type", "checkbox")
                .attr("disabled", "")
                .attr("aria-label", &format!("Select {}", login.title)),
        )
        .child(main)
        .child(
            el("button")
                .attr("type", "button")
                .key("favourite")
                .class("entry-favourite")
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
                    16,
                    1.8,
                )),
        )
}

pub struct Preview {
    unlocked: bool,
    password: Secret,
    error: Option<&'static str>,
    view: &'static str,
    query: String,
    selected: Option<usize>,
    detail: bool,
    sort: usize,
    sort_open: bool,
    flagged: bool,
    clear_open: bool,
    diagnostics_open: bool,
    logins: Rc<Vec<Rc<Login>>>,
    shown_cache: Rc<Vec<usize>>,
    positions: Rc<Vec<usize>>,
    findings_count: usize,
    pub dark: bool,
    pub wide: bool,
}

fn on_enter(msg: Msg) -> impl Fn(&KeyEvent) -> Option<Msg> + 'static {
    move |event| (event.key == Key::Enter && event.pressed).then(|| msg.clone())
}

fn on_escape(msg: Msg) -> impl Fn(&KeyEvent) -> Option<Msg> + 'static {
    move |event| (event.key == Key::Escape && event.pressed).then(|| msg.clone())
}

impl Preview {
    pub fn new(dark: bool) -> Preview {
        Preview::with_logins(dark, false)
    }

    pub fn with_logins(dark: bool, long: bool) -> Preview {
        let logins = if long { long_list() } else { seeded() };
        let findings_count = logins.iter().filter(|l| l.needs_work).count();
        let mut p = Preview {
            unlocked: false,
            password: Secret::new(),
            error: None,
            view: "vault",
            query: String::new(),
            selected: None,
            detail: false,
            sort: 0,
            sort_open: false,
            flagged: false,
            clear_open: false,
            diagnostics_open: false,
            logins: Rc::new(logins),
            shown_cache: Rc::default(),
            positions: Rc::default(),
            findings_count,
            dark,
            wide: true,
        };
        p.refresh_shown();
        p
    }

    pub fn with_count(dark: bool, wide: bool, count: usize) -> Preview {
        let logins = fictional_list(count);
        let findings_count = logins.iter().filter(|l| l.needs_work).count();
        let mut p = Preview {
            unlocked: true,
            password: Secret::new(),
            error: None,
            view: "vault",
            query: String::new(),
            selected: None,
            detail: false,
            sort: 0,
            sort_open: false,
            flagged: false,
            clear_open: false,
            diagnostics_open: false,
            logins: Rc::new(logins),
            shown_cache: Rc::default(),
            positions: Rc::default(),
            findings_count,
            dark,
            wide,
        };
        p.refresh_shown();
        if let Some(first) = p.shown_cache.first().copied() {
            p.selected = Some(first);
            p.detail = true;
        }
        p
    }

    pub fn entry_count(&self) -> usize {
        self.logins.len()
    }

    pub fn selected_index(&self) -> Option<usize> {
        self.selected
    }

    pub fn selected_title(&self) -> Option<&str> {
        self.selected
            .and_then(|i| self.logins.get(i))
            .map(|l| l.title.as_str())
    }

    pub fn entry_title(&self, index: usize) -> Option<&str> {
        self.logins.get(index).map(|l| l.title.as_str())
    }

    pub fn detail_open(&self) -> bool {
        self.detail
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn shown_indices(&self) -> &[usize] {
        &self.shown_cache
    }

    pub fn shown_count(&self) -> usize {
        self.shown_cache.len()
    }

    pub fn scene(dark: bool, wide: bool, name: &str) -> Preview {
        let mut p = Preview::with_logins(dark, name.starts_with("long"));
        p.unlocked = true;
        p.wide = wide;
        match name {
            "detail" | "long-detail" => {
                p.selected = Some(1);
                p.detail = true;
            }
            "search" => p.query = "co".into(),
            "empty" => p.query = "zzz".into(),
            "sort" => p.sort = 2,
            "sort-open" => p.sort_open = true,
            _ => {}
        }
        p.refresh_shown();
        p
    }

    fn refresh_shown(&mut self) {
        let shown = self.shown();
        let mut positions = vec![usize::MAX; self.logins.len()];
        for (index, &key) in shown.iter().enumerate() {
            positions[key] = index;
        }
        self.shown_cache = Rc::new(shown);
        self.positions = Rc::new(positions);
    }

    fn shown(&self) -> Vec<usize> {
        let q = self.query.trim().to_lowercase();
        let mut shown: Vec<usize> = (0..self.logins.len())
            .filter(|i| !self.flagged || self.logins[*i].needs_work)
            .filter(|i| {
                let l = &self.logins[*i];
                q.is_empty()
                    || l.title_lower.contains(&q)
                    || l.site.contains(&q)
                    || l.username_lower.contains(&q)
            })
            .collect();
        let by_title = |a: &usize, b: &usize| {
            self.logins[*a]
                .title_lower
                .cmp(&self.logins[*b].title_lower)
        };
        match self.sort {
            1 => shown.sort_by(|a, b| {
                self.logins[*b]
                    .used
                    .cmp(&self.logins[*a].used)
                    .then_with(|| by_title(a, b))
            }),
            2 => shown.sort_by(|a, b| {
                self.logins[*b]
                    .changed
                    .cmp(&self.logins[*a].changed)
                    .then_with(|| by_title(a, b))
            }),
            3 => shown.sort_by(|a, b| {
                self.logins[*a]
                    .score
                    .cmp(&self.logins[*b].score)
                    .then_with(|| by_title(a, b))
            }),
            _ => shown.sort_by(by_title),
        }
        shown
    }

    fn findings(&self) -> usize {
        self.findings_count
    }

    fn chrome(&self) -> El<Msg> {
        el("header")
            .class("app-chrome")
            .child(
                el("div")
                    .class("chrome-brand")
                    .child(brand_mark("chrome-mark"))
                    .child(el("span").text("Sesame"))
                    .child(el("span").class("chrome-separator").text("/"))
                    .child(el("span").class("chrome-context").text("Preview mode")),
            )
            .child(el("div").class("chrome-drag-space"))
            .child(
                el("div")
                    .class("window-controls")
                    .attr("role", "group")
                    .attr("aria-label", "Window controls")
                    .child(
                        el("button")
                            .attr("type", "button")
                            .class("window-control")
                            .attr("aria-label", "Minimize")
                            .child(window_glyph("minimize")),
                    )
                    .child(
                        el("button")
                            .attr("type", "button")
                            .class("window-control")
                            .attr("aria-label", "Maximize or restore")
                            .child(window_glyph("maximize")),
                    )
                    .child(
                        el("button")
                            .attr("type", "button")
                            .class("window-control close")
                            .attr("aria-label", "Close Sesame")
                            .attr("title", "Close Sesame")
                            .child(window_glyph("close")),
                    ),
            )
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
                            .attr("title", label)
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
                        el("button")
                            .attr("type", "button")
                            .class("lock-button")
                            .attr("aria-label", "Lock vault")
                            .attr("title", "Lock vault")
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
                                    .child(el("p").text("Auto-lock after 5 min")),
                            )
                            .child(
                                el("p")
                                    .class("sidebar-build")
                                    .attr("aria-label", "Sesame desktop version 0.7.1")
                                    .child(el("span").text("Sesame desktop"))
                                    .child(el("span").text("v0.7.1")),
                            ),
                    ),
            )
    }

    fn entry_row(login: Rc<Login>, i: usize, selected: bool) -> Child<Msg> {
        let dep = (i, selected, login.rev);
        let key = login.title.clone();
        memo(key, dep, move || build_entry_row(&login, i, selected))
    }

    fn login_card(&self) -> Vec<El<Msg>> {
        let Some(i) = self.selected else {
            return vec![
                el("div")
                    .class("select-entry state-panel")
                    .child(brand_mark("empty-brand size-lg"))
                    .child(el("h2").text("Select an item"))
                    .child(el("p").text("Its details will appear here.")),
            ];
        };
        let login = &self.logins[i];
        let mut meta = el("div").class("login-meta").child(
            el("a")
                .attr("href", &format!("https://{}", login.site))
                .attr("target", "_blank")
                .attr("rel", "noreferrer noopener")
                .child(el("bdi").text(login.site.as_str())),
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
                        .child(icon("folder", 12, 1.8))
                        .child(el("bdi").text(folder)),
                );
        }
        if login.needs_work {
            meta = meta.child(
                el("span")
                    .class("issue-chip")
                    .child(icon("alert", 11, 1.8))
                    .text("weak password"),
            );
        }
        let favourite = login.favourite;
        let title_row = el("div")
            .class("login-title-row")
            .child(
                el("div").class("entry-avatar large-entry").child(
                    el("span")
                        .class("website-icon-content")
                        .text(login.initials.as_str()),
                ),
            )
            .child(
                el("div")
                    .child(el("h2").child(el("bdi").text(login.title.as_str())))
                    .child(meta),
            )
            .child(
                el("div")
                    .class("login-title-actions")
                    .child(
                        el("button")
                            .attr("type", "button")
                            .class("card-favourite")
                            .class_if("active", favourite)
                            .attr(
                                "aria-label",
                                if favourite {
                                    "Remove from favourites"
                                } else {
                                    "Add to favourites"
                                },
                            )
                            .attr(
                                "title",
                                if favourite {
                                    "Remove from favourites"
                                } else {
                                    "Add to favourites"
                                },
                            )
                            .attr("aria-pressed", if favourite { "true" } else { "false" })
                            .on_click(Msg::ToggleFavourite(i))
                            .child(icon(
                                if favourite { "star-filled" } else { "star" },
                                17,
                                1.8,
                            )),
                    )
                    .child(
                        el("button")
                            .class("more-button")
                            .attr("aria-label", "Edit login")
                            .attr("title", "Edit login")
                            .child(icon("pencil", 17, 1.8)),
                    ),
            );
        let username = if login.username.is_empty() {
            "No username saved"
        } else {
            login.username.as_str()
        };
        let has_username = !login.username.is_empty();
        let credentials = el("section")
            .class("credentials-panel")
            .attr("aria-label", "Login details")
            .child(
                el("div")
                    .key("username")
                    .class("credential-row")
                    .child(
                        el("div")
                            .class("credential-label")
                            .child(icon("user", 16, 1.8))
                            .child(el("span").text("Username")),
                    )
                    .child(el("code").child(el("bdi").text(username)))
                    .child(
                        el("button")
                            .attr("type", "button")
                            .class("credential-button")
                            .attr("aria-label", "Copy username")
                            .attr("title", "Copy username")
                            .attr_if("disabled", "", !has_username)
                            .on_click(Msg::CopyUsername(i))
                            .child(icon("copy", 15, 1.8)),
                    ),
            )
            .child(
                el("div")
                    .key("password")
                    .class("credential-row")
                    .child(
                        el("div")
                            .class("credential-label")
                            .child(icon("key", 16, 1.8))
                            .child(el("span").text("Password")),
                    )
                    .child(el("code").class("concealed").text("••••••••••••••••"))
                    .child(
                        el("button")
                            .attr("type", "button")
                            .class("credential-button")
                            .attr("aria-label", "Show password")
                            .attr("title", "Show password")
                            .attr("aria-pressed", "false")
                            .child(icon("eye", 16, 1.8)),
                    )
                    .child(
                        el("button")
                            .attr("type", "button")
                            .class("credential-button")
                            .attr("aria-label", "Copy password")
                            .attr("title", "Copy password")
                            .on_click(Msg::CopyPassword(i))
                            .child(icon("copy", 15, 1.8)),
                    )
                    .child(
                        el("button")
                            .attr("type", "button")
                            .class("credential-button")
                            .attr("aria-label", "Check this password for known breaches")
                            .attr("title", "Check for breaches")
                            .attr("aria-expanded", "false")
                            .child(icon("shield-alert", 15, 1.8)),
                    ),
            );
        let actions = el("div")
            .class("login-actions")
            .child(
                el("button")
                    .class("site-action")
                    .child(icon("globe", 17, 1.8))
                    .child(el("span").text("Open site")),
            )
            .child(
                el("button")
                    .class("site-action")
                    .child(icon("keyboard", 17, 1.8))
                    .child(el("span").text("Auto-type")),
            )
            .child(
                el("button")
                    .class("no-totp")
                    .child(icon("key", 15, 1.8))
                    .text(" Add 2FA"),
            );
        let recovery = el("section")
            .class("details-section")
            .child(
                el("div")
                    .class("section-heading")
                    .child(el("h3").text("Recovery details"))
                    .child(el("button").class("text-button").text("Edit")),
            )
            .child(
                el("div")
                    .class("recovery-empty")
                    .child(
                        el("span")
                            .class("recovery-icon")
                            .child(icon("file-key", 16, 1.8)),
                    )
                    .child(
                        el("div")
                            .child(el("strong").text("Recovery not reviewed"))
                            .child(el("p").text(
                            "Save an option if this site provides one, or mark that it does not.",
                        )),
                    )
                    .child(
                        el("div")
                            .class("recovery-empty-actions")
                            .child(el("button").class("text-button").text("Add recovery info"))
                            .child(
                                el("button")
                                    .class("text-button muted")
                                    .text("No recovery options"),
                            ),
                    ),
            );
        let notes = el("section")
            .class("details-section")
            .child(
                el("div")
                    .class("section-heading")
                    .child(el("h3").text("Notes")),
            )
            .child(
                el("p")
                    .class("item-notes")
                    .attr("dir", "auto")
                    .text("No notes saved for this account."),
            );
        let activity = el("section")
            .class("details-section item-activity")
            .child(
                el("div")
                    .class("section-heading")
                    .child(el("h3").text("Recent activity")),
            )
            .child(
                el("p")
                    .class("item-notes")
                    .text("Sesame has not released this login since the activity record began."),
            );
        vec![
            title_row.key(format!("title-{i}")),
            credentials.key("credentials"),
            actions.key("actions"),
            recovery.key("recovery"),
            notes.key("notes"),
            activity.key("activity"),
        ]
    }

    fn vault(&self) -> El<Msg> {
        let shown = &self.shown_cache;
        let count = match shown.len() {
            1 => "1 item".to_string(),
            n => format!("{n} items"),
        };
        let findings = self.findings();
        let mut search = el("label")
            .class("search-box")
            .child(icon("search", 15, 1.8))
            .child(
                el("input")
                    .id(SEARCH_ID)
                    .attr("value", &self.query)
                    .attr("placeholder", "Search every item…")
                    .attr("aria-label", "Search every saved item")
                    .attr("aria-keyshortcuts", "Control+K Meta+K /")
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
                .key("empty")
                .class("empty-vault state-panel")
                .child(icon("search", 24, 1.8))
                .child(el("h3").text("No matching items"))
                .child(el("p").text("Try another search, category, or collection."))
                .child(
                    el("button")
                        .class("secondary-button")
                        .on_click(Msg::ClearSearch)
                        .text("Show everything"),
                )
        } else {
            let logins = self.logins.clone();
            let selected = self.selected;
            let indices = shown.clone();
            let keys = indices.clone();
            let positions = self.positions.clone();
            virtual_list(indices.len(), RowHeight::Fixed(58.0), move |index| {
                let i = indices[index];
                Self::entry_row(logins[i].clone(), i, selected == Some(i))
            })
            .list_keys(move |i| keys[i], move |key| positions.get(key).copied())
            .key("list")
            .class("entry-list")
            .attr("aria-label", "Saved items")
        };
        let pane = if self.detail { "detail" } else { "list" };
        let mut layout = el("div").class(&format!("vault-layout pane-{pane}"));
        if self.wide {
            layout = layout.style("grid-template-columns: 340px auto minmax(0, 1fr)");
        }
        el("section")
            .class("workspace vault-workspace")
            .attr("aria-labelledby", "workspace-heading")
            .child(
                el("h1")
                    .id("workspace-heading")
                    .class("sr-only")
                    .text("Vault"),
            )
            .child(
                el("p")
                    .class("sr-only")
                    .attr("role", "status")
                    .attr("aria-live", "polite")
                    .attr("aria-atomic", "true")
                    .text("Current section: Vault"),
            )
            .child(
                el("header")
                    .class("vault-view-header")
                    .child(el("div").child(el("h2").text("Vault")))
                    .child(
                        el("button")
                            .attr("type", "button")
                            .class("security-summary-button")
                            .on_click(Msg::ShowFlagged)
                            .child(icon("shield-alert", 15, 1.8))
                            .text(if findings == 1 {
                                "1 finding".to_string()
                            } else {
                                format!("{findings} findings")
                            }),
                    ),
            )
            .child(
                layout
                    .child(
                        el("section")
                            .class("entry-list-panel")
                            .attr("aria-label", "Saved items")
                            .child(
                                el("div")
                                    .class("panel-heading")
                                    .child(
                                        el("div")
                                            .child(el("h2").child(el("bdi").text("All items")))
                                            .child(el("p").text(count)),
                                    )
                                    .child(
                                        el("div")
                                            .class("panel-heading-actions")
                                            .child(
                                                el("button")
                                                    .attr("type", "button")
                                                    .class("select-logins-button")
                                                    .text("Select"),
                                            )
                                            .child(
                                                el("div").class("add-item-menu").child(
                                                    el("button")
                                                        .attr("type", "button")
                                                        .class("add-login-button")
                                                        .attr("aria-haspopup", "menu")
                                                        .attr("aria-expanded", "false")
                                                        .attr("aria-controls", "add-item-options")
                                                        .child(icon("plus", 15, 2.2))
                                                        .child(el("span").text("Add")),
                                                ),
                                            ),
                                    ),
                            )
                            .child(search)
                            .child(self.list_tools())
                            .child(list),
                    )
                    .child(
                        el("div")
                            .class("panel-resizer")
                            .attr("role", "separator")
                            .attr("aria-orientation", "vertical")
                            .attr("aria-label", "Resize the item list")
                            .attr("aria-valuenow", "340")
                            .attr("aria-valuemin", "300")
                            .attr("aria-valuemax", "460")
                            .attr("tabindex", "0"),
                    )
                    .child(
                        el("section")
                            .class("login-card-area")
                            .child(
                                el("button")
                                    .key("back")
                                    .attr("type", "button")
                                    .class("vault-back-button")
                                    .on_click(Msg::Back)
                                    .child(icon("chevron-left", 15, 1.8))
                                    .text(" Back to items"),
                            )
                            .children(self.login_card()),
                    ),
            )
    }

    fn list_tools(&self) -> El<Msg> {
        let filter = el("div").class("filter-menu").child(
            el("button")
                .attr("type", "button")
                .class("sort-select-trigger filter-trigger")
                .attr("aria-haspopup", "menu")
                .attr("aria-expanded", "false")
                .attr("aria-controls", "item-filter-options")
                .attr("aria-label", "Filter items, currently All items")
                .child(icon("folder", 14, 1.8))
                .child(el("span").text("Filter"))
                .child(chevron_down()),
        );
        let mut control = el("div")
            .class("sort-control")
            .child(
                el("span")
                    .id("sort-control-label")
                    .class("sr-only")
                    .text("Sort items"),
            )
            .child(
                el("button")
                    .attr("type", "button")
                    .class("sort-select-trigger")
                    .attr("aria-haspopup", "listbox")
                    .attr("aria-labelledby", "sort-control-label")
                    .attr("aria-controls", "sort-control-options")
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
                    .id("sort-control-options")
                    .class("sort-menu")
                    .attr("role", "listbox")
                    .attr("aria-labelledby", "sort-control-label")
                    .children(SORT_MODES.iter().enumerate().map(|(i, label)| {
                        el("button")
                            .attr("type", "button")
                            .class_if("selected", i == self.sort)
                            .attr("role", "option")
                            .attr(
                                "aria-selected",
                                if i == self.sort { "true" } else { "false" },
                            )
                            .attr("tabindex", "-1")
                            .on_click(Msg::Sort(i))
                            .text(*label)
                    })),
            );
        }
        el("div")
            .class("vault-list-tools")
            .child(filter)
            .child(control)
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
        let login = entry.login.map(|i| &self.logins[i]);
        let mut button = el("button")
            .attr("type", "button")
            .class("checkup-login")
            .attr_if("disabled", "", login.is_none());
        if let Some(i) = entry.login {
            button = button.on_click(Msg::OpenLogin(i));
        }
        el("li")
            .key(login.map_or("deleted", |l| l.title.as_str()))
            .child(
                button
                    .child(
                        el("span").class("entry-avatar checkup-login-avatar").child(
                            el("span")
                                .class("website-icon-content")
                                .text(login.map_or("?", |l| l.initials.as_str())),
                        ),
                    )
                    .child(
                        el("span")
                            .class("checkup-login-text")
                            .child(
                                el("strong")
                                    .text(login.map_or("Deleted login", |l| l.title.as_str())),
                            )
                            .child(
                                el("small").text(
                                    login
                                        .map(|l| l.site.as_str())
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
        let weak = self.logins.iter().filter(|l| l.needs_work).count();
        let good = self.logins.len() - weak;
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
                                .child(
                                    el("strong").text(format!("{good} of {}", self.logins.len())),
                                )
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
                .child(screen.key(if self.unlocked { "shell" } else { "unlock" })),
        )
    }

    fn resized(&mut self, width: f32, _height: f32) -> bool {
        let wide = width > 960.0;
        let changed = wide != self.wide;
        self.wide = wide;
        changed
    }

    fn update(&mut self, msg: Msg, cx: &mut Context<Self::Msg>) {
        let last = self.logins.len().saturating_sub(1);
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
                self.query.clear();
                self.selected = None;
                self.detail = false;
                self.refresh_shown();
                cx.focus(PASSWORD_ID);
            }
            Msg::Navigate(view) => self.view = view,
            Msg::Search(query) => {
                self.query = query;
                self.refresh_shown();
            }
            Msg::ClearSearch => {
                self.query.clear();
                self.refresh_shown();
                cx.focus(SEARCH_ID);
            }
            Msg::Select(i) => {
                self.selected = Some(i.min(last));
                self.detail = true;
            }
            Msg::Back => self.detail = false,
            Msg::ToggleSort => self.sort_open = !self.sort_open,
            Msg::Sort(i) => {
                self.sort = i.min(SORT_MODES.len() - 1);
                self.sort_open = false;
                self.refresh_shown();
            }
            Msg::ToggleFavourite(i) => {
                if let Some(slot) = Rc::make_mut(&mut self.logins).get_mut(i) {
                    let login = Rc::make_mut(slot);
                    login.favourite = !login.favourite;
                    login.rev += 1;
                }
            }
            Msg::ShowFlagged => {
                self.flagged = true;
                self.view = "vault";
                self.refresh_shown();
            }
            Msg::OpenLogin(i) => {
                self.selected = Some(i.min(last));
                self.detail = true;
                self.view = "vault";
            }
            Msg::ToggleClear => self.clear_open = !self.clear_open,
            Msg::ToggleDiagnostics => self.diagnostics_open = !self.diagnostics_open,
            Msg::CopyUsername(i) => cx.copy_text(&self.logins[i.min(last)].username),
            Msg::CopyPassword(i) => cx.copy_secret(
                &demo_password(&self.logins[i.min(last)]),
                Some(CLEAR_COPIED_PASSWORD),
            ),
        }
    }
}

fn fetch_font(design: &Path, url: &str) -> Option<Vec<u8>> {
    use std::io::Read;
    let relative = url.strip_prefix("./").unwrap_or(url);
    let safe = !relative.is_empty()
        && !relative.contains(':')
        && !relative.starts_with('/')
        && relative
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..");
    if !safe {
        return None;
    }
    let root = design.canonicalize().ok()?;
    let path = root.join(relative).canonicalize().ok()?;
    if !path.starts_with(&root) {
        return None;
    }
    let file = std::fs::File::open(path).ok()?;
    let mut data = Vec::new();
    file.take(latticeui::text::MAX_FONT_BYTES as u64 + 1)
        .read_to_end(&mut data)
        .ok()?;
    Some(data)
}

pub struct Loaded {
    pub sheet: Stylesheet,
    pub text: SystemText,
    pub font_warnings: Vec<String>,
    pub warnings: Vec<String>,
}

pub fn load(checkout: &Path) -> Result<Loaded, String> {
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
    let design = checkout.join("design");
    let mut text = SystemText::new();
    let font_warnings =
        text.load_font_faces(&sheet.font_faces, |source| fetch_font(&design, &source.url));
    let mut warnings = font_warnings.clone();
    warnings.extend(sheet.warnings.iter().cloned());
    Ok(Loaded {
        sheet,
        text,
        font_warnings,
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

#[cfg(test)]
mod tests {
    use super::fetch_font;

    #[test]
    fn fonts_load_only_from_inside_the_design_folder() {
        struct Scratch(std::path::PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let scratch =
            Scratch(std::env::temp_dir().join(format!("lattice-fetch-{}", std::process::id())));
        let base = &scratch.0;
        let design = base.join("design");
        std::fs::create_dir_all(design.join("fonts")).unwrap();
        std::fs::write(design.join("fonts/inside.woff2"), b"inside").unwrap();
        std::fs::write(base.join("outside.woff2"), b"outside").unwrap();
        std::os::unix::fs::symlink(base.join("outside.woff2"), design.join("fonts/link.woff2"))
            .unwrap();
        assert_eq!(
            fetch_font(&design, "./fonts/inside.woff2").as_deref(),
            Some(&b"inside"[..])
        );
        assert_eq!(fetch_font(&design, "./fonts/link.woff2"), None);
        assert_eq!(fetch_font(&design, "../outside.woff2"), None);
        assert_eq!(fetch_font(&design, "/etc/hostname"), None);
    }
}
