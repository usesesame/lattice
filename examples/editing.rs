use latticeui::{
    css::sheet::{MediaEnv, Stylesheet},
    platform::{self, WindowOptions},
    style::cascade::Stylist,
    text::SystemText,
    ui::{Context, El, Program, Runtime, el},
};

#[derive(Clone, PartialEq)]
struct Entry {
    title: String,
    notes: String,
}

struct Journal {
    draft: Entry,
    saved: Entry,
    revision: usize,
}

impl Default for Journal {
    fn default() -> Self {
        let saved=Entry{
            title:"Morning on the estuary".into(),
            notes:"The river was still at first light. Near the footbridge, a heron stepped off the bank and flew low over the water.\n\nWe followed the towpath to the old mill. A pair of swallows had built a nest above the blue door.\n\nNext visit\nBring binoculars and take the west path before the tide turns.".into(),
        };
        Self {
            draft: saved.clone(),
            saved,
            revision: 0,
        }
    }
}

#[derive(Clone)]
enum Msg {
    Title(String),
    Notes(String),
    Restore,
    Keep,
}

impl Program for Journal {
    type Msg = Msg;
    fn view(&self) -> El<Msg> {
        let unchanged = self.draft == self.saved;
        let words = self.draft.notes.split_whitespace().count();
        let status = if !unchanged {
            "Unsaved changes"
        } else if self.revision == 0 {
            "In memory only"
        } else {
            "Saved for this session"
        };
        let field = |tag: &str, id: &str, value: &str| {
            el(tag)
                .key(format!("{id}-{}", self.revision))
                .id(id)
                .edit_history()
                .attr("value", value)
                .attr("maxlength", if tag == "input" { "100" } else { "20000" })
        };
        el("main").child(
            el("article")
                .child(
                    el("header")
                        .child(el("h1").text("Field journal"))
                        .child(el("output").attr("role", "status").text(status)),
                )
                .child(el("label").attr("for", "title").text("Title"))
                .child(field("input", "title", &self.draft.title).on_input(Msg::Title))
                .child(
                    el("div")
                        .class("caption")
                        .child(el("label").attr("for", "notes").text("Notes"))
                        .child(el("span").text(format!(
                            "{words} {}",
                            if words == 1 { "word" } else { "words" }
                        ))),
                )
                .child(field("textarea", "notes", &self.draft.notes).on_input(Msg::Notes))
                .child(
                    el("footer")
                        .child(el("p").text("Ctrl+Z to undo, Ctrl+Shift+Z to redo"))
                        .child(
                            el("div")
                                .class("actions")
                                .child(
                                    el("button")
                                        .on_click(Msg::Restore)
                                        .attr_if("disabled", "", unchanged)
                                        .text("Revert"),
                                )
                                .child(
                                    el("button")
                                        .class("primary")
                                        .on_click(Msg::Keep)
                                        .attr_if(
                                            "disabled",
                                            "",
                                            unchanged || self.draft.title.trim().is_empty(),
                                        )
                                        .text("Save entry"),
                                ),
                        ),
                ),
        )
    }
    fn update(&mut self, msg: Msg, cx: &mut Context<Msg>) {
        match msg {
            Msg::Title(s) => self.draft.title = s,
            Msg::Notes(s) => self.draft.notes = s,
            Msg::Restore => {
                self.draft.clone_from(&self.saved);
                self.revision += 1;
                cx.focus("notes");
            }
            Msg::Keep if !self.draft.title.trim().is_empty() => {
                self.saved.clone_from(&self.draft);
                self.revision += 1;
                cx.focus("notes");
            }
            Msg::Keep => {}
        }
    }
}
fn main() {
    let mut css = Stylist::new(MediaEnv {
        width: 900.,
        height: 620.,
        dark: std::env::args().skip(1).any(|s| s == "dark"),
        ..Default::default()
    });
    css.add_stylesheet(Stylesheet::parse(include_str!("shared/editing.css")));
    let mut rt = Runtime::new(Journal::default(), css, SystemText::new());
    platform::run(
        WindowOptions::new("Field journal", "dev.lattice.editing", 900, 620),
        &mut rt,
    )
    .unwrap()
}
