use latticeui::{
    css::sheet::{MediaEnv, Stylesheet},
    platform::{self, WindowOptions},
    style::cascade::Stylist,
    text::SystemText,
    ui::{Context, El, Program, Runtime, el},
};

#[derive(PartialEq)]
struct Reading {
    size: u8,
    serif: bool,
    spacing: bool,
    byline: bool,
}

impl Default for Reading {
    fn default() -> Self {
        Self {
            size: 18,
            serif: true,
            spacing: false,
            byline: true,
        }
    }
}

#[derive(Clone)]
enum Msg {
    Size(String),
    Serif(bool),
    Spacing,
    Byline,
    Reset,
}

impl Program for Reading {
    type Msg = Msg;
    fn view(&self) -> El<Msg> {
        let typeface = |name: &str, serif: bool| {
            el("label")
                .class("choice")
                .child(
                    el("input")
                        .radio("typeface", self.serif == serif)
                        .on_click(Msg::Serif(serif)),
                )
                .child(el("span").text(name))
        };
        let controls = el("section")
            .attr("aria-label", "Reading preferences")
            .child(el("h1").text("Reading preferences"))
            .child(
                el("div")
                    .class("row")
                    .child(el("label").attr("for", "size").text("Text size"))
                    .child(
                        el("output")
                            .attr("for", "size")
                            .text(format!("{} px", self.size)),
                    ),
            )
            .child(
                el("input")
                    .id("size")
                    .range(14., 28., 1., self.size.into())
                    .on_input(Msg::Size),
            )
            .child(
                el("div")
                    .class("group")
                    .attr("role", "radiogroup")
                    .attr("aria-label", "Typeface")
                    .child(el("strong").text("Typeface"))
                    .child(typeface("Serif", true))
                    .child(typeface("Sans serif", false)),
            )
            .child(
                el("label")
                    .class("row line")
                    .child(el("span").text("Extra line spacing"))
                    .child(el("input").switch(self.spacing).on_click(Msg::Spacing)),
            )
            .child(
                el("label")
                    .class("choice")
                    .child(
                        el("input")
                            .checkbox(self.byline, false)
                            .on_click(Msg::Byline),
                    )
                    .child(el("span").text("Show author")),
            )
            .child(
                el("button")
                    .attr_if("disabled", "", *self == Reading::default())
                    .on_click(Msg::Reset)
                    .text("Restore defaults"),
            );
        let article=el("article").class_if("sans",!self.serif).attr("aria-label","Reading sample")
            .child(el("h2").text("The early ferry"))
            .children(self.byline.then(||el("p").key("author").class("author").text("By Alma Reed")))
            .child(el("div").key("body").class("copy").style(&format!("font-size:{}px;line-height:{}",self.size,if self.spacing{"1.9"}else{"1.45"}))
                .child(el("p").text("At six the ferry slips away from the pier. The baker is already on board, carrying two warm loaves in a paper bag."))
                .child(el("p").text("We take our coffee outside. By the time the sun reaches the rooftops, the island is close enough to hear the gulls.")));
        el("main").child(controls).child(article)
    }

    fn update(&mut self, msg: Msg, _: &mut Context<Msg>) {
        match msg {
            Msg::Size(s) => {
                if let Ok(n @ 14..=28) = s.parse() {
                    self.size = n;
                }
            }
            Msg::Serif(b) => self.serif = b,
            Msg::Spacing => self.spacing = !self.spacing,
            Msg::Byline => self.byline = !self.byline,
            Msg::Reset => *self = Self::default(),
        }
    }
}

fn main() {
    let mut css = Stylist::new(MediaEnv {
        width: 900.,
        height: 540.,
        dark: std::env::args().skip(1).any(|s| s == "dark"),
        ..Default::default()
    });
    css.add_stylesheet(Stylesheet::parse(include_str!("shared/controls.css")));
    let mut rt = Runtime::new(Reading::default(), css, SystemText::new());
    platform::run(
        WindowOptions::new("Reading preferences", "dev.lattice.controls", 900, 540),
        &mut rt,
    )
    .unwrap()
}
