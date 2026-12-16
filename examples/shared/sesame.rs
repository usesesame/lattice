#![allow(dead_code)]

use latticeui::css::sheet::{MediaEnv, Stylesheet};
use latticeui::layout::TextMeasure;
use latticeui::platform::{Event, Key, KeyEvent, Reply};
use latticeui::secret::Secret;
use latticeui::style::cascade::Stylist;
use latticeui::svg::{Graphic, Paint, Shape, ViewBox};
use latticeui::text::SystemText;
use latticeui::ui::{Child, Context, El, Program, RowHeight, Runtime, el, memo, virtual_list};
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

mod account_menu;
mod opening;
use account_menu::{AccountMenu, Command};
use latticeui::{ui::Anchor, view::ContextRequest};
pub mod selection;
use selection::marker;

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

const SEEDS: [Seed; 14] = [
    (
        "Figma",
        "figma.com",
        "alex@studio.test",
        "F",
        Some("Work"),
        false,
        true,
    ),
    (
        "Google",
        "google.com",
        "alex@home.test",
        "G",
        Some("Personal"),
        false,
        true,
    ),
    (
        "Harbor Bank",
        "harbor.example",
        "alex@home.test",
        "HB",
        Some("Personal"),
        false,
        false,
    ),
    (
        "Spotify",
        "spotify.com",
        "alex@home.test",
        "S",
        Some("Personal"),
        false,
        false,
    ),
    (
        "GitHub",
        "github.com",
        "alex-example",
        "GH",
        Some("Personal"),
        false,
        true,
    ),
    (
        "Google",
        "google.com",
        "alex@studio.test",
        "G",
        Some("Work"),
        false,
        false,
    ),
    (
        "Willow Office",
        "",
        "alex@studio.test",
        "WO",
        Some("Work"),
        false,
        false,
    ),
    (
        "Slack",
        "slack.com",
        "alex@home.test",
        "S",
        Some("Personal"),
        true,
        false,
    ),
    (
        "Figma",
        "figma.com",
        "alex@home.test",
        "F",
        Some("Personal"),
        false,
        false,
    ),
    (
        "GitHub",
        "github.com",
        "alex-studio",
        "GH",
        Some("Work"),
        false,
        false,
    ),
    (
        "Linden Library",
        "linden.example",
        "alex-reader",
        "LL",
        Some("Personal"),
        false,
        false,
    ),
    (
        "Orbit Travel",
        "orbit.example",
        "alex@home.test",
        "OT",
        Some("Personal"),
        false,
        false,
    ),
    (
        "Slack",
        "slack.com",
        "alex@studio.test",
        "S",
        Some("Work"),
        true,
        false,
    ),
    (
        "Studio Wiki",
        "wiki.example",
        "alex@studio.test",
        "SW",
        Some("Work"),
        false,
        false,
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
        .class("menu-chevron")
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
    let color = |r, g, b| Paint::Color(latticeui::style::value::Rgba::from_u8(r, g, b, 255));
    let graphic=ViewBox::new(0.,0.,512.,512.).ok().and_then(|v|{
        Graphic::new(v).with(Shape::rect(42.,42.,428.,428.,Some(120.),None).ok()?.fill(color(0xeb,0xbf,0x54))).ok()?
            .with(Shape::path("M256 119C302 119 339 156 339 202C339 233 322 260 296 274L327 367C330 378 323 387 312 387H200C189 387 182 378 185 367L216 274C190 260 173 233 173 202C173 156 210 119 256 119Z").ok()?.fill(color(0x23,0x37,0x2a))).ok()?
            .with(Shape::path("M296 274L327 367C330 378 323 387 312 387H200C195 387 191 385 188 382Z").ok()?.fill(color(0x39,0x56,0x42))).ok()?
            .with(Shape::path("M216 274L296 274L188 382Q182 376 185 367Z").ok()?.fill(color(0x2e,0x47,0x35))).ok()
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
    FocusSearch,
    Move(Option<usize>, Key),
    Grid(bool),
    Collection(Collection),
    Context(usize, ContextRequest),
    Account(u64, Command),
    ToggleFilter,
    MenuFocus(bool, usize),
    Dismiss,
    ClearFilters,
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
    DataTab(bool),
    Theme(bool),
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Collection {
    All,
    Favourites,
    Folder(&'static str),
}

impl Collection {
    fn label(self) -> &'static str {
        match self {
            Self::All => "All items",
            Self::Favourites => "Favourites",
            Self::Folder(name) => name,
        }
    }

    fn includes(self, login: &Login) -> bool {
        match self {
            Self::All => true,
            Self::Favourites => login.favourite,
            Self::Folder(name) => login.folder == Some(name),
        }
    }
}

fn vault_text(value: &str) -> String {
    value.replace(|c| matches!(c,'\u{61c}'|'\u{200e}'|'\u{200f}'|'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'),"?")
}

fn plain(event: &KeyEvent) -> bool {
    event.pressed && event.modifiers == Default::default()
}

fn build_entry_row(login: &Login, i: usize, selected: bool) -> El<Msg> {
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
    if let Some(folder) = login.folder {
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
        .attr_if("aria-current", "true", selected)
        .on_click(Msg::Select(i))
        .on_key(move |event| {
            (plain(event)
                && matches!(
                    event.key,
                    Key::Up | Key::Down | Key::Left | Key::Right | Key::Home | Key::End
                ))
            .then(|| Msg::Move(Some(i), event.key.clone()))
        })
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
        .class_if("selected", selected)
        .attr("role", "listitem")
        .child(
            el("input")
                .class("entry-select-box")
                .attr("type", "checkbox")
                .attr("disabled", "")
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

pub struct Preview {
    account_menu: Option<AccountMenu>,
    menu_serial: u64,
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
    grid_preferred: bool,
    pinned_list: bool,
    folders: [&'static str; 2],
    collection: Collection,
    filter_open: bool,
    revision: u64,
    pointer_action: bool,
    markers_dirty: bool,
    segment_positions: [Option<String>; 2],
    clear_open: bool,
    diagnostics_open: bool,
    data_tab: bool,
    logins: Rc<Vec<Rc<Login>>>,
    shown_cache: Rc<Vec<usize>>,
    positions: Rc<Vec<usize>>,
    findings_count: usize,
    pub dark: bool,
    pub wide: bool,
}

fn settings_tab_id(data: bool) -> &'static str {
    if data {
        "settings-tab-data"
    } else {
        "settings-tab-general"
    }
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
        Self::from_logins(
            dark,
            logins,
            if long {
                ["Money", "Work"]
            } else {
                ["Personal", "Work"]
            },
        )
    }

    fn from_logins(dark: bool, logins: Vec<Rc<Login>>, folders: [&'static str; 2]) -> Self {
        let findings_count = logins.iter().filter(|l| l.needs_work).count();
        let mut p = Preview {
            account_menu: None,
            menu_serial: 0,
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
            grid_preferred: true,
            pinned_list: false,
            folders,
            collection: Collection::All,
            filter_open: false,
            revision: 0,
            pointer_action: false,
            markers_dirty: true,
            segment_positions: Default::default(),
            clear_open: false,
            diagnostics_open: false,
            data_tab: false,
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

    pub fn overview(dark: bool, wide: bool, count: usize) -> Self {
        let mut p = Self::from_logins(dark, fictional_list(count), ["Money", "Work"]);
        p.wide = wide;
        p.unlocked = true;
        p
    }

    pub fn with_count(dark: bool, wide: bool, count: usize) -> Self {
        let mut p = Self::overview(dark, wide, count);
        p.grid_preferred = false;
        p.pinned_list = true;
        p.refresh_shown();
        p.selected = p.shown_cache.first().copied();
        p.detail = p.selected.is_some();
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
        let mut p = if name.starts_with("long") {
            Self::overview(dark, wide, LONG_LIST)
        } else {
            Self::new(dark)
        };
        p.unlocked = true;
        p.wide = wide;
        match name {
            "locked" => p.unlocked = false,
            "grid" | "long-grid" => p.grid_preferred = true,
            "list" | "long-list" => p.grid_preferred = false,
            "detail" | "long-detail" => {
                p.selected = Some(1);
                p.detail = true;
            }
            "search" => p.query = "go".into(),
            "empty" => p.query = "zzz".into(),
            "sort" => p.sort = 2,
            "sort-open" => p.sort_open = true,
            _ => {}
        }
        p.refresh_shown();
        p
    }

    fn refresh_shown(&mut self) {
        self.revision += 1;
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
            .filter(|i| self.collection.includes(&self.logins[*i]))
            .filter(|i| !self.flagged || self.logins[*i].needs_work)
            .filter(|i| {
                let l = &self.logins[*i];
                q.split_whitespace().all(|word| {
                    l.title_lower.contains(word)
                        || l.site.contains(word)
                        || l.username_lower.contains(word)
                })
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
            _ if self.pinned_list => shown.sort_by(by_title),
            _ => shown.sort_by(|a, b| {
                self.logins[*b]
                    .favourite
                    .cmp(&self.logins[*a].favourite)
                    .then_with(|| by_title(a, b))
            }),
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
        el("main").class("opening-frame").child(
            el("div")
                .class("opening-panel")
                .child(memo("illustration", (), opening::scene))
                .child(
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
                        .child(
                            el("p")
                                .class("tiny-note")
                                .text("Use fictional input. This preview creates no vault file."),
                        ),
                ),
        )
    }

    fn sidebar(&self) -> El<Msg> {
        let nav = el("nav")
            .attr("aria-label", "Primary navigation")
            .children((!self.pinned_list).then(marker))
            .children(NAVIGATION.iter().map(|(label, items)| {
                let mut group = el("div")
                    .key(items[0].0)
                    .class("nav-group")
                    .class_if("utility", label.is_empty());
                if !label.is_empty() {
                    group = group.child(el("p").class("sr-only").text(*label));
                }
                group.children(items.iter().map(|(id, label)| {
                    el("button")
                        .key(*id)
                        .attr("type", "button")
                        .class_if("active", self.view == *id)
                        .attr_if("aria-current", "page", self.view == *id)
                        .attr(
                            "aria-label",
                            &if *id == "security" && self.findings() > 0 {
                                format!("{label}, {} findings", self.findings())
                            } else {
                                label.to_string()
                            },
                        )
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
                        .children((*id == "security" && self.findings() > 0).then(|| {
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
                                    .child(el("p").text("Auto-lock after 5 min")),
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
                            .attr("title", "Lock vault")
                            .on_click(Msg::Lock)
                            .child(
                                el("span")
                                    .class("nav-icon")
                                    .attr("aria-hidden", "true")
                                    .child(icon("lock", 15, 1.8)),
                            )
                            .child(el("span").class("nav-text").text("Lock vault")),
                    ),
            )
    }

    fn entry_row(login: Rc<Login>, i: usize, selected: bool) -> Child<Msg> {
        let dep = (i, selected, login.rev);
        memo(i, dep, move || build_entry_row(&login, i, selected))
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
                .child(el("bdi").text(vault_text(&login.site))),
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
                        .child(el("bdi").text(vault_text(folder))),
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
                        .text(vault_text(&login.initials)),
                ),
            )
            .child(
                el("div")
                    .child(el("h2").child(el("bdi").text(vault_text(&login.title))))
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
                    .child(el("code").child(el("bdi").text(vault_text(username))))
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
            credentials.key(format!("credentials-{i}")),
            actions.key("actions"),
            recovery.key("recovery"),
            notes.key("notes"),
            activity.key("activity"),
        ]
    }

    fn columns(&self) -> usize {
        if self.grid_preferred && self.wide && !self.detail {
            2
        } else {
            1
        }
    }

    fn result_position(&self, i: usize) -> Option<usize> {
        self.positions
            .get(i)
            .copied()
            .filter(|&p| p < self.shown_count())
    }

    fn shows_results(&self) -> bool {
        self.unlocked && self.view == "vault" && (!self.detail || self.wide || self.pinned_list)
    }

    fn results(&self) -> El<Msg> {
        if self.shown_cache.is_empty() {
            let filtered = self.collection != Collection::All || self.flagged;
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
                        } else if self.query.is_empty() {
                            "Show all items"
                        } else {
                            "Search all items"
                        }),
                );
        }
        let columns = self.columns();
        let indices = self.shown_cache.clone();
        let keys = indices.clone();
        let positions = self.positions.clone();
        let logins = self.logins.clone();
        let selected = self.selected;
        let grid = columns == 2;
        let height = if self.pinned_list {
            RowHeight::Fixed(58.)
        } else {
            RowHeight::Uniform(if grid { 72. } else { 56. })
        };
        let row_indices = indices.clone();
        let data = logins.clone();
        let dependency = move |row: usize| {
            let item = |pos: usize| {
                row_indices
                    .get(pos)
                    .map(|&i| (i, data[i].rev, selected == Some(i)))
            };
            (item(row * columns), grid.then(|| item(row * columns + 1)))
        };
        let build_row = move |row: usize| {
            let first = row * columns;
            let item = |&i: &usize| Self::entry_row(logins[i].clone(), i, selected == Some(i));
            if !grid {
                return item(&indices[first]);
            }
            el("div").attr("role", "presentation")
                .style("display:grid;grid-template-columns:repeat(2,minmax(0,1fr));column-gap:var(--space-3)")
                .children(indices[first..].iter().take(columns).map(item)).into()
        };
        let mut list = virtual_list(self.shown_count().div_ceil(columns), height, build_row)
            .collection_keys(
                self.shown_count(),
                columns,
                self.revision,
                move |i| keys[i],
                move |key| positions.get(key).copied(),
            )
            .key("list")
            .id("results")
            .class("entry-list")
            .class_if("grid", grid)
            .attr("role", "list")
            .attr("aria-label", "Saved items");
        if !self.pinned_list {
            list = list.memoize_rows(dependency);
        }
        if grid {
            list = list.style("grid-template-columns:minmax(0,1fr)");
        }
        list
    }

    fn vault(&self) -> El<Msg> {
        let count = self.shown_count();
        let findings = self.findings();
        let first = self.shown_cache.first().copied();
        let search = el("div")
            .class("search-box")
            .child(icon("search", 18, 1.8))
            .child(
                el("input")
                    .id(SEARCH_ID)
                    .attr("value", &self.query)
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
                        Key::Escape => Some(Msg::ClearSearch),
                        Key::Down if plain(e) => Some(Msg::Move(None, Key::Home)),
                        Key::Enter if plain(e) => first.map(Msg::Select),
                        _ => None,
                    })
                    .on_click(Msg::FocusSearch)
                    .on_input(Msg::Search),
            )
            .child(if self.query.is_empty() {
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
            .children(if self.pinned_list {
                None
            } else {
                search.take()
            })
            .child(
                el("div").class("add-item-menu").child(
                    el("button")
                        .class("add-login-button")
                        .attr("aria-disabled", "true")
                        .child(icon("plus", 15, 2.2))
                        .child(
                            el("span")
                                .text("Add")
                                .child(el("span").class("add-item-suffix").text(" item")),
                        ),
                ),
            );
        let mut panel = el("section")
            .class("entry-list-panel")
            .attr("aria-label", "Saved items")
            .child(
                el("div").class("panel-heading").child(
                    el("div")
                        .child(el("h2").child(el("bdi").text(self.collection.label())))
                        .child(el("p").attr("role", "status").text(if count == 1 {
                            "1 item".into()
                        } else {
                            format!("{count} items")
                        })),
                ),
            )
            .children(search)
            .child(self.list_tools());
        if self.collection != Collection::All || self.flagged {
            let label = if self.flagged {
                "Needs attention"
            } else {
                self.collection.label()
            };
            panel = panel.child(
                el("div")
                    .class("active-filters")
                    .attr("role", "group")
                    .attr("aria-label", "Active filters")
                    .child(
                        el("button")
                            .class("active-filter")
                            .attr("aria-label", &format!("Remove {label} filter"))
                            .on_click(Msg::ClearFilters)
                            .child(el("bdi").text(label))
                            .child(el("span").attr("aria-hidden", "true").text(" ×")),
                    ),
            );
        }
        let mut layout = el("div")
            .class(if self.detail {
                "vault-layout pane-detail"
            } else {
                "vault-layout pane-list"
            })
            .children(self.shows_results().then(|| panel.child(self.results())));
        if self.detail {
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
            .child(layout)
    }

    fn collections(&self) -> [Collection; 4] {
        [
            Collection::All,
            Collection::Favourites,
            Collection::Folder(self.folders[0]),
            Collection::Folder(self.folders[1]),
        ]
    }

    fn choices(&self, filter: bool) -> El<Msg> {
        let options = self.collections();
        let (id, role, label, open, current) = if filter {
            (
                "filter",
                "menu",
                "Filter items",
                self.filter_open,
                options
                    .iter()
                    .position(|v| *v == self.collection)
                    .unwrap_or(0),
            )
        } else {
            ("sort", "listbox", "Sort items", self.sort_open, self.sort)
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
                    &format!("Filter items, currently {}", self.collection.label()),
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
            let labels = if filter {
                options.map(Collection::label)
            } else {
                SORT_MODES
            };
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
                            Msg::Collection(options[i])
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
                        .child(el("bdi").text(*name))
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
        if self.wide && !self.detail {
            tools = tools.child(
                el("div")
                    .class("vault-segments collections")
                    .attr("role", "group")
                    .attr("aria-label", "Collections")
                    .child(selection::segment(self.segment_positions[0].clone()))
                    .children(self.collections().into_iter().map(|c| {
                        el("button")
                            .attr("aria-pressed", &(c == self.collection).to_string())
                            .on_click(Msg::Collection(c))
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
                    .attr("aria-disabled", "true")
                    .text("Select"),
            );
        if self.wide && !self.detail {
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
                                        &(grid == self.grid_preferred).to_string(),
                                    )
                                    .on_click(Msg::Grid(grid))
                                    .child(icon(name, 18, 1.8))
                            }),
                    ),
            );
        }
        tools
    }

    fn other_view(&self) -> El<Msg> {
        let label = NAVIGATION
            .iter()
            .flat_map(|(_, items)| items.iter())
            .find(|(id, _)| *id == self.view)
            .map_or("Vault", |(_, label)| *label);
        el("section").class("workspace utility-workspace").child(
            el("section")
                .class(&format!("{}-view", self.view))
                .child(
                    el("header")
                        .class("view-header")
                        .child(el("h2").text(label)),
                )
                .child(el("div").class("item-empty-state").child(
                    el("p").text("This preview builds the Vault, Security and Settings screens."),
                )),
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
        el("section").class("workspace utility-workspace").child(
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
                .child(
                    el("div")
                        .class("security-layout")
                        .child(findings)
                        .child(breach),
                ),
        )
    }

    fn diagnostics(&self) -> El<Msg> {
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
                            )
    }

    fn appearance(&self) -> El<Msg> {
        let themes = el("div")
            .class("theme-toggle")
            .attr("role", "group")
            .attr("aria-label", "Theme")
            .child(marker())
            .children(
                [(false, "Light", "sun"), (true, "Dark", "moon")]
                    .into_iter()
                    .map(|(dark, label, glyph)| {
                        el("button")
                            .id(if dark { "theme-dark" } else { "theme-light" })
                            .attr("type", "button")
                            .class_if("active", dark == self.dark)
                            .attr("aria-pressed", &(dark == self.dark).to_string())
                            .attr("aria-label", label)
                            .on_click(Msg::Theme(dark))
                            .child(icon(glyph, 15, 1.8))
                            .child(el("span").text(label))
                    }),
            );
        el("section")
            .class("settings-group")
            .child(el("h3").text("Appearance"))
            .child(
                el("div").class("settings-list").child(
                    el("article")
                        .child(
                            el("div")
                                .class("setting-copy")
                                .child(el("strong").text("Theme"))
                                .child(el("p").text("Choose a theme for this preview.")),
                        )
                        .child(themes),
                ),
            )
    }

    fn settings(&self) -> El<Msg> {
        let tabs = el("div")
            .class("settings-sections")
            .attr("role", "tablist")
            .attr("aria-label", "Settings sections")
            .attr("aria-orientation", "vertical")
            .child(marker())
            .children(
                [(false, "General", "monitor"), (true, "Data", "folder")]
                    .into_iter()
                    .map(|(data, label, glyph)| {
                        let selected = self.data_tab == data;
                        el("button")
                            .id(settings_tab_id(data))
                            .attr("type", "button")
                            .attr("role", "tab")
                            .class_if("active", selected)
                            .attr("aria-selected", &selected.to_string())
                            .attr("aria-controls", "settings-panel")
                            .attr("tabindex", if selected { "0" } else { "-1" })
                            .on_key(move |e| match e.key {
                                Key::Down | Key::Right | Key::Up | Key::Left => {
                                    Some(Msg::DataTab(!data))
                                }
                                Key::Home => Some(Msg::DataTab(false)),
                                Key::End => Some(Msg::DataTab(true)),
                                _ => None,
                            })
                            .on_click(Msg::DataTab(data))
                            .child(icon(glyph, 16, 1.9))
                            .child(el("span").text(label))
                    }),
            );
        let panel = el("div")
            .class("settings-panel")
            .id("settings-panel")
            .attr("role", "tabpanel")
            .attr("aria-labelledby", settings_tab_id(self.data_tab))
            .child(
                el("div")
                    .class("settings-groups")
                    .key(settings_tab_id(self.data_tab))
                    .child(if self.data_tab {
                        self.diagnostics()
                    } else {
                        self.appearance()
                    }),
            );
        el("section").class("workspace utility-workspace").child(
            el("section")
                .class("settings-view")
                .child(
                    el("header")
                        .class("view-header")
                        .child(el("div").child(el("h2").text("Settings"))),
                )
                .child(el("div").class("settings-layout").child(tabs).child(panel)),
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
                .child(body.key(self.view))
        };
        let menu = self.sort_open || self.filter_open;
        let detail = self.detail;
        let dark = self.dark;
        let unlocked = self.unlocked;
        let vault = unlocked && self.view == "vault";
        let root = el("body")
            .on_key(move |e| match e.key {
                Key::Char('t' | 'T') if e.modifiers.ctrl && !e.modifiers.alt && !e.repeat => {
                    Some(Msg::Theme(!dark))
                }
                Key::Char('l' | 'L')
                    if unlocked && !e.modifiers.alt && (e.modifiers.ctrl || e.modifiers.logo) =>
                {
                    Some(Msg::Lock)
                }
                Key::Escape if menu => Some(Msg::Dismiss),
                Key::Escape if vault && detail => Some(Msg::Back),
                Key::Escape if vault => Some(Msg::ClearSearch),
                Key::Char('k' | 'K') if vault && (e.modifiers.ctrl || e.modifiers.logo) => {
                    Some(Msg::FocusSearch)
                }
                Key::Char('j' | 'J') if vault && (e.modifiers.ctrl || e.modifiers.logo) => {
                    Some(Msg::Move(None, Key::Home))
                }
                _ => None,
            })
            .child(
                el("div")
                    .id("app")
                    .child(self.chrome())
                    .child(screen.key(if self.unlocked { "shell" } else { "unlock" })),
            );
        if let Some(menu) = self.account_menu.filter(|_| self.shows_results()) {
            root.child(self.account_actions(menu))
        } else {
            root
        }
    }

    fn resized(&mut self, width: f32, _height: f32) -> bool {
        let wide = width > 960.0;
        let changed = wide != self.wide;
        self.markers_dirty = true;
        self.wide = wide;
        if changed {
            self.account_menu = None;
        }
        changed
    }

    fn update(&mut self, msg: Msg, cx: &mut Context<Self::Msg>) {
        if !self.unlocked && !matches!(msg, Msg::Password(_) | Msg::Unlock | Msg::Theme(_)) {
            return;
        }
        if matches!(
            msg,
            Msg::Context(..)
                | Msg::Account(..)
                | Msg::Back
                | Msg::Move(..)
                | Msg::Select(_)
                | Msg::CopyPassword(_)
                | Msg::CopyUsername(_)
                | Msg::OpenLogin(_)
        ) && !cx.from_input()
        {
            return;
        }
        cx.cancel_press();
        let previous = self.account_menu.take();
        if let Msg::Account(serial, command) = msg {
            if let Some(menu) = previous.filter(|m| {
                m.serial == serial
                    && self.shows_results()
                    && self.result_position(m.index).is_some()
            }) {
                self.run_command(menu, command, cx);
            } else {
                self.account_menu = previous;
            }
            return;
        }
        self.markers_dirty |= !matches!(
            msg,
            Msg::Search(_) | Msg::Password(_) | Msg::Move(Some(_), _) | Msg::MenuFocus(..)
        ) || self.detail;
        let was_sort = std::mem::take(&mut self.sort_open);
        let was_filter = std::mem::take(&mut self.filter_open);
        match msg {
            Msg::Account(..) => unreachable!(),
            Msg::Context(index, request) => {
                if self.shows_results() && self.result_position(index).is_some() {
                    self.menu_serial += 1;
                    self.account_menu = Some(AccountMenu {
                        index,
                        request,
                        folders: false,
                        serial: self.menu_serial,
                    });
                    cx.focus("account-open");
                }
            }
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
                self.segment_positions = Default::default();
                self.password.wipe();
                self.clear_open = false;
                self.diagnostics_open = false;
                self.data_tab = false;
                self.collection = Collection::All;
                self.flagged = false;
                self.query.clear();
                self.selected = None;
                self.detail = false;
                cx.forget_item();

                self.refresh_shown();
                cx.focus(PASSWORD_ID);
            }
            Msg::Navigate(view) => {
                cx.forget_item();
                self.view = view;
            }
            Msg::FocusSearch => {
                self.detail = self.pinned_list;
                cx.focus(SEARCH_ID);
            }
            Msg::Search(_)
            | Msg::ClearSearch
            | Msg::Collection(_)
            | Msg::ClearFilters
            | Msg::ShowFlagged
            | Msg::Sort(_) => {
                let sorted = matches!(msg, Msg::Sort(_));
                let clicked_collection = self.pointer_action && matches!(msg, Msg::Collection(_));
                let typing = matches!(msg, Msg::Search(_));
                match msg {
                    Msg::Search(query) => self.query = query,
                    Msg::ClearSearch => self.query.clear(),
                    Msg::Collection(c) => {
                        self.flagged = false;
                        self.collection = c;
                    }
                    Msg::ClearFilters => {
                        self.flagged = false;
                        self.collection = Collection::All;
                    }
                    Msg::ShowFlagged => {
                        self.view = "vault";
                        self.flagged = true;
                        self.collection = Collection::All;
                    }
                    Msg::Sort(i) => self.sort = i.min(SORT_MODES.len() - 1),
                    _ => unreachable!(),
                }
                self.detail = self.pinned_list;
                cx.forget_item();
                self.refresh_shown();
                if self
                    .selected
                    .is_some_and(|i| self.result_position(i).is_none())
                {
                    self.selected = None;
                }
                if sorted {
                    cx.focus("sort")
                } else if clicked_collection {
                    if was_filter {
                        cx.focus("filter")
                    }
                } else if !typing || !self.pinned_list {
                    cx.focus(SEARCH_ID)
                }
            }
            Msg::Move(from, key) => {
                if from.is_none() {
                    self.detail = false;
                }
                let Some(&first) = self.shown_cache.first() else {
                    return;
                };
                let Some(current) = self.result_position(from.unwrap_or(first)) else {
                    return;
                };
                let last = self.shown_count() - 1;
                let cols = self.columns();
                let left = current - current % cols;
                let next = match key {
                    Key::Home => 0,
                    Key::End => last,
                    Key::Up if current >= cols => current - cols,
                    Key::Down if left + cols <= last => (current + cols).min(last),
                    Key::Left => left,
                    Key::Right => (left + cols - 1).min(last),
                    _ => current,
                };
                self.selected = Some(self.shown_cache[next]);
                focus_account(cx, self.shown_cache[next]);
            }
            Msg::Select(i) => {
                if self.view == "vault" && self.result_position(i).is_some() {
                    self.selected = Some(i);
                    if !self.detail {
                        cx.remember_item("results", i);
                        cx.focus("back");
                    }
                    self.detail = true;
                }
            }
            Msg::Back => {
                self.detail = false;
                if let Some(i) = self.selected.filter(|&i| self.result_position(i).is_some()) {
                    focus_account(cx, i);
                } else {
                    cx.forget_item();
                    cx.focus(SEARCH_ID);
                }
            }
            Msg::Grid(grid) => {
                self.grid_preferred = grid;
                if let Some(i) = self.selected {
                    focus_account(cx, i);
                }
            }
            Msg::ToggleSort | Msg::ToggleFilter | Msg::MenuFocus(..) => {
                let (filter, index) = match msg {
                    Msg::MenuFocus(f, i) => (f, i),
                    Msg::ToggleFilter => (true, 0),
                    _ => (false, self.sort),
                };
                let close = matches!(msg, Msg::ToggleSort) && was_sort
                    || matches!(msg, Msg::ToggleFilter) && was_filter;
                self.filter_open = filter && !close;
                self.sort_open = !filter && !close;
                let id = if filter { "filter" } else { "sort" };
                if close {
                    cx.focus(id)
                } else {
                    cx.focus(&format!("{id}-{index}"))
                }
            }
            Msg::Dismiss => {}
            Msg::ToggleFavourite(i) => {
                if let Some(slot) = Rc::make_mut(&mut self.logins).get_mut(i) {
                    let login = Rc::make_mut(slot);
                    login.favourite = !login.favourite;
                    login.rev += 1;
                    if !self.pinned_list {
                        self.refresh_shown();
                    }
                    if self.collection == Collection::Favourites {
                        if self.selected == Some(i) {
                            self.detail = false;
                            self.selected = None;
                        }
                        cx.focus(SEARCH_ID);
                    }
                }
            }
            Msg::OpenLogin(i) => {
                if self.logins.get(i).is_some() {
                    self.query.clear();
                    self.collection = Collection::All;
                    self.flagged = false;
                    self.refresh_shown();
                    self.selected = Some(i);
                    self.detail = true;
                    self.view = "vault";
                    cx.focus("back");
                }
            }
            Msg::ToggleClear => self.clear_open = !self.clear_open,
            Msg::Theme(dark) => self.dark = dark,
            Msg::DataTab(data) => {
                self.data_tab = data;
                cx.focus(settings_tab_id(data));
            }
            Msg::ToggleDiagnostics => self.diagnostics_open = !self.diagnostics_open,
            Msg::CopyUsername(i) | Msg::CopyPassword(i) => {
                if self.view == "vault"
                    && self.detail
                    && self.selected == Some(i)
                    && let Some(login) = self.logins.get(i)
                {
                    if matches!(msg, Msg::CopyUsername(_)) {
                        cx.copy_text(&login.username);
                    } else {
                        cx.copy_secret(&demo_password(login), Some(CLEAR_COPIED_PASSWORD));
                    }
                }
            }
        }
    }
}

fn focus_account(cx: &mut Context<Msg>, i: usize) {
    cx.focus_item("results", i, &format!("account-{i}"), SEARCH_ID);
}

fn node<M: TextMeasure>(rt: &Runtime<Preview, M>, id: &str) -> Option<usize> {
    let doc = &rt.view().doc;
    doc.descendants(doc.root()).into_iter().find(|&n| {
        doc.element(n)
            .is_some_and(|el| el.id.as_deref() == Some(id))
    })
}

pub fn dispatch<M: TextMeasure>(rt: &mut Runtime<Preview, M>, event: &Event) -> Reply {
    let focused = rt
        .view()
        .focused()
        .and_then(|n| rt.view().doc.element(n))
        .and_then(|el| el.id.as_deref());
    if matches!(event,Event::Key(e) if plain(e) && e.key==Key::Char('/'))
        && rt.program.account_menu.is_none()
        && !rt.program.filter_open
        && !rt.program.sort_open
        && focused != Some(SEARCH_ID)
        && let Some(search) = node(rt, SEARCH_ID)
    {
        return rt.apply(vec![latticeui::view::Action::Click(search)]);
    }
    let resize_focus = if matches!(event, Event::Resized { .. }) {
        focused.and_then(|id| id.strip_prefix("account-")?.parse::<usize>().ok())
    } else {
        None
    };
    let pointer = matches!(
        event,
        Event::PointerButton {
            button: latticeui::platform::Button::Left,
            pressed: false
        } | Event::TouchUp { .. }
    );
    let visible = !pointer
        && (resize_focus.is_none()
            || rt.view().focused().is_some_and(|n| {
                rt.view()
                    .doc
                    .state(n)
                    .contains(latticeui::dom::State::FOCUS_VISIBLE)
            }));
    let dark = rt.program.dark;
    rt.program.pointer_action = pointer;
    let mut reply = rt.dispatch(event);
    rt.program.pointer_action = false;
    if dark != rt.program.dark {
        apply_theme(rt);
    }

    if !rt.program.unlocked || rt.program.view != "vault" {
        return reply;
    }
    let Some(i) = resize_focus else {
        return reply;
    };
    rt.focus_item("results", i, &format!("account-{i}"), SEARCH_ID, visible);
    reply.redraw = true;
    reply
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
    if !css.contains(".opening-frame") {
        css = css.replace(
            ":is(.app-shell, .entry-context-menu)",
            ":is(.app-shell, .entry-context-menu, .opening-frame)",
        );
    }
    css.push_str(crate::icons::SCOPED_RULE);
    css.push_str(include_str!("opening.css"));
    css.push_str(include_str!("compact.css"));
    if !css.contains(".segment-marker[data-moving]") {
        css.push_str(".segment-marker[data-placed]:not([data-moving]){transition:none}.sidebar nav .segment-marker[data-moving]{transition:transform var(--t-fast) var(--ease-out)}@media(prefers-reduced-motion:reduce){.segment-marker{transition:none!important}}");
    }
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
    if !runtime.program.unlocked
        && let Some(input) = node(runtime, PASSWORD_ID)
    {
        runtime.view_mut().focus(Some(input), true);
    }
}

pub fn apply_theme<M: TextMeasure>(runtime: &mut Runtime<Preview, M>) {
    runtime.program.markers_dirty = true;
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
    use super::*;

    #[test]
    fn directional_controls_and_long_duplicate_titles_never_identify_a_row() {
        use latticeui::platform::App;
        let mut p = Preview::scene(false, true, "grid");
        let title = format!("{}\u{202e}<button>", "A".repeat(256));
        for login in Rc::make_mut(&mut p.logins).iter_mut().take(2) {
            let login = Rc::make_mut(login);
            login.title = title.clone();
            login.title_lower = title.to_lowercase();
            login.username.push('\u{2066}');
        }
        p.refresh_shown();
        let style = stylist(
            Stylesheet::parse(
                ".app-chrome,.sidebar,.sr-only,.panel-heading,.vault-list-tools,.security-summary-button,.add-item-menu,.entry-select-box{display:none}.vault-view-header{height:48px}.entry-list{height:320px;display:grid;overflow:auto;--space-3:12px;grid-template-columns:repeat(2,minmax(0,1fr))}.entry-row{display:flex;min-width:0;height:72px;overflow:hidden}.entry-row-main{flex:1;min-width:0;height:40px}",
            ),
            1260.,
            772.,
            false,
        );
        let mut rt = Runtime::new(p, style, latticeui::layout::FixedAdvance);
        start(&mut rt);
        rt.view_mut().update().unwrap();
        let tree = rt.accessibility("Preview", true);
        for (i, user) in [(0, "alex@studio.test"), (1, "alex@home.test")] {
            let n = node(&rt, &format!("account-{i}")).unwrap();
            let label = format!("{}?<button>, {user}?", "A".repeat(256));
            assert_eq!(
                rt.view().doc.element(n).unwrap().get_attr("aria-label"),
                Some(label.as_str())
            );
            assert!(
                tree.nodes
                    .iter()
                    .any(|(_, n)| n.label() == Some(label.as_str()))
            );
        }
        assert!(rt.warnings().is_empty());
        let target = node(&rt, "account-1").unwrap();
        let request =
            |target, action| Event::Access(latticeui::platform::AccessRequest { target, action });
        use latticeui::platform::AccessAction;
        assert!(rt.view().visible_bounds(target).is_some());
        let generation = rt.view().doc.handle(target).unwrap().generation();
        dispatch(&mut rt, &request(generation, AccessAction::ShowContextMenu));
        let menu = rt.program.account_menu.unwrap();
        assert_eq!(menu.index, 1);
        assert!(
            rt.sender()
                .send(Msg::Account(menu.serial, Command::Open))
                .is_ok()
        );
        rt.advance(std::time::Duration::ZERO);
        assert!(!rt.program.detail_open());
        let action = rt
            .accessibility("Preview", true)
            .nodes
            .into_iter()
            .find(|(_, n)| n.label() == Some("Open details"))
            .unwrap()
            .0;
        dispatch(&mut rt, &request(action.0, AccessAction::Click));
        assert_eq!(rt.program.selected_index(), Some(1));
        assert!(rt.program.detail_open());
        assert!(rt.take_clipboard().is_empty());
    }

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
