use latticeui::{
    css::sheet::{MediaEnv, Stylesheet},
    platform::{self, Key, KeyEvent, WindowOptions},
    style::cascade::Stylist,
    text::SystemText,
    ui::{Context, El, Program, ResetSender, Runtime, el},
};
use std::time::Duration;

#[derive(Default)]
struct Journal {
    title: String,
    draft: Option<String>,
    confirming: bool,
    ended: bool,
    reset_after: Option<Duration>,
}

#[derive(Clone)]
enum Msg {
    Edit,
    Change(String),
    Cancel,
    Keep,
    Discard,
    Save,
    End,
    Start,
}

fn shortcut(event: &KeyEvent) -> Option<Msg> {
    (event.pressed
        && !event.repeat
        && event.modifiers.ctrl
        && matches!(event.key, Key::Char('l' | 'L')))
    .then_some(Msg::End)
}

impl Journal {
    fn arm(&self, signal: ResetSender<Msg>) {
        if let Some(delay) = self.reset_after {
            std::thread::spawn(move || {
                std::thread::sleep(delay);
                let _ = signal.send(Msg::End);
            });
        }
    }

    fn editor(&self, draft: &str) -> El<Msg> {
        el("section")
            .key("editor")
            .modal("heading", "name", "rename", Msg::Cancel)
            .on_key(shortcut)
            .child(
                el("article")
                    .child(el("h2").id("heading").text("Rename journal"))
                    .child(el("label").attr("for", "name").text("Journal name"))
                    .child(
                        el("input")
                            .id("name")
                            .attr("aria-label", "Journal name")
                            .attr("value", draft)
                            .attr("maxlength", "160")
                            .on_input(Msg::Change)
                            .on_key(|e| {
                                (e.pressed && !e.repeat && e.key == Key::Enter).then_some(Msg::Save)
                            }),
                    )
                    .child(
                        el("footer")
                            .child(
                                el("button")
                                    .id("cancel")
                                    .on_click(Msg::Cancel)
                                    .text("Cancel"),
                            )
                            .child(
                                el("button")
                                    .class("primary")
                                    .attr_if("disabled", "", draft.trim().is_empty())
                                    .on_click(Msg::Save)
                                    .text("Save"),
                            ),
                    ),
            )
    }

    fn confirmation(&self) -> El<Msg> {
        el("section")
            .key("confirm")
            .class("top")
            .modal("question", "keep", "name", Msg::Keep)
            .on_key(shortcut)
            .child(
                el("article")
                    .child(el("h2").id("question").text("Discard changes?"))
                    .child(el("p").text("The journal will keep its original name."))
                    .child(
                        el("footer")
                            .child(el("button").on_click(Msg::Discard).text("Discard"))
                            .child(
                                el("button")
                                    .id("keep")
                                    .class("primary")
                                    .on_click(Msg::Keep)
                                    .text("Keep editing"),
                            ),
                    ),
            )
    }
}

impl Program for Journal {
    type Msg = Msg;
    fn view(&self) -> El<Msg> {
        if self.ended {
            return el("main").child(el("h1").text("Session ended")).child(
                el("button")
                    .id("restart")
                    .class("primary")
                    .on_click(Msg::Start)
                    .text("Start a new session"),
            );
        }
        el("main")
            .on_key(shortcut)
            .child(el("h1").text(&self.title))
            .child(
                el("button")
                    .id("rename")
                    .class("primary")
                    .on_click(Msg::Edit)
                    .text("Rename journal"),
            )
            .child(el("button").on_click(Msg::End).text("End session"))
            .children(self.draft.as_deref().map(|d| self.editor(d)))
            .children(self.confirming.then(|| self.confirmation()))
    }
    fn update(&mut self, msg: Msg, cx: &mut Context<Msg>) {
        match msg {
            Msg::End => {
                cx.reset_session();
                *self = Self {
                    ended: true,
                    reset_after: self.reset_after,
                    ..Self::default()
                };
                cx.focus("restart");
            }
            Msg::Start if self.ended => {
                self.ended = false;
                self.arm(cx.reset_sender());
                self.title = "New journal".into();
                cx.focus("rename");
            }
            Msg::Edit => self.draft = Some(self.title.clone()),
            Msg::Change(s) => self.draft = Some(s),
            Msg::Cancel if self.draft.as_ref().is_some_and(|s| s != &self.title) => {
                self.confirming = true
            }
            Msg::Keep => self.confirming = false,
            Msg::Discard | Msg::Cancel => {
                self.confirming = false;
                self.draft = None;
            }
            Msg::Save if self.draft.as_ref().is_some_and(|d| !d.trim().is_empty()) => {
                self.title = self.draft.take().unwrap().trim().to_owned();
            }
            _ => {}
        }
    }
}

fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let mut css = Stylist::new(MediaEnv {
        width: 560.,
        height: 420.,
        dark: args.iter().any(|a| a == "dark"),
        ..Default::default()
    });
    css.add_stylesheet(Stylesheet::parse(include_str!("shared/dialog.css")));
    let mut runtime = Runtime::new(
        Journal {
            title: "Northern coast".into(),
            reset_after: args
                .iter()
                .find_map(|s| s.strip_prefix("--reset-after=")?.parse::<u32>().ok())
                .map(|seconds| Duration::from_secs(seconds.into())),
            ..Journal::default()
        },
        css,
        SystemText::new(),
    );
    runtime.program.arm(runtime.reset_sender());
    platform::run(
        WindowOptions::new("Field journal", "dev.lattice.dialog", 560, 420),
        &mut runtime,
    )
    .unwrap();
}
