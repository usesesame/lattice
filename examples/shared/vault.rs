#![allow(dead_code)]

use latticeui::platform::{Key, KeyEvent};
use latticeui::text::SystemText;
use latticeui::ui::{Context, El, Program, el};

pub const CSS: &str = r#"
:root {
  --bg: #f6f3ee; --surface: #ffffff; --line: #e4ddd2; --text: #2b2620; --muted: #776d62;
  --accent: #3b6e5a; --accent-ink: #ffffff;
  --font-ui: "Schibsted Grotesk", system-ui, sans-serif;
  --font-display: "Fraunces", Georgia, serif;
  background-color: var(--bg); color: var(--text); font-family: var(--font-ui); font-size: 14px;
  line-height: 1.4;
}
@media (prefers-color-scheme: dark) {
  :root { --bg: #171512; --surface: #221f1b; --line: #36312a; --text: #ece6dc; --muted: #a59a8c;
    --accent: #7fb59c; --accent-ink: #13201a; }
}
.shell { display: grid; grid-template-columns: 220px minmax(0, 1fr); height: 100%; }
.side { border-right: 1px solid var(--line); padding: 20px 12px; display: flex; flex-direction: column; gap: 4px }
.brand { font-family: var(--font-display); font-size: 22px; font-weight: 600; padding: 0 10px 16px }
.nav { padding: 7px 10px; border-radius: 8px; color: var(--muted); font-weight: 500; cursor: pointer }
.nav:hover { color: var(--text); background-color: color-mix(in srgb, var(--accent) 8%, transparent) }
.nav.active { background-color: color-mix(in srgb, var(--accent) 16%, transparent); color: var(--text) }
.nav:focus-visible, .card:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px }
.main { padding: 24px 28px; display: flex; flex-direction: column; gap: 16px; min-width: 0; min-height: 0; overflow-y: auto }
.head { display: flex; align-items: baseline; justify-content: space-between }
h1 { font-family: var(--font-display); font-size: 30px; font-weight: 500; line-height: 1.1 }
.count { color: var(--muted); white-space: nowrap }
.search { border: 1px solid var(--line); background-color: var(--surface); border-radius: 10px;
  padding: 9px 12px; display: flex; align-items: center; cursor: text }
.search:focus { border-color: var(--accent) }
.placeholder { color: var(--muted) }
.caret { display: none; width: 1.5px; height: 18px; background-color: var(--accent); margin-left: 1px }
.search:focus .caret { display: block }
.grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(15rem, 1fr)); gap: 14px }
.card { background-color: var(--surface); border: 1px solid var(--line); border-radius: 12px;
  padding: 14px; display: flex; gap: 12px; align-items: center; cursor: pointer;
  box-shadow: 0 1px 2px rgba(0, 0, 0, .06), 0 8px 24px rgba(0, 0, 0, .05) }
.card:hover { border-color: var(--accent) }
.card:active { background-color: color-mix(in srgb, var(--accent) 8%, var(--surface)) }
.hidden { display: none }
.badge { width: 38px; height: 38px; border-radius: 50%; flex-shrink: 0; display: flex;
  align-items: center; justify-content: center; font-weight: 700; font-size: 16px;
  background-color: var(--accent); color: var(--accent-ink) }
.info { display: flex; flex-direction: column; gap: 2px; min-width: 0 }
.name { font-weight: 600; font-size: 15px }
.user { color: var(--muted); font-size: 13px }
.when { color: var(--muted); font-size: 12px }
.note { color: var(--muted); font-size: 13px }
"#;

pub const ITEMS: [(&str, &str, &str); 6] = [
    ("Northwind Mail", "alex@example.com", "Edited 3 days ago"),
    ("Contoso Bank", "a.rivera", "Edited last week"),
    ("Fabrikam Cloud", "alex@fabrikam.example", "Edited today"),
    ("Tailspin Air", "ARIVERA42", "Edited in March"),
    ("Woodgrove Notes", "Šiaurės vėjas, žiema", "Secure note"),
    (
        "Litware Wi-Fi",
        "Привет · Ελληνικά · مرحبا",
        "Shared with 2 people",
    ),
];

const NAV: [&str; 6] = [
    "All items",
    "Logins",
    "Secure notes",
    "Cards",
    "Authenticator",
    "Settings",
];

const PLACEHOLDER: &str = "Search the vault";
const MAX_QUERY_CHARS: usize = 200;

#[derive(Clone, Debug)]
pub enum Msg {
    Nav(usize),
    Open(usize),
    Type(String),
    Backspace { all: bool },
    Leave,
}

#[derive(Default)]
pub struct Vault {
    section: usize,
    query: String,
    opened: Option<usize>,
}

fn search_key(event: &KeyEvent) -> Option<Msg> {
    let m = event.modifiers;
    match (&event.key, &event.text) {
        (Key::Escape, _) => Some(Msg::Leave),
        (Key::Backspace, _) => Some(Msg::Backspace { all: m.ctrl }),
        (_, Some(text)) if !m.ctrl && !m.alt => Some(Msg::Type(text.clone())),
        _ => None,
    }
}

impl Vault {
    fn shown(&self) -> Vec<usize> {
        let q = self.query.to_lowercase();
        (0..ITEMS.len())
            .filter(|i| q.is_empty() || ITEMS[*i].0.to_lowercase().contains(&q))
            .collect()
    }

    fn card(&self, i: usize) -> El<Msg> {
        let (name, user, when) = ITEMS[i];
        let initial: String = name.chars().take(1).collect();
        el("article")
            .key(name)
            .class("card")
            .attr("tabindex", "0")
            .attr("role", "button")
            .on_click(Msg::Open(i))
            .child(el("div").class("badge").text(initial))
            .child(
                el("div")
                    .class("info")
                    .child(el("div").class("name").text(name))
                    .child(el("div").class("user").text(user))
                    .child(el("div").class("when").text(when)),
            )
    }
}

impl Program for Vault {
    type Msg = Msg;

    fn view(&self) -> El<Msg> {
        let shown = self.shown();
        let count = match shown.len() {
            1 => "1 item".to_string(),
            n => format!("{n} items"),
        };
        let empty = self.query.is_empty();
        let note = match self.opened {
            Some(i) => format!("Opened {}.", ITEMS[i].0),
            None => "Every label here is shaped by parley, outlined by skrifa and drawn by zeno inside Lattice. The data is fictional.".to_string(),
        };
        el("div")
            .class("shell")
            .child(
                el("nav")
                    .class("side")
                    .child(el("div").class("brand").text("Sesame"))
                    .children(NAV.iter().enumerate().map(|(i, label)| {
                        el("div")
                            .class("nav")
                            .class_if("active", i == self.section)
                            .attr("tabindex", "0")
                            .attr("role", "button")
                            .on_click(Msg::Nav(i))
                            .text(*label)
                    })),
            )
            .child(
                el("main")
                    .class("main")
                    .child(
                        el("div")
                            .class("head")
                            .child(el("h1").text(NAV[self.section]))
                            .child(el("span").class("count").text(count)),
                    )
                    .child(
                        el("div")
                            .id("search")
                            .class("search")
                            .attr("tabindex", "0")
                            .attr("role", "textbox")
                            .on_key(search_key)
                            .child(
                                el("div")
                                    .class(if empty { "placeholder" } else { "query" })
                                    .text(if empty { PLACEHOLDER } else { &self.query }),
                            )
                            .child(el("div").class("caret")),
                    )
                    .child(
                        el("div")
                            .class("grid")
                            .children(shown.into_iter().map(|i| self.card(i))),
                    )
                    .child(el("p").class("note").text(note)),
            )
    }

    fn update(&mut self, msg: Msg, cx: &mut Context) {
        match msg {
            Msg::Nav(i) => self.section = i.min(NAV.len() - 1),
            Msg::Open(i) => self.opened = Some(i.min(ITEMS.len() - 1)),
            Msg::Type(text) => {
                if self.query.chars().count() + text.chars().count() <= MAX_QUERY_CHARS {
                    self.query.push_str(&text);
                }
            }
            Msg::Backspace { all: true } => self.query.clear(),
            Msg::Backspace { all: false } => {
                self.query.pop();
            }
            Msg::Leave => cx.blur(),
        }
    }
}

pub fn load_fonts(text: &mut SystemText) {
    for path in std::env::var("LATTICE_FONTS")
        .unwrap_or_default()
        .split(':')
        .filter(|p| !p.is_empty())
    {
        match std::fs::read(path) {
            Ok(bytes) => {
                text.register_font(bytes);
            }
            Err(e) => eprintln!("could not read font {path}: {e}"),
        }
    }
}
