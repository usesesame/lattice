use latticeui::{
    css::sheet::{MediaEnv, Stylesheet},
    platform::{self, WindowOptions},
    style::cascade::Stylist,
    svg::{Graphic, ViewBox},
    text::SystemText,
    ui::{Choice, Context, El, Picker, PickerEvent, Program, Runtime, el},
};

const STOPS: [(&str, usize); 12] = [
    ("Alder Quay", 25),
    ("Beacon Point", 40),
    ("Bell Island", 35),
    ("Bracken Pier", 50),
    ("Cedar Bay", 30),
    ("East Haven", 20),
    ("Grey Rock", 45),
    ("Heron Island", 35),
    ("Mill Creek", 25),
    ("North Head", 55),
    ("Otter Sound", 40),
    ("Willow Marsh", 30),
];

struct Sailings {
    destinations: Picker<usize>,
    days: Picker<bool>,
    stop: usize,
    weekend: bool,
}

impl Default for Sailings {
    fn default() -> Self {
        Self {
            destinations: Picker::new(
                "destination",
                "Destination",
                STOPS.iter().enumerate().map(|(i, &(name, _))| {
                    if i == 3 {
                        Choice::new(i, "Bracken Pier, closed").disabled(true)
                    } else {
                        Choice::new(i, name)
                    }
                }),
            ),
            days: Picker::new(
                "days",
                "Service",
                [
                    Choice::new(false, "Weekdays"),
                    Choice::new(true, "Weekends"),
                ],
            ),
            stop: 0,
            weekend: false,
        }
    }
}

#[derive(Clone)]
enum Msg {
    Destination(PickerEvent),
    Day(PickerEvent),
}

fn field(id: &str, label: &str, trigger: El<Msg>) -> El<Msg> {
    let arrow = Graphic::new(ViewBox::new(0., 0., 16., 16.).unwrap())
        .path("M2 5L8 11L14 5L12.5 3.5L8 8L3.5 3.5Z")
        .unwrap();
    el("div")
        .class("field")
        .child(el("label").attr("for", id).text(label))
        .child(trigger.child(el("svg").attr("aria-hidden", "true").graphic(arrow.into())))
}

fn time(minutes: usize) -> String {
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

impl Program for Sailings {
    type Msg = Msg;
    fn view(&self) -> El<Msg> {
        let stop = self.destinations.view(Some(&self.stop), Msg::Destination);
        let day = self.days.view(Some(&self.weekend), Msg::Day);
        let (name, minutes) = STOPS[self.stop];
        let departures = if self.weekend {
            [510, 660, 810, 960, 1110]
        } else {
            [405, 495, 690, 915, 1050]
        };
        let controls = el("section")
            .child(el("h1").text("Harbour ferries"))
            .child(el("p").text("From West Quay"))
            .child(field("destination", "Destination", stop.trigger))
            .child(field("days", "Service", day.trigger));
        let header = el("div")
            .class("row heading")
            .child(el("span").text("Departs"))
            .child(el("span").text("Arrives"))
            .child(el("span").text("Pier"));
        let board = el("article")
            .attr("aria-label", "Sailings")
            .child(el("h2").text(name))
            .child(el("p").text(format!("{minutes} minutes by ferry")))
            .child(header)
            .children(departures.into_iter().enumerate().map(|(i, t)| {
                let depart = t + self.stop * 5;
                el("div")
                    .class("row")
                    .child(el("strong").text(time(depart)))
                    .child(el("span").text(time(depart + minutes)))
                    .child(el("span").text((1 + (i + self.stop) % 3).to_string()))
            }));
        el("main")
            .child(controls)
            .child(board)
            .children(stop.popup)
            .children(day.popup)
    }

    fn update(&mut self, msg: Msg, cx: &mut Context<Msg>) {
        match msg {
            Msg::Destination(e) => {
                if let Some(next) = self.destinations.update(e, cx) {
                    self.stop = next;
                }
            }
            Msg::Day(e) => {
                if let Some(next) = self.days.update(e, cx) {
                    self.weekend = next;
                }
            }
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
    css.add_stylesheet(Stylesheet::parse(include_str!("shared/picker.css")));
    let mut rt = Runtime::new(Sailings::default(), css, SystemText::new());
    platform::run(
        WindowOptions::new("Harbour ferries", "dev.lattice.picker", 900, 540),
        &mut rt,
    )
    .unwrap()
}
