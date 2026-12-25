use super::{App, Event, TitleBarState, WindowButtons, WindowCommand};

const DOUBLE_CLICK_MS: u32 = 400;
const DOUBLE_CLICK_DISTANCE: f32 = 5.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Support {
    pub minimize: bool,
    pub maximize: bool,
    pub title_bar: bool,
}

fn drawn(names: &str) -> impl Iterator<Item = WindowCommand> {
    names.split(',').filter_map(|name| match name.trim() {
        "minimize" => Some(WindowCommand::Minimize),
        "maximize" => Some(WindowCommand::ToggleMaximize),
        "close" => Some(WindowCommand::Close),
        _ => None,
    })
}

pub(super) fn parse_layout(text: &str) -> Option<WindowButtons> {
    let nothing_drawn =
        |name: &str| matches!(name.trim(), "" | "appmenu" | "icon" | "menu" | "spacer");
    match text.split_once(':') {
        Some((left, right)) if !right.contains(':') => {
            Some(WindowButtons::new(drawn(left), drawn(right)))
        }
        None if text.split(',').all(nothing_drawn) => Some(WindowButtons::new([], [])),
        _ => None,
    }
}

pub(super) fn window_buttons(layout: Option<WindowButtons>, support: Support) -> WindowButtons {
    if support.title_bar {
        return WindowButtons::new([], []);
    }
    let layout = layout.unwrap_or_default();
    let works = |button: &WindowCommand| match button {
        WindowCommand::Minimize => support.minimize,
        WindowCommand::ToggleMaximize => support.maximize,
        _ => true,
    };
    WindowButtons::new(
        layout.left().iter().copied().filter(works),
        layout.right().iter().copied().filter(works),
    )
}

pub(super) struct Notice(Option<TitleBarState>);

impl Default for Notice {
    fn default() -> Self {
        Self(Some(TitleBarState::default()))
    }
}

impl Notice {
    pub(super) fn stale(&self, state: TitleBarState) -> bool {
        self.0 != Some(state)
    }

    pub(super) fn tell(&mut self, app: &mut dyn App, state: TitleBarState) -> bool {
        let stale = self.stale(state);
        if stale {
            app.title_bar_changed(state);
            self.0 = Some(state);
        }
        stale
    }

    pub(super) fn forget(&mut self) {
        self.0 = None;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Grab {
    Move,
    ToggleMaximize,
}

#[derive(Default)]
pub(super) struct Drag {
    pointer: Option<(f32, f32)>,
    last: Option<(u32, f32, f32)>,
    held: bool,
}

impl Drag {
    pub(super) fn track(&mut self, event: &Event) {
        match *event {
            Event::PointerMoved { x, y } => self.pointer = Some((x, y)),
            Event::PointerLeft => self.pointer = None,
            _ => {}
        }
    }

    pub(super) fn press(
        &mut self,
        time: u32,
        maximize: bool,
        drags_window: impl FnOnce(f32, f32) -> bool,
    ) -> Option<Grab> {
        let at = self.pointer.filter(|&(x, y)| drags_window(x, y));
        self.held = at.is_some();
        let last = std::mem::replace(&mut self.last, at.map(|(x, y)| (time, x, y)));
        let (x, y) = at?;
        let double = last.is_some_and(|(then, left, top)| {
            time.wrapping_sub(then) <= DOUBLE_CLICK_MS
                && (x - left).abs() <= DOUBLE_CLICK_DISTANCE
                && (y - top).abs() <= DOUBLE_CLICK_DISTANCE
        });
        if double && maximize {
            self.last = None;
            return Some(Grab::ToggleMaximize);
        }
        Some(Grab::Move)
    }

    pub(super) fn release(&mut self) -> bool {
        std::mem::take(&mut self.held)
    }

    pub(super) fn forget(&mut self) {
        self.last = None;
    }
}

#[cfg(test)]
mod tests {
    use super::WindowCommand::{Close, Minimize, ToggleMaximize};
    use super::*;
    use crate::platform::{Button, ClipboardRequest, Reply};

    fn buttons(left: &[WindowCommand], right: &[WindowCommand]) -> WindowButtons {
        WindowButtons::new(left.iter().copied(), right.iter().copied())
    }

    #[test]
    fn layouts_follow_the_desktop_and_malformed_ones_are_refused() {
        let gnome = Some(buttons(&[], &[Close]));
        let all = Some(WindowButtons::default());
        let none = Some(buttons(&[], &[]));
        for (text, expected) in [
            ("appmenu:close", gnome),
            ("appmenu:minimize,maximize,close", all),
            (":minimize,maximize,close", all),
            (
                "close,minimize,maximize:",
                Some(buttons(&[Close, Minimize, ToggleMaximize], &[])),
            ),
            (
                "close:maximize,minimize",
                Some(buttons(&[Close], &[ToggleMaximize, Minimize])),
            ),
            ("icon,menu:minimize,maximize,spacer,close", all),
            (" close , : minimize ", Some(buttons(&[Close], &[Minimize]))),
            (
                ":close,close,close,close,minimize",
                Some(buttons(&[], &[Close, Minimize])),
            ),
            ("close:close,minimize", Some(buttons(&[Close], &[Minimize]))),
            (":sticky,close,Minimize", gnome),
            (":", none),
            ("", none),
            ("appmenu", none),
            ("appmenu:", none),
            ("appmenu:none", none),
            ("minimize,maximize,close", None),
            ("close", None),
            ("nonsense", None),
            ("close:minimize:maximize", None),
            ("::", None),
            (":close:", None),
        ] {
            assert_eq!(parse_layout(text), expected, "{text:?}");
        }
        assert_eq!(parse_layout(&":close,".repeat(10_000)), None);
        assert_eq!(
            parse_layout(&format!(":{}", "close,".repeat(10_000))),
            gnome
        );
    }

    #[test]
    fn buttons_need_a_desktop_that_supports_them_and_draws_none_itself() {
        let desktop = |minimize, maximize, title_bar| Support {
            minimize,
            maximize,
            title_bar,
        };
        let left = "close,minimize,maximize:";
        for (layout, support, expected) in [
            (None, desktop(true, true, false), WindowButtons::default()),
            (
                None,
                desktop(false, true, false),
                buttons(&[], &[ToggleMaximize, Close]),
            ),
            (
                None,
                desktop(true, false, false),
                buttons(&[], &[Minimize, Close]),
            ),
            (None, desktop(false, false, false), buttons(&[], &[Close])),
            (
                Some("appmenu:close"),
                desktop(true, true, false),
                buttons(&[], &[Close]),
            ),
            (
                Some(left),
                desktop(true, true, false),
                buttons(&[Close, Minimize, ToggleMaximize], &[]),
            ),
            (
                Some(left),
                desktop(false, true, false),
                buttons(&[Close, ToggleMaximize], &[]),
            ),
            (
                Some(left),
                desktop(false, false, false),
                buttons(&[Close], &[]),
            ),
            (
                Some("minimize:maximize"),
                desktop(false, false, false),
                buttons(&[], &[]),
            ),
            (Some(":"), desktop(true, true, false), buttons(&[], &[])),
            (
                Some("close"),
                desktop(false, true, false),
                buttons(&[], &[ToggleMaximize, Close]),
            ),
            (None, desktop(true, true, true), buttons(&[], &[])),
            (Some(left), desktop(true, false, true), buttons(&[], &[])),
        ] {
            let shown = window_buttons(layout.and_then(parse_layout), support);
            assert_eq!(shown, expected, "{layout:?} {support:?}");
        }
    }

    #[derive(Default)]
    struct Probe(Vec<TitleBarState>);

    impl App for Probe {
        fn title_bar_changed(&mut self, state: TitleBarState) {
            self.0.push(state);
        }

        fn event(&mut self, _: &Event) -> Reply {
            unreachable!()
        }

        fn draw(&mut self, _: &mut crate::raster::Canvas) -> Vec<crate::raster::PixelRect> {
            unreachable!()
        }

        fn clipboard(&mut self) -> Vec<ClipboardRequest> {
            unreachable!()
        }

        fn accessibility(&mut self, _: &str, _: bool) -> accesskit::TreeUpdate {
            unreachable!()
        }

        fn text_input(&mut self) -> Option<crate::platform::ime::TextInput> {
            unreachable!()
        }

        fn tick(&mut self, _: std::time::Instant) -> Reply {
            unreachable!()
        }

        fn wake(&mut self) -> Option<std::time::Instant> {
            unreachable!()
        }
    }

    #[test]
    fn the_app_hears_each_change_once_and_again_after_a_session_reset() {
        let mut app = Probe::default();
        let mut notice = Notice::default();
        let usual = TitleBarState::default();
        let maximized = TitleBarState {
            maximized: true,
            ..usual
        };
        assert!(!notice.stale(usual));
        assert!(!notice.tell(&mut app, usual));
        assert!(notice.stale(maximized));
        assert!(notice.tell(&mut app, maximized));
        assert!(!notice.stale(maximized));
        assert!(!notice.tell(&mut app, maximized));
        assert_eq!(app.0, [maximized]);

        notice.forget();
        assert!(notice.stale(maximized));
        assert!(notice.tell(&mut app, maximized));
        assert!(!notice.tell(&mut app, maximized));
        assert_eq!(app.0, [maximized, maximized]);

        notice.forget();
        assert!(notice.tell(&mut app, usual));
        assert_eq!(app.0, [maximized, maximized, usual]);
    }

    fn at(x: f32, y: f32) -> Drag {
        let mut drag = Drag::default();
        drag.track(&Event::PointerMoved { x, y });
        drag
    }

    fn header(_: f32, y: f32) -> bool {
        y < 36.0
    }

    #[test]
    fn a_second_press_toggles_maximize_only_when_it_is_close_and_supported() {
        for (time, to, maximize, expected) in [
            (1_400, (104.0, 16.0), true, Grab::ToggleMaximize),
            (1_401, (100.0, 20.0), true, Grab::Move),
            (1_100, (106.0, 20.0), true, Grab::Move),
            (1_100, (100.0, 26.0), true, Grab::Move),
            (1_100, (100.0, 20.0), false, Grab::Move),
            (900, (100.0, 20.0), true, Grab::Move),
        ] {
            let mut drag = at(100.0, 20.0);
            assert_eq!(drag.press(1_000, maximize, header), Some(Grab::Move));
            drag.track(&Event::PointerLeft);
            drag.track(&Event::PointerMoved { x: to.0, y: to.1 });
            assert_eq!(
                drag.press(time, maximize, header),
                Some(expected),
                "{time} {to:?} {maximize}"
            );
        }

        let mut drag = at(100.0, 20.0);
        assert_eq!(drag.press(u32::MAX - 50, true, header), Some(Grab::Move));
        assert_eq!(drag.press(50, true, header), Some(Grab::ToggleMaximize));
        assert_eq!(drag.press(90, true, header), Some(Grab::Move));
        drag.forget();
        assert_eq!(drag.press(130, true, header), Some(Grab::Move));
    }

    #[test]
    fn a_press_the_window_takes_never_leaves_the_app_holding_a_button() {
        let mut drag = at(100.0, 20.0);
        assert!(!drag.release());
        assert_eq!(drag.press(1_000, true, header), Some(Grab::Move));
        assert!(drag.release(), "the app never saw the press");
        assert!(!drag.release());

        assert_eq!(drag.press(2_000, true, header), Some(Grab::Move));
        drag.track(&Event::PointerMoved { x: 100.0, y: 80.0 });
        assert_eq!(drag.press(2_100, true, header), None);
        assert!(!drag.release(), "the app saw this press");
        drag.track(&Event::PointerMoved { x: 100.0, y: 20.0 });
        assert_eq!(drag.press(2_200, true, header), Some(Grab::Move));

        drag.track(&Event::PointerLeft);
        assert_eq!(drag.press(2_300, true, |_, _| unreachable!()), None);
        drag.track(&Event::PointerButton {
            button: Button::Left,
            pressed: true,
        });
        assert_eq!(drag.press(2_400, true, |_, _| unreachable!()), None);
    }
}
