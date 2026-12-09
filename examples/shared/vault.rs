#![allow(dead_code)]

use latticeui::dom::{Document, Element, NodeId};
use latticeui::platform::{Key, KeyEvent};
use latticeui::text::SystemText;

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
.main { padding: 24px 28px; display: flex; flex-direction: column; gap: 16px; min-width: 0 }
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

pub struct Screen {
    nav: Vec<NodeId>,
    heading: NodeId,
    count: NodeId,
    pub search: NodeId,
    query_box: NodeId,
    query_text: NodeId,
    pub cards: Vec<(NodeId, &'static str)>,
    note: NodeId,
    query: String,
}

fn text_el(doc: &mut Document, parent: NodeId, el: Element, text: &str) -> (NodeId, NodeId) {
    let el = doc.append(parent, el);
    let t = doc.append_text(el, text);
    (el, t)
}

fn div(class: &str) -> Element {
    Element::new("div").class(class)
}

impl Screen {
    pub fn new(doc: &mut Document) -> Screen {
        let shell = doc.append(doc.root(), div("shell"));
        let side = doc.append(shell, Element::new("nav").class("side"));
        text_el(doc, side, div("brand"), "Sesame");
        let nav = NAV
            .iter()
            .enumerate()
            .map(|(i, label)| {
                let class = if i == 0 { "nav active" } else { "nav" };
                text_el(doc, side, div(class).attr("tabindex", "0"), label).0
            })
            .collect();
        let main = doc.append(shell, Element::new("main").class("main"));
        let head = doc.append(main, div("head"));
        let (_, heading) = text_el(doc, head, Element::new("h1"), NAV[0]);
        let (_, count) = text_el(doc, head, Element::new("span").class("count"), "");
        let search = doc.append(
            main,
            div("search").attr("tabindex", "0").attr("role", "textbox"),
        );
        let (query_box, query_text) = text_el(doc, search, div("placeholder"), PLACEHOLDER);
        doc.append(search, div("caret"));
        let grid = doc.append(main, div("grid"));
        let mut cards = Vec::new();
        for (name, user, when) in ITEMS {
            let card = doc.append(
                grid,
                Element::new("article").class("card").attr("tabindex", "0"),
            );
            let initial: String = name.chars().take(1).collect();
            text_el(doc, card, div("badge"), &initial);
            let info = doc.append(card, div("info"));
            text_el(doc, info, div("name"), name);
            text_el(doc, info, div("user"), user);
            text_el(doc, info, div("when"), when);
            cards.push((card, name));
        }
        let (_, note) = text_el(
            doc,
            main,
            Element::new("p").class("note"),
            "Every label here is shaped by parley, outlined by skrifa and drawn by zeno inside Lattice. The data is fictional.",
        );
        let mut screen = Screen {
            nav,
            heading,
            count,
            search,
            query_box,
            query_text,
            cards,
            note,
            query: String::new(),
        };
        screen.refresh(doc);
        screen
    }

    fn refresh(&mut self, doc: &mut Document) {
        let q = self.query.to_lowercase();
        let mut shown = 0;
        for &(card, name) in &self.cards {
            let visible = q.is_empty() || name.to_lowercase().contains(&q);
            shown += visible as usize;
            if let Some(el) = doc.element_mut(card) {
                el.classes.retain(|c| c != "hidden");
                if !visible {
                    el.classes.push("hidden".into());
                }
            }
        }
        let count = match shown {
            1 => "1 item".to_string(),
            n => format!("{n} items"),
        };
        doc.set_text(self.count, &count);
        let empty = self.query.is_empty();
        doc.set_text(
            self.query_text,
            if empty { PLACEHOLDER } else { &self.query },
        );
        if let Some(el) = doc.element_mut(self.query_box) {
            el.classes = if empty {
                vec!["placeholder".into()]
            } else {
                vec!["query".into()]
            };
        }
    }

    pub fn click(&mut self, doc: &mut Document, node: NodeId) -> bool {
        let chain: Vec<NodeId> = std::iter::once(node).chain(doc.ancestors(node)).collect();
        if let Some(&hit) = self.nav.iter().find(|n| chain.contains(n)) {
            for &n in &self.nav {
                if let Some(el) = doc.element_mut(n) {
                    el.classes.retain(|c| c != "active");
                    if n == hit {
                        el.classes.push("active".into());
                    }
                }
            }
            let label = doc
                .children(hit)
                .first()
                .and_then(|t| doc.text(*t))
                .unwrap_or("")
                .to_string();
            doc.set_text(self.heading, &label);
            return true;
        }
        if let Some(&(_, name)) = self.cards.iter().find(|(c, _)| chain.contains(c)) {
            doc.set_text(self.note, &format!("Opened {name}."));
            return true;
        }
        false
    }

    pub fn type_key(&mut self, doc: &mut Document, event: &KeyEvent) -> bool {
        match (&event.key, &event.text) {
            (Key::Backspace, _) => {
                if event.modifiers.ctrl {
                    self.query.clear();
                } else {
                    self.query.pop();
                }
            }
            (_, Some(text)) if !event.modifiers.ctrl && !event.modifiers.alt => {
                if self.query.chars().count() + text.chars().count() > MAX_QUERY_CHARS {
                    return false;
                }
                self.query.push_str(text);
            }
            _ => return false,
        }
        self.refresh(doc);
        true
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
