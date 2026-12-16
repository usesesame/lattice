use latticeui::{
    css::sheet::{MediaEnv, Stylesheet},
    platform::{Key, WindowOptions},
    style::cascade::Stylist,
    text::SystemText,
    ui::{Context, El, Program, RowHeight, el, run, virtual_list},
};
use std::rc::Rc;

struct Catalogue {
    books: Rc<Vec<usize>>,
    columns: usize,
    selected: Option<usize>,
    revision: u64,
}

#[derive(Clone)]
enum Msg {
    Open(usize),
    Focus(usize),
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
        let count = self.books.len();
        let keys = self.books.clone();
        let positions = keys.clone();
        let books = keys.clone();
        let list = virtual_list(count.div_ceil(columns), RowHeight::Fixed(52.), move |row| {
            let first = row * columns;
            el("div")
                .class("row")
                .children((first..(first + columns).min(count)).map(|pos| {
                    let id = books[pos];
                    let up = pos.checked_sub(columns).map(|p| books[p]);
                    let down = books.get(pos + columns).copied();
                    let last = books[count - 1];
                    let start = books[0];
                    el("button")
                        .key(id)
                        .id(&format!("book-{id}"))
                        .on_click(Msg::Open(id))
                        .on_key(move |e| match e.key {
                            Key::Up => up.map(Msg::Focus),
                            Key::Down => down.map(Msg::Focus),
                            Key::Home => Some(Msg::Focus(start)),
                            Key::End => Some(Msg::Focus(last)),
                            _ => None,
                        })
                        .text(book(id))
                }))
        })
        .collection_keys(
            count,
            columns,
            self.revision,
            move |p| keys[p],
            move |id| positions.iter().position(|&i| i == id),
        )
        .memoize_rows({
            let revision = self.revision;
            move |row| (revision, columns, row)
        })
        .id("books")
        .attr("aria-label", "Field journals");
        main.child(el("h1").text("Field journals"))
            .child(
                el("button")
                    .id("mode")
                    .on_click(Msg::Toggle)
                    .text(if columns == 2 {
                        "Show list"
                    } else {
                        "Show grid"
                    }),
            )
            .child(list)
    }

    fn update(&mut self, msg: Msg, cx: &mut Context<Msg>) {
        if !cx.from_input() {
            return;
        }
        match msg {
            Msg::Open(id) if self.selected.is_none() && self.books.contains(&id) => {
                cx.remember_item("books", id);
                self.selected = Some(id);
                cx.focus("back");
            }
            Msg::Toggle => {
                self.columns = 3 - self.columns;
                cx.focus("mode");
            }
            Msg::Focus(id) => focus(cx, id),
            Msg::Back | Msg::Remove | Msg::Reverse => {
                let Some(id) = self.selected.take() else {
                    return;
                };
                match msg {
                    Msg::Reverse => {
                        Rc::make_mut(&mut self.books).reverse();
                        self.revision += 1;
                    }
                    Msg::Remove => {
                        Rc::make_mut(&mut self.books).retain(|&key| key != id);
                        self.revision += 1;
                    }
                    _ => {}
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
        .row{display:flex;gap:12px}
        .row button{text-align:left;white-space:nowrap;flex:1;min-width:0;height:52px;margin:0;background:transparent;border-radius:0;border-bottom:1px solid var(--line)}
        button:hover,.row button:hover,button:focus-visible{background:var(--active)}
        button:focus-visible{outline:2px solid var(--focus);outline-offset:-2px}
    "));
    run(
        Catalogue {
            books: Rc::new((1..=10000).collect()),
            columns: 2,
            selected: None,
            revision: 0,
        },
        css,
        SystemText::new(),
        WindowOptions {
            title: "Field journals".into(),
            app_id: "dev.lattice.journals".into(),
            width: 760,
            height: 600,
        },
    )
    .expect("Wayland window");
}
