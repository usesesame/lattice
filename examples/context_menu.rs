use latticeui::{
    css::sheet::{MediaEnv, Stylesheet},
    platform::WindowOptions,
    style::cascade::Stylist,
    text::SystemText,
    ui::{Anchor, Context, El, Program, el, run},
    view::ContextRequest,
};

#[derive(Default)]
struct Notes {
    open: Option<ContextRequest>,
    pinned: bool,
    archived: bool,
}
#[derive(Clone)]
enum Msg {
    Open(ContextRequest),
    Pin,
    Archive,
    Close,
}
impl Program for Notes {
    type Msg = Msg;
    fn view(&self) -> El<Msg> {
        let mut page = el("main")
            .child(el("h1").text("Notes"))
            .child(el("p").text("Right-click the note, hold it, or focus it and press Shift+F10."))
            .child(
                el("button")
                    .id("note")
                    .on_context(Msg::Open)
                    .on_click(Msg::Pin)
                    .child(el("span").text(if self.archived {
                        "Archived field notes"
                    } else if self.pinned {
                        "Pinned field notes"
                    } else {
                        "Field notes"
                    })),
            );
        if let Some(request) = self.open {
            page = page.child(
                el("div")
                    .id("actions")
                    .attr("role", "menu")
                    .attr("aria-label", "Note actions")
                    .overlay(Anchor::Context(request), Msg::Close)
                    .child(
                        el("button")
                            .id("pin")
                            .attr("role", "menuitemcheckbox")
                            .attr("aria-checked", &self.pinned.to_string())
                            .on_click(Msg::Pin)
                            .text(if self.pinned { "Unpin" } else { "Pin" }),
                    )
                    .child(
                        el("button")
                            .attr("role", "menuitem")
                            .on_click(Msg::Archive)
                            .text(if self.archived { "Restore" } else { "Archive" }),
                    ),
            );
        }
        page
    }
    fn update(&mut self, msg: Msg, cx: &mut Context<Msg>) {
        self.open = None;
        match msg {
            Msg::Open(r) => {
                self.open = Some(r);
                cx.focus("pin");
            }
            Msg::Close => {}
            Msg::Pin => self.pinned = !self.pinned,
            Msg::Archive => self.archived = !self.archived,
        }
    }
}
fn main() {
    let mut stylist = Stylist::new(MediaEnv {
        width: 560.,
        height: 360.,
        ..Default::default()
    });
    stylist.add_stylesheet(Stylesheet::parse("
        main{box-sizing:border-box;padding:28px;background:#f4f4ef;color:#20382c;font:16px sans-serif;height:100vh}
        h1{font-size:28px} p{margin:12px 0 24px}
        button{display:flex;align-items:center;padding:0 12px;width:100%;height:44px;background:white;border-radius:8px;color:inherit}
        button:hover,button:focus-visible{background:#d9e8d9}
        button:focus-visible{outline:2px solid #296849;outline-offset:-2px}
        #actions{width:180px;background:white;padding:6px;border-radius:12px;box-shadow:0 5px 16px #0003}
    "));
    run(
        Notes::default(),
        stylist,
        SystemText::new(),
        WindowOptions {
            title: "Notes".into(),
            app_id: "dev.lattice.notes".into(),
            width: 560,
            height: 360,
        },
    )
    .expect("Wayland window");
}
