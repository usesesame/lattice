use latticeui::{
    css::sheet::{MediaEnv, Stylesheet},
    platform::{Key, WindowOptions},
    style::cascade::Stylist,
    text::SystemText,
    ui::{
        CollectionOrder, Context, El, Program, RowHeight, Selection, SelectionChange as Change, el,
        run, virtual_list,
    },
};

struct Catalogue {
    books: CollectionOrder,
    selection: Selection,
    columns: usize,
    selected: Option<usize>,
}

#[derive(Clone)]
enum Msg {
    Open(usize),
    Select(u64, Change),
    Range(u64, usize, usize),
    Toggle,
    Reverse,
    Remove,
    Back,
}

fn book(id: usize) -> String {
    format!("Journal {id:05}")
}

fn focus(cx: &mut Context<Msg>, id: usize) {
    cx.focus_item("books", id, &format!("book-{id}"), "mode");
}

impl Program for Catalogue {
    type Msg = Msg;
    fn view(&self) -> El<Msg> {
        let main = el("main");
        if let Some(id) = self.selected {
            return main
                .on_key(|k| (k.pressed && k.key == Key::Escape).then_some(Msg::Back))
                .child(
                    el("button")
                        .id("back")
                        .on_click(Msg::Back)
                        .text("Back to journals"),
                )
                .child(el("h1").text(book(id)))
                .child(el("p").text("Notes from the northern coast."))
                .child(
                    el("button")
                        .on_click(Msg::Reverse)
                        .text("Reverse order and return"),
                )
                .child(el("button").on_click(Msg::Remove).text("Remove journal"));
        }
        let columns = self.columns;
        let order = self.books.clone();
        let selection = self.selection.clone();
        let revision = order.revision();
        let count = order.keys().len();
        let list = virtual_list(count.div_ceil(columns), RowHeight::Fixed(52.), move |row| {
            let first = row * columns;
            el("div")
                .class("row")
                .children(order.keys()[first..].iter().take(columns).map(|&id| {
                    let checked = selection.keys().contains(&id);
                    let keys = order.clone();
                    let navigate = move |e: &latticeui::platform::KeyEvent| {
                        let target = keys.navigate(id, columns, &e.key)?;
                        Some(if e.modifiers.shift {
                            Msg::Range(revision, id, target)
                        } else {
                            Msg::Select(revision, Change::Focus(target))
                        })
                    };
                    el("div")
                        .key(id)
                        .class("journal")
                        .class_if("selected", checked)
                        .child(
                            el("input")
                                .checkbox(checked, false)
                                .attr("aria-label", &format!("Select {}", book(id)))
                                .on_click(Msg::Select(revision, Change::Toggle(id)))
                                .on_key(navigate.clone()),
                        )
                        .child(
                            el("button")
                                .id(&format!("book-{id}"))
                                .on_click(Msg::Open(id))
                                .on_key(navigate)
                                .text(book(id)),
                        )
                }))
        })
        .collection(&self.books, columns)
        .memoize_rows({
            let selected = self.selection.clone();
            let books = self.books.clone();
            move |row| {
                (
                    revision,
                    columns,
                    books.keys()[row * columns..]
                        .iter()
                        .take(columns)
                        .map(|k| selected.keys().contains(k))
                        .collect::<Vec<_>>(),
                )
            }
        })
        .id("books")
        .attr("aria-label", "Field journals");
        let n = self.selection.keys().len();
        main.on_key(move |e| match e.key {
            Key::Char('a' | 'A') if e.modifiers.ctrl && !e.repeat => {
                Some(Msg::Select(revision, Change::All))
            }
            Key::Escape => Some(Msg::Select(revision, Change::Clear)),
            _ => None,
        })
        .child(el("h1").text("Field journals"))
        .child(
            el("div")
                .class("tools")
                .child(
                    el("button")
                        .id("mode")
                        .on_click(Msg::Toggle)
                        .text(if columns == 2 { "List" } else { "Grid" }),
                )
                .child(
                    el("button")
                        .on_click(Msg::Select(
                            revision,
                            if n == count {
                                Change::Clear
                            } else {
                                Change::All
                            },
                        ))
                        .text(if n == count { "Clear" } else { "Select all" }),
                )
                .child(
                    el("span")
                        .attr("role", "status")
                        .text(format!("{n} selected")),
                ),
        )
        .child(list)
    }

    fn update(&mut self, msg: Msg, cx: &mut Context<Msg>) {
        if !cx.from_input() {
            return;
        }
        match msg {
            Msg::Open(id) if self.selected.is_none() && self.books.position(id).is_some() => {
                cx.remember_item("books", id);
                self.selected = Some(id);
                cx.focus("back");
            }
            Msg::Toggle => {
                self.columns = 3 - self.columns;
                if let Some(id) = self.selection.focused() {
                    focus(cx, id);
                } else {
                    cx.focus("mode");
                }
            }
            Msg::Range(revision, start, end) => {
                if self.selection.anchor().is_none() {
                    self.selection
                        .apply(&self.books, revision, Change::Focus(start));
                }
                if self
                    .selection
                    .apply(&self.books, revision, Change::Extend(end))
                {
                    focus(cx, end);
                }
            }
            Msg::Select(revision, change) => {
                if self.selection.apply(&self.books, revision, change)
                    && !matches!(change, Change::All | Change::Clear)
                    && let Some(id) = self.selection.focused()
                {
                    focus(cx, id);
                }
            }
            Msg::Back | Msg::Remove | Msg::Reverse => {
                let Some(id) = self.selected.take() else {
                    return;
                };
                if !matches!(msg, Msg::Back) {
                    let mut keys = self.books.keys().to_vec();
                    if matches!(msg, Msg::Reverse) {
                        keys.reverse();
                    } else {
                        keys.retain(|&key| key != id);
                        self.selection.retain(|key| key != id);
                    }
                    self.books = CollectionOrder::new(self.books.revision() + 1, keys).unwrap();
                }
                focus(cx, id);
            }
            _ => {}
        }
    }
}

fn main() {
    let dark = std::env::args().nth(1).as_deref() == Some("dark");
    let mut css = Stylist::new(MediaEnv {
        width: 760.,
        height: 600.,
        dark,
        ..Default::default()
    });
    css.add_stylesheet(Stylesheet::parse("
        :root{--surface:#f7f6f1;--ink:#213b2d;--line:#d6dbd3;--active:#dbe9df;--focus:#2d684a}
        @media(prefers-color-scheme:dark){:root{--surface:#19201b;--ink:#edf2eb;--line:#39463d;--active:#31493b;--focus:#98d4ae}}
        main{box-sizing:border-box;padding:20px;background:var(--surface);color:var(--ink);height:100vh;font:15px sans-serif}
        h1{height:46px;font-size:26px;margin:0} p{margin:16px 0}
        button{display:flex;align-items:center;color:inherit;padding:0 12px;height:40px;border-radius:8px;background:var(--active);margin-bottom:8px}
        #books{height:calc(100vh - 144px);display:grid;grid-template-columns:minmax(0,1fr);align-content:start;overflow-y:auto}
        .row,.tools,.journal{display:flex;gap:8px;align-items:center}
        .tools{font-size:13px;height:48px}
        .journal{flex:1;min-width:0;padding-left:4px}
        .journal.selected{background:var(--active)}
        input{width:18px;height:18px;flex:none;accent-color:var(--focus)}
        input:focus-visible{outline:2px solid var(--focus)}
        .row button{text-align:left;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;flex:1;min-width:0;height:52px;margin:0;background:transparent;border-radius:0;border-bottom:1px solid var(--line)}
        button:hover,.row button:hover,button:focus-visible{background:var(--active)}
        button:focus-visible{outline:2px solid var(--focus);outline-offset:-2px}
    "));
    run(
        Catalogue {
            books: CollectionOrder::new(0, (1..=10000).collect()).unwrap(),
            selection: Selection::default(),
            columns: 2,
            selected: None,
        },
        css,
        SystemText::new(),
        WindowOptions::new("Field journals", "dev.lattice.journals", 760, 600),
    )
    .expect("Wayland window");
}
