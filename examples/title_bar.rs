use latticeui::{
    css::sheet::{MediaEnv, Stylesheet},
    platform::{self, App, ClipboardRequest, Event, Reply, TitleBarState, WindowCommand},
    raster::{Canvas, PixelRect},
    style::cascade::Stylist,
    text::SystemText,
    ui::{Context, El, Program, Runtime, el},
};

const HEIGHT: f32 = 36.0;

#[derive(Default)]
struct TitleBar {
    state: TitleBarState,
    command: Option<WindowCommand>,
}

#[derive(Clone)]
enum Msg {
    State(TitleBarState),
    Window(WindowCommand),
}

impl TitleBar {
    fn buttons(&self, commands: &[WindowCommand]) -> El<Msg> {
        el("div").children(commands.iter().map(|&command| {
            let label = match command {
                WindowCommand::Minimize => "Minimize",
                WindowCommand::ToggleMaximize if self.state.maximized => "Restore",
                WindowCommand::ToggleMaximize => "Maximize",
                _ => "Close",
            };
            el("button")
                .key(format!("{command:?}"))
                .on_click(Msg::Window(command))
                .text(label)
        }))
    }
}

impl Program for TitleBar {
    type Msg = Msg;

    fn view(&self) -> El<Msg> {
        el("main")
            .child(
                el("header")
                    .child(self.buttons(self.state.buttons.left()))
                    .child(el("span").text("Harbour log"))
                    .child(self.buttons(self.state.buttons.right())),
            )
            .child(el("p").text(if self.state.maximized {
                "This window is maximized."
            } else {
                "Drag the title bar to move this window."
            }))
    }

    fn update(&mut self, msg: Msg, _: &mut Context<Msg>) {
        match msg {
            Msg::State(state) => self.state = state,
            Msg::Window(command) => self.command = Some(command),
        }
    }
}

struct Window(Runtime<TitleBar, SystemText>);

impl App for Window {
    fn title_bar_changed(&mut self, state: TitleBarState) {
        eprintln!(
            "maximized {}, left {:?}, right {:?}",
            state.maximized,
            state.buttons.left(),
            state.buttons.right()
        );
        let _ = self.0.sender().send(Msg::State(state));
    }

    fn drags_window(&self, x: f32, y: f32) -> bool {
        let view = self.0.view();
        y < HEIGHT
            && view.hit_test(x, y).is_none_or(|node| {
                view.doc
                    .element(node)
                    .is_none_or(|element| element.tag != "button")
            })
    }

    fn take_window_command(&mut self) -> Option<WindowCommand> {
        self.0.program.command.take()
    }

    fn system_theme_changed(&mut self, dark: bool) -> Reply {
        self.0.system_theme_changed(dark)
    }

    fn event(&mut self, event: &Event) -> Reply {
        self.0.event(event)
    }

    fn clipboard(&mut self) -> Vec<ClipboardRequest> {
        self.0.clipboard()
    }

    fn accessibility(&mut self, title: &str, full: bool) -> latticeui::accesskit::TreeUpdate {
        self.0.accessibility(title, full)
    }

    fn text_input(&mut self) -> Option<platform::ime::TextInput> {
        self.0.text_input()
    }

    fn connect(&mut self, waker: platform::Waker) {
        self.0.connect(waker)
    }

    fn shutdown(&mut self) {
        self.0.shutdown()
    }

    fn frame_deadline(&mut self) -> Option<std::time::Instant> {
        self.0.frame_deadline()
    }

    fn task_deadline(&self) -> Option<std::time::Instant> {
        self.0.task_deadline()
    }

    fn tick(&mut self, now: std::time::Instant) -> Reply {
        self.0.tick(now)
    }

    fn wake(&mut self) -> Option<std::time::Instant> {
        self.0.wake()
    }

    fn draw(&mut self, canvas: &mut Canvas) -> Vec<PixelRect> {
        self.0.draw(canvas)
    }

    fn prepare(
        &mut self,
        surface: latticeui::raster::SurfaceInfo,
    ) -> Option<latticeui::view::PreparedFrame<'_>> {
        self.0.prepare(surface)
    }
}

fn main() {
    let (width, height) = (640, 400);
    let mut stylist = Stylist::new(MediaEnv {
        width: width as f32,
        height: height as f32,
        ..MediaEnv::default()
    });
    stylist.add_stylesheet(Stylesheet::parse(include_str!("shared/title_bar.css")));
    let options =
        platform::WindowOptions::new("Harbour log", "dev.lattice.title-bar", width, height);
    let mut window = Window(Runtime::new(
        TitleBar::default(),
        stylist,
        SystemText::new(),
    ));
    if let Err(e) = platform::run(options, &mut window) {
        eprintln!("title bar: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use WindowCommand::{Close, Minimize, ToggleMaximize};
    use latticeui::{
        layout::FixedAdvance,
        platform::{Button, WindowButtons},
        style::value::Rgba,
    };

    #[test]
    fn a_held_button_that_goes_away_does_not_press_the_one_that_takes_its_place() {
        let mut stylist = Stylist::new(MediaEnv {
            width: 640.0,
            height: 400.0,
            ..MediaEnv::default()
        });
        stylist.add_stylesheet(Stylesheet::parse(include_str!("shared/title_bar.css")));
        let mut bar = Runtime::new(TitleBar::default(), stylist, FixedAdvance);
        let mut canvas = Canvas::new(640, 400, 1.0, Rgba::WHITE);
        let mut show = |bar: &mut Runtime<_, _>, left: &[WindowCommand]| {
            let state = TitleBarState {
                buttons: WindowButtons::new(left.iter().copied(), []),
                ..TitleBarState::default()
            };
            assert!(bar.sender().send(Msg::State(state)).is_ok());
            bar.tick(std::time::Instant::now());
            bar.draw(&mut canvas);
        };
        let hold = |bar: &mut Runtime<TitleBar, _>, x: f32| {
            bar.event(&Event::PointerMoved { x, y: 18.0 });
            bar.event(&Event::PointerButton {
                button: Button::Left,
                pressed: true,
            });
        };
        let release = |bar: &mut Runtime<TitleBar, _>| {
            bar.event(&Event::PointerButton {
                button: Button::Left,
                pressed: false,
            });
            bar.program.command.take()
        };

        show(&mut bar, &[Close, Minimize, ToggleMaximize]);
        let minimize = (0..640)
            .map(|x| x as f32)
            .find(|&x| {
                hold(&mut bar, x);
                release(&mut bar) == Some(Minimize)
            })
            .unwrap();
        hold(&mut bar, minimize);
        show(&mut bar, &[Close, ToggleMaximize]);
        assert_eq!(release(&mut bar), None);
        hold(&mut bar, minimize);
        assert_eq!(release(&mut bar), Some(ToggleMaximize));
    }
}
