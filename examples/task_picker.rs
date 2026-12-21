use latticeui::css::sheet::{MediaEnv, Stylesheet};
use latticeui::platform::{
    self, App, ClipboardRequest, Event, Key, KeyEvent, Reply, WindowOptions,
};
use latticeui::raster::{Canvas, PixelRect};
use latticeui::secret::Secret;
use latticeui::style::cascade::Stylist;
use latticeui::text::SystemText;
use latticeui::ui::{
    Child, Context, El, Program, RowHeight, Runtime, TimerId, el, memo, virtual_list,
};

use std::rc::Rc;

const CSS: &str = r#"
* { box-sizing: border-box; }
:root {
  --bg: #f6f4ef;
  --surface: #ffffff;
  --line: #e2dcd2;
  --text: #221f1a;
  --muted: #6f675c;
  --accent: #2f6b56;
  --accent-soft: #e4f0eb;
  --font-ui: system-ui, sans-serif;
  background-color: var(--bg);
  color: var(--text);
  font-family: var(--font-ui);
  font-size: 14px;
  line-height: 1.4;
}
@media (prefers-color-scheme: dark) {
  :root {
    --bg: #171512;
    --surface: #221f1b;
    --line: #353029;
    --text: #eee8de;
    --muted: #a49a8c;
    --accent: #77b39b;
    --accent-soft: #20342c;
  }
}
html, body { margin: 0; height: 100%; }
.shell { display: grid; grid-template-columns: 360px minmax(0, 1fr); height: 100%; }
.pane { display: flex; flex-direction: column; min-height: 0; border-right: 1px solid var(--line); padding: 16px; gap: 12px; background-color: var(--surface); }
.header { display: flex; align-items: baseline; justify-content: space-between; gap: 8px; }
h1 { margin: 0; font-size: 18px; font-weight: 700; }
.meta { color: var(--muted); font-size: 12px; }
.search { width: 100%; border: 1px solid var(--line); border-radius: 8px; padding: 8px 10px; color: var(--text); background-color: var(--bg); }
.search:focus { border-color: var(--accent); outline: none; }
.list { display: grid; grid-template-columns: minmax(0, 1fr); gap: 4px; flex: 1; min-height: 0; overflow-y: auto; align-content: start; }
.task-row { display: flex; align-items: center; justify-content: space-between; gap: 10px; width: 100%; height: 48px; padding: 0 12px; border: 1px solid transparent; border-radius: 8px; background-color: transparent; color: var(--text); cursor: pointer; text-align: left; content-visibility: auto; contain-intrinsic-size: auto 48px; }
.task-row:hover:not(.selected) { background-color: var(--bg); }
.task-row.selected { background-color: var(--accent-soft); border-color: var(--accent); }
.task-row:focus-visible { outline: 2px solid var(--accent); outline-offset: 1px; }
.task-title { overflow: hidden; white-space: nowrap; text-overflow: ellipsis; font-weight: 600; flex: 1; min-width: 0; }
.task-tag { font-size: 12px; color: var(--muted); flex-shrink: 0; }
.detail { padding: 24px 28px; display: flex; flex-direction: column; gap: 14px; min-width: 0; }
.detail h2 { margin: 0; font-size: 22px; }
.card { background-color: var(--surface); border: 1px solid var(--line); border-radius: 10px; padding: 16px; display: flex; flex-direction: column; gap: 10px; }
.actions { display: flex; gap: 8px; }
.btn { border: 1px solid var(--line); border-radius: 8px; padding: 7px 12px; background-color: var(--bg); color: var(--text); cursor: pointer; font-weight: 600; }
.btn:hover { border-color: var(--accent); }
.btn:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; }
@media (max-width: 640px) { .shell { grid-template-columns: minmax(0, 1fr); grid-template-rows: minmax(0, 1fr) auto; } .detail { padding: 12px 16px; max-height: 320px; overflow-y: auto; } }
"#;

const AREAS: [&str; 6] = ["Layout", "Style", "Paint", "Raster", "Access", "Input"];
const STATUSES: [&str; 3] = ["Open", "Review", "Done"];

#[derive(Clone, Debug)]
struct Task {
    id: usize,
    title: Rc<str>,
    area: &'static str,
    status_idx: usize,
}

#[derive(Clone, Debug)]
enum Msg {
    Query(String),
    Filter,
    Select(usize),
    CycleStatus,
    Passphrase(Secret),
    Blur,
}

struct TaskPicker {
    tasks: Rc<Vec<Task>>,
    shown: Rc<Vec<usize>>,
    debounce: Option<TimerId>,
    query: String,
    selected: usize,
    passphrase: Secret,
}

impl TaskPicker {
    fn with_count(count: usize) -> Self {
        let tasks: Vec<Task> = (0..count)
            .map(|i| Task {
                id: i,
                title: Rc::from(format!(
                    "Task {:04}: {} slice {}",
                    i + 1,
                    AREAS[i % AREAS.len()],
                    (i / AREAS.len()) + 1
                )),
                area: AREAS[i % AREAS.len()],
                status_idx: i % STATUSES.len(),
            })
            .collect();
        let shown: Vec<usize> = (0..count).collect();
        TaskPicker {
            tasks: Rc::new(tasks),
            shown: Rc::new(shown),
            debounce: None,
            query: String::new(),
            selected: 0,
            passphrase: Secret::new(),
        }
    }

    fn refilter(&mut self) {
        let q = self.query.trim().to_ascii_lowercase();
        let mut shown = Vec::new();
        for (i, t) in self.tasks.iter().enumerate() {
            if q.is_empty()
                || t.title.to_ascii_lowercase().contains(&q)
                || t.area.to_ascii_lowercase().contains(&q)
            {
                shown.push(i);
            }
        }
        self.shown = Rc::new(shown);
        if !self.shown.is_empty() && !self.shown.contains(&self.selected) {
            self.selected = self.shown[0];
        }
    }

    fn row(task: &Task, idx: usize, selected: bool) -> Child<Msg> {
        let id = task.id;
        let status_idx = task.status_idx;
        let title = Rc::clone(&task.title);
        let key = format!("task-{id}");
        let dep = (id, status_idx, selected);
        memo(key.clone(), dep, move || {
            let status = STATUSES[status_idx];
            el("button")
                .key(key)
                .class("task-row")
                .class_if("selected", selected)
                .attr("type", "button")
                .attr("aria-current", if selected { "true" } else { "false" })
                .on_click(Msg::Select(idx))
                .child(el("span").class("task-title").text(&*title))
                .child(el("span").class("task-tag").text(status))
        })
    }
}

fn escape_blur(event: &KeyEvent) -> Option<Msg> {
    (event.key == Key::Escape).then_some(Msg::Blur)
}

impl Program for TaskPicker {
    type Msg = Msg;

    fn view(&self) -> El<Msg> {
        let count_text = format!("{} of {}", self.shown.len(), self.tasks.len());
        let detail = if let Some(task) = self.tasks.get(self.selected) {
            el("section")
                .class("detail")
                .child(el("h2").text(&*task.title))
                .child(
                    el("div")
                        .class("card")
                        .child(el("div").class("meta").text(format!("Area: {}", task.area)))
                        .child(
                            el("div")
                                .class("meta")
                                .text(format!("Status: {}", STATUSES[task.status_idx])),
                        )
                        .child(
                            el("div").class("actions").child(
                                el("button")
                                    .class("btn")
                                    .attr("type", "button")
                                    .on_click(Msg::CycleStatus)
                                    .text("Advance status"),
                            ),
                        ),
                )
                .child(
                    el("div")
                        .class("card")
                        .child(
                            el("div")
                                .class("meta")
                                .text("Sensitive input example using zeroized Secret storage"),
                        )
                        .child(
                            el("input")
                                .id("passphrase")
                                .class("search")
                                .attr("type", "password")
                                .attr("aria-label", "Test passphrase")
                                .attr("placeholder", "Fictional passphrase")
                                .secret_value(&self.passphrase)
                                .on_secret_input(Msg::Passphrase),
                        )
                        .child(el("div").class("meta").text(format!(
                            "Passphrase length: {} bytes",
                            self.passphrase.len()
                        ))),
                )
        } else {
            el("section")
                .class("detail")
                .child(el("h2").text("No tasks"))
        };

        let tasks = self.tasks.clone();
        let selected = self.selected;
        let shown = self.shown.clone();
        let keys = shown.clone();
        let positions = shown.clone();
        el("div")
            .class("shell")
            .child(
                el("aside")
                    .class("pane")
                    .child(
                        el("div")
                            .class("header")
                            .child(el("h1").text("Lattice Tasks"))
                            .child(el("span").class("meta").text(count_text)),
                    )
                    .child(
                        el("input")
                            .id("search")
                            .class("search")
                            .attr("type", "search")
                            .attr("aria-label", "Filter tasks")
                            .attr("placeholder", "Filter by title or area")
                            .attr("value", &self.query)
                            .on_key(escape_blur)
                            .on_input(Msg::Query),
                    )
                    .child(
                        virtual_list(shown.len(), RowHeight::Fixed(48.0), move |i| {
                            let idx = shown[i];
                            Self::row(&tasks[idx], idx, idx == selected)
                        })
                        .list_keys(
                            move |i| keys[i],
                            move |key| positions.binary_search(&key).ok(),
                        )
                        .class("list")
                        .attr("aria-label", "Task list"),
                    ),
            )
            .child(detail)
    }

    fn update(&mut self, msg: Msg, cx: &mut Context<Self::Msg>) {
        match msg {
            Msg::Query(q) => {
                self.query = q;
                if let Some(old) = self.debounce.take() {
                    cx.cancel(old);
                }
                self.debounce = cx
                    .after(std::time::Duration::from_millis(150), Msg::Filter)
                    .ok();
                if self.debounce.is_none() {
                    self.refilter();
                }
            }
            Msg::Filter => {
                self.debounce = None;
                self.refilter();
            }
            Msg::Select(idx) => {
                if idx < self.tasks.len() {
                    self.selected = idx;
                }
            }
            Msg::CycleStatus => {
                if let Some(t) = Rc::make_mut(&mut self.tasks).get_mut(self.selected) {
                    t.status_idx = (t.status_idx + 1) % STATUSES.len();
                }
            }
            Msg::Passphrase(secret) => {
                self.passphrase = secret;
            }
            Msg::Blur => cx.blur(),
        }
    }
}

struct PickerApp {
    follow_system: bool,
    runtime: Runtime<TaskPicker, SystemText>,
}

impl App for PickerApp {
    fn system_theme_changed(&mut self, dark: bool) -> Reply {
        if self.follow_system {
            self.runtime.system_theme_changed(dark)
        } else {
            Reply::default()
        }
    }

    fn event(&mut self, event: &Event) -> Reply {
        if let Event::Key(key) = event
            && key.pressed
            && !key.repeat
            && !key.modifiers.alt
            && key.modifiers.ctrl
            && matches!(key.key, Key::Char('t' | 'T'))
        {
            self.follow_system = false;
            let dark = !self.runtime.view().stylist.env.dark;
            return self.runtime.system_theme_changed(dark);
        }
        self.runtime.event(event)
    }

    fn cut_selection(
        &mut self,
        key: &platform::KeyEvent,
        write: &mut dyn FnMut(&latticeui::secret::Secret) -> bool,
    ) -> Reply {
        self.runtime.cut_selection(key, write)
    }

    fn clipboard(&mut self) -> Vec<ClipboardRequest> {
        self.runtime.clipboard()
    }

    fn accessibility(&mut self, title: &str, full: bool) -> latticeui::accesskit::TreeUpdate {
        self.runtime.accessibility(title, full)
    }

    fn text_input(&mut self) -> Option<platform::ime::TextInput> {
        self.runtime.text_input()
    }

    fn connect(&mut self, waker: platform::Waker) {
        self.runtime.connect(waker)
    }

    fn shutdown(&mut self) {
        self.runtime.shutdown()
    }

    fn frame_deadline(&mut self) -> Option<std::time::Instant> {
        self.runtime.frame_deadline()
    }
    fn task_deadline(&self) -> Option<std::time::Instant> {
        self.runtime.task_deadline()
    }

    fn tick(&mut self, now: std::time::Instant) -> Reply {
        self.runtime.tick(now)
    }

    fn wake(&mut self) -> Option<std::time::Instant> {
        self.runtime.wake()
    }

    fn draw(&mut self, canvas: &mut Canvas) -> Vec<PixelRect> {
        self.runtime.draw(canvas)
    }

    fn prepare(
        &mut self,
        surface: latticeui::raster::SurfaceInfo,
    ) -> Option<latticeui::view::PreparedFrame<'_>> {
        self.runtime.prepare(surface)
    }
}

fn main() {
    let theme = std::env::args().nth(1);
    let dark = theme.as_deref() == Some("dark");
    let mut stylist = Stylist::new(MediaEnv {
        width: 960.0,
        height: 640.0,
        dark,
        ..MediaEnv::default()
    });
    let sheet = Stylesheet::parse(CSS);
    for w in &sheet.warnings {
        eprintln!("css warning: {w}");
    }
    stylist.add_stylesheet(sheet);
    let mut app = PickerApp {
        follow_system: !matches!(theme.as_deref(), Some("light" | "dark")),
        runtime: Runtime::new(TaskPicker::with_count(2_000), stylist, SystemText::new()),
    };
    let options = WindowOptions::new("Lattice Tasks", "dev.lattice.tasks", 960, 640);
    if let Err(e) = platform::run(options, &mut app) {
        eprintln!("window failed: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use latticeui::layout::FixedAdvance;
    use latticeui::style::value::Rgba;

    #[test]
    fn screen_reader_can_advance_a_task_and_identify_the_password_field() {
        use latticeui::accesskit::Role;
        use platform::{AccessAction, AccessRequest};

        let mut stylist = Stylist::new(MediaEnv {
            width: 960.,
            height: 640.,
            ..Default::default()
        });
        stylist.add_stylesheet(Stylesheet::parse(CSS));
        let mut rt = Runtime::new(TaskPicker::with_count(10), stylist, FixedAdvance);
        let mut canvas = Canvas::new(960, 640, 1.0, Rgba::WHITE);
        rt.draw(&mut canvas);
        let full = rt.accessibility("Lattice Tasks", true);
        let named = |text| {
            full.nodes
                .iter()
                .find(|(_, n)| n.label() == Some(text))
                .unwrap()
        };
        let (_, password) = named("Test passphrase");
        assert_eq!(password.role(), Role::PasswordInput);
        assert!(password.value().is_none());
        let (button, node) = named("Advance status");
        assert_eq!(node.role(), Role::Button);
        assert!(
            full.nodes
                .iter()
                .any(|(_, n)| n.value() == Some("Status: Open"))
        );
        let reply = rt.event(&Event::Access(AccessRequest {
            target: button.0,
            action: AccessAction::Click,
        }));
        assert!(reply.redraw);
        rt.draw(&mut canvas);
        let changed = rt.accessibility("Lattice Tasks", false);
        assert!(
            changed
                .nodes
                .iter()
                .any(|(_, n)| n.value() == Some("Status: Review"))
        );
    }

    #[test]
    fn native_theme_repaints_once_and_respects_a_manual_choice() {
        let mut stylist = Stylist::new(MediaEnv {
            width: 960.,
            height: 640.,
            ..Default::default()
        });
        stylist.add_stylesheet(Stylesheet::parse(CSS));
        let mut app = PickerApp {
            follow_system: true,
            runtime: Runtime::new(TaskPicker::with_count(10), stylist, SystemText::new()),
        };
        let mut canvas = Canvas::new(960, 640, 1.0, Rgba::WHITE);
        app.draw(&mut canvas);
        let light = canvas.pixel(955, 635);
        assert!(app.system_theme_changed(true).redraw);
        assert!(!app.system_theme_changed(true).redraw);
        app.draw(&mut canvas);
        assert_ne!(canvas.pixel(955, 635), light);
        let toggle = |repeat| {
            Event::Key(KeyEvent {
                key: Key::Char('t'),
                pressed: true,
                repeat,
                text: None,
                modifiers: platform::Modifiers {
                    ctrl: true,
                    ..Default::default()
                },
            })
        };
        assert!(app.event(&toggle(false)).redraw);
        app.event(&toggle(true));
        assert!(!app.system_theme_changed(true).redraw);
        app.draw(&mut canvas);
        assert_eq!(canvas.pixel(955, 635), light);
        assert!(!app.runtime.view().stylist.env.dark);
    }

    #[test]
    fn task_picker_renders_filters_and_cycles_without_css_warnings() {
        let sheet = Stylesheet::parse(CSS);
        assert!(sheet.warnings.is_empty(), "{:?}", sheet.warnings);
        let mut stylist = Stylist::new(MediaEnv {
            width: 960.0,
            height: 640.0,
            ..MediaEnv::default()
        });
        stylist.add_stylesheet(sheet);
        let mut rt = Runtime::new(TaskPicker::with_count(200), stylist, FixedAdvance);
        let mut canvas = Canvas::new(960, 640, 1.0, Rgba::WHITE);
        assert!(!rt.view_mut().draw(&mut canvas).is_empty());
        assert!(rt.view_mut().draw(&mut canvas).is_empty());

        let mut cx = Context::default();
        rt.program.update(Msg::Select(1), &mut cx);
        assert_eq!(rt.program.selected, 1);
        rt.program.update(Msg::CycleStatus, &mut cx);
        assert_eq!(rt.program.tasks[1].status_idx, 2);
        rt.sender().send(Msg::Query("paint".into())).unwrap();
        rt.advance(std::time::Duration::ZERO);
        rt.sender().send(Msg::Query("raster".into())).unwrap();
        rt.advance(std::time::Duration::from_millis(100));
        rt.advance(std::time::Duration::from_millis(50));
        assert_eq!(rt.program.shown.len(), 200);
        rt.advance(std::time::Duration::from_millis(100));
        assert!(
            rt.program
                .shown
                .iter()
                .all(|&i| rt.program.tasks[i].area == "Raster")
        );
        assert!(rt.program.shown.len() < 200 && !rt.program.shown.is_empty());
    }
}
