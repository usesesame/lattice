use crate::platform::{
    Button, Event, Key, KeyEvent, Modifiers,
    ime::{self, ImeEvent, Preedit},
};
use crate::secret::Secret;
use winit::event::{Ime, MouseButton, MouseScrollDelta, WindowEvent};
use winit::keyboard::{Key as NativeKey, NamedKey};

#[derive(Default)]
pub(super) struct Moves(Option<(f32, f32)>);

impl Moves {
    pub(super) fn before(&mut self, event: &WindowEvent, scale: f64) -> Option<Event> {
        let WindowEvent::CursorMoved { position, .. } = event else {
            return self.rest();
        };
        let next = position.to_logical::<f32>(scale);
        if !next.x.is_finite() || !next.y.is_finite() {
            return None;
        }
        let (x, y) = self.0.replace((next.x, next.y))?;
        Some(Event::PointerPassed { x, y })
    }

    pub(super) fn rest(&mut self) -> Option<Event> {
        let (x, y) = self.0.take()?;
        Some(Event::PointerMoved { x, y })
    }

    pub(super) fn forget(&mut self) {
        self.0 = None;
    }
}

pub(super) fn button(button: MouseButton) -> Button {
    match button {
        MouseButton::Left => Button::Left,
        MouseButton::Right => Button::Right,
        MouseButton::Middle => Button::Middle,
        MouseButton::Back => Button::Other(4),
        MouseButton::Forward => Button::Other(5),
        MouseButton::Other(n) => Button::Other(n.into()),
    }
}

pub(super) fn scroll(delta: MouseScrollDelta, scale: f32) -> Option<Event> {
    let (dx, dy, notched) = match delta {
        MouseScrollDelta::LineDelta(x, y) => (-x * 48., -y * 48., true),
        MouseScrollDelta::PixelDelta(p) => (-p.x as f32 / scale, -p.y as f32 / scale, false),
    };
    if !dx.is_finite() || !dy.is_finite() {
        return None;
    }
    let (dx, dy) = (dx.clamp(-960., 960.), dy.clamp(-960., 960.));
    Some(if notched {
        Event::Wheel { dx, dy }
    } else {
        Event::Scroll { dx, dy }
    })
}

fn key_name(key: NativeKey<&str>) -> Key {
    match key {
        NativeKey::Character(" ") => Key::Space,
        NativeKey::Character(s) => s.chars().next().map(Key::Char).unwrap_or(Key::Other(0)),
        NativeKey::Named(n) => match n {
            NamedKey::ContextMenu => Key::Menu,
            NamedKey::F10 => Key::F10,
            NamedKey::Enter => Key::Enter,
            NamedKey::Tab => Key::Tab,
            NamedKey::Backspace => Key::Backspace,
            NamedKey::Delete => Key::Delete,
            NamedKey::Escape => Key::Escape,
            NamedKey::ArrowLeft => Key::Left,
            NamedKey::ArrowRight => Key::Right,
            NamedKey::ArrowUp => Key::Up,
            NamedKey::ArrowDown => Key::Down,
            NamedKey::Home => Key::Home,
            NamedKey::End => Key::End,
            NamedKey::PageUp => Key::PageUp,
            NamedKey::PageDown => Key::PageDown,
            NamedKey::Space => Key::Space,
            NamedKey::Insert => Key::Insert,
            _ => Key::Other(0),
        },
        _ => Key::Other(0),
    }
}

pub(super) fn shortcuts(mut m: Modifiers) -> Modifiers {
    if cfg!(target_os = "macos") && m.logo {
        m.ctrl = true;
        m.logo = false;
    }
    m
}

fn editing_key(key: Key, mut m: Modifiers, has_text: bool, mac: bool) -> (Key, Modifiers) {
    if mac && m.logo {
        if !m.alt && !m.ctrl {
            match key {
                Key::Left | Key::Right => {
                    m.logo = false;
                    return (
                        if key == Key::Left {
                            Key::Home
                        } else {
                            Key::End
                        },
                        m,
                    );
                }
                Key::Backspace | Key::Delete => return (key, m),
                _ => {}
            }
        }
        m.ctrl = true;
        m.logo = false;
    } else if mac && m.alt && !m.ctrl {
        if matches!(key, Key::Left | Key::Right | Key::Backspace | Key::Delete) {
            m.alt = false;
            m.ctrl = true;
        } else if has_text {
            m.alt = false;
        }
    } else if !mac && m.alt && m.ctrl && has_text && matches!(key, Key::Char(_)) {
        m.alt = false;
        m.ctrl = false;
    }
    (key, m)
}

pub(super) fn keyboard(
    key: NativeKey<&str>,
    text: Option<&str>,
    modified_text: Option<&str>,
    pressed: bool,
    repeat: bool,
    synthetic: bool,
    modifiers: Modifiers,
) -> Option<Event> {
    if synthetic {
        return None;
    }
    let key = key_name(key);
    let key = if cfg!(target_os = "windows")
        && matches!(key, Key::Other(_))
        && modifiers.ctrl
        && !modifiers.alt
        && !modifiers.shift
        && !modifiers.logo
    {
        match modified_text {
            Some("\x03") => Key::Char('c'),
            Some("\x16") => Key::Char('v'),
            Some("\x18") => Key::Char('x'),
            _ => key,
        }
    } else {
        key
    };
    let text = text.filter(|s| {
        pressed && !s.is_empty() && s.len() <= ime::MAX_IME_TEXT && !s.chars().any(char::is_control)
    });
    let command = modifiers.logo && !modifiers.ctrl;
    let (key, modifiers) = editing_key(key, modifiers, text.is_some(), cfg!(target_os = "macos"));
    let event = KeyEvent {
        key,
        pressed,
        repeat,
        modifiers,
        text: text
            .filter(|_| !(modifiers.ctrl || modifiers.logo || modifiers.alt))
            .map(Secret::from),
    };
    if crate::view::clipboard_key(&event).is_some()
        && (!pressed
            || repeat
            || (cfg!(target_os = "macos") && (!command || !matches!(event.key, Key::Char(_)))))
    {
        return None;
    }
    Some(Event::Key(event))
}

#[derive(Default)]
pub(super) struct Composition {
    pub field: Option<u64>,
    active: bool,
}

impl Composition {
    pub fn target(&mut self, field: Option<u64>) -> bool {
        if self.field == field {
            return false;
        }
        self.field = field;
        self.active = false;
        true
    }

    pub fn event(&mut self, ime: Ime) -> Option<Event> {
        let mut preedit = None;
        let mut commit = None;
        match ime {
            Ime::Enabled => {
                self.active = self.field.is_some();
                return None;
            }
            Ime::Disabled => {
                self.active = false;
                return Some(Event::Ime(ImeEvent::Reset));
            }
            Ime::Commit(s) => {
                let text = Secret::from(s);
                if !self.active || text.len() > ime::MAX_IME_TEXT || text.is_empty() {
                    return None;
                }
                commit = Some(text);
            }
            Ime::Preedit(s, cursor) => {
                let text = Secret::from(s);
                if !self.active {
                    return None;
                }
                if !text.is_empty() && text.len() <= ime::MAX_IME_TEXT {
                    let cursor = cursor
                        .filter(|&(a, b)| {
                            text.expose().is_char_boundary(a) && text.expose().is_char_boundary(b)
                        })
                        .map(|(a, b)| (a.min(b), a.max(b)));
                    preedit = Some(Preedit { text, cursor });
                }
            }
        }
        Some(Event::Ime(ImeEvent::Done {
            preedit,
            commit,
            delete: (0, 0),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winit::dpi::PhysicalPosition;
    use winit::event::{DeviceId, ElementState, TouchPhase};

    fn cursor(x: f64) -> WindowEvent {
        WindowEvent::CursorMoved {
            device_id: DeviceId::dummy(),
            position: PhysicalPosition::new(x, 10.),
        }
    }

    #[test]
    fn a_waiting_move_goes_before_anything_else_and_is_never_lost() {
        let moved = |x: f32| Some(Event::PointerMoved { x, y: 5. });
        let passed = |x: f32| Some(Event::PointerPassed { x, y: 5. });
        let device_id = DeviceId::dummy();
        let button = |state| WindowEvent::MouseInput {
            device_id,
            state,
            button: MouseButton::Left,
        };
        for next in [
            button(ElementState::Pressed),
            button(ElementState::Released),
            WindowEvent::MouseWheel {
                device_id,
                delta: MouseScrollDelta::LineDelta(0., 1.),
                phase: TouchPhase::Moved,
            },
            WindowEvent::ModifiersChanged(Default::default()),
            WindowEvent::CursorLeft { device_id },
            WindowEvent::Focused(false),
            WindowEvent::CloseRequested,
            WindowEvent::RedrawRequested,
        ] {
            let mut moves = Moves::default();
            assert_eq!(moves.before(&next, 2.), None);
            assert_eq!(moves.before(&cursor(20.), 2.), None);
            assert_eq!(moves.before(&cursor(40.), 2.), passed(10.));
            assert_eq!(moves.before(&cursor(f64::NAN), 2.), None);
            assert_eq!(moves.before(&next, 2.), moved(20.), "{next:?}");
            assert_eq!(moves.before(&next, 2.), None);
            assert_eq!(moves.rest(), None);
        }
        let mut moves = Moves::default();
        moves.before(&cursor(60.), 2.);
        assert_eq!(moves.rest(), moved(30.));
        moves.before(&cursor(60.), 2.);
        moves.forget();
        assert_eq!(moves.rest(), None);
    }

    #[test]
    fn native_editing_keeps_selection_and_shortcuts_separate_from_text() {
        let command = Modifiers {
            logo: true,
            shift: true,
            ..Default::default()
        };
        let option = Modifiers {
            alt: true,
            shift: true,
            ..Default::default()
        };
        let shift = Modifiers {
            shift: true,
            ..Default::default()
        };
        let word = Modifiers {
            ctrl: true,
            ..shift
        };
        assert_eq!(
            editing_key(Key::Char('C'), command, true, true),
            (Key::Char('C'), word),
        );
        assert_eq!(
            editing_key(Key::Left, command, false, true),
            (Key::Home, shift)
        );
        assert_eq!(
            editing_key(Key::Right, command, false, true),
            (Key::End, shift)
        );
        for key in [Key::Left, Key::Right, Key::Backspace, Key::Delete] {
            assert_eq!(
                editing_key(key.clone(), option, false, true),
                (key.clone(), word)
            );
            assert_eq!(editing_key(key.clone(), word, false, false), (key, word));
        }
        assert_eq!(
            editing_key(Key::Char('ø'), option, true, true),
            (Key::Char('ø'), shift)
        );
        let chord = Modifiers {
            ctrl: true,
            ..option
        };
        assert_eq!(
            editing_key(Key::Char('@'), chord, true, false),
            (Key::Char('@'), shift)
        );
        assert_eq!(
            editing_key(Key::Char('x'), chord, true, true),
            (Key::Char('x'), chord)
        );
        let cmd_option = Modifiers {
            logo: true,
            ..option
        };
        let (_, m) = editing_key(Key::Char('x'), cmd_option, true, true);
        assert!(m.ctrl && m.alt);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn control_text_recovers_a_misidentified_shortcut_only_with_plain_ctrl() {
        let shortcut = |text, modifiers| {
            let Event::Key(key) = keyboard(
                NativeKey::Named(NamedKey::AudioVolumeDown),
                None,
                text,
                true,
                false,
                false,
                modifiers,
            )
            .unwrap() else {
                panic!()
            };
            assert!(key.text.is_none());
            crate::view::clipboard_key(&key)
        };
        let ctrl = Modifiers {
            ctrl: true,
            ..Modifiers::default()
        };
        assert!(shortcut(Some("\x03"), ctrl) == Some(crate::view::Clip::Copy));
        assert!(shortcut(None, ctrl).is_none());
        assert!(shortcut(Some("\x03"), Modifiers::default()).is_none());
        assert!(shortcut(Some("\x03"), Modifiers { alt: true, ..ctrl }).is_none());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn only_a_single_command_press_requests_a_pasteboard_transfer() {
        let command = Modifiers {
            logo: true,
            ..Default::default()
        };
        for s in ["c", "x", "v"] {
            let press = |m, down, repeat, synthetic| {
                keyboard(
                    NativeKey::Character(s),
                    Some(s),
                    None,
                    down,
                    repeat,
                    synthetic,
                    m,
                )
            };
            let Some(Event::Key(key)) = press(command, true, false, false) else {
                panic!()
            };
            assert!(key.text.is_none() && crate::view::clipboard_key(&key).is_some());
            assert!(press(command, true, true, false).is_none());
            assert!(press(command, false, false, false).is_none());
            assert!(press(command, true, false, true).is_none());
            assert!(
                press(
                    Modifiers {
                        ctrl: true,
                        ..command
                    },
                    true,
                    false,
                    false
                )
                .is_none()
            );
        }
    }

    #[test]
    fn text_and_shortcuts_respect_the_input_boundary() {
        let key = |s, synthetic, ctrl| {
            keyboard(
                NativeKey::Character(s),
                Some(s),
                None,
                true,
                false,
                synthetic,
                Modifiers {
                    ctrl,
                    ..Default::default()
                },
            )
        };
        for c in ["x", "c", "v"] {
            let shortcut = key(c, false, true);
            assert_eq!(shortcut.is_some(), cfg!(target_os = "windows"));
            if let Some(Event::Key(key)) = shortcut {
                assert!(key.text.is_none());
            }
            assert!(key(c, true, true).is_none());
        }
        assert!(key("t", true, true).is_none());
        let Some(Event::Key(shortcut)) = key("t", false, true) else {
            panic!()
        };
        assert!(shortcut.text.is_none());
        let event = key("fictional", false, false).unwrap();
        assert!(!format!("{event:?}").contains("fictional"));
        let Event::Key(typed) = event else { panic!() };
        assert_eq!(typed.text.unwrap().expose(), "fictional");
    }

    #[test]
    fn only_a_current_enabled_field_receives_composition() {
        let mut input = Composition::default();
        input.event(Ime::Enabled);
        assert!(input.event(Ime::Commit("old".into())).is_none());
        input.target(Some(1));
        input.event(Ime::Enabled);
        assert!(
            input
                .event(Ime::Commit("x".repeat(ime::MAX_IME_TEXT + 1)))
                .is_none()
        );
        let Some(Event::Ime(ImeEvent::Done {
            preedit: Some(p), ..
        })) = input.event(Ime::Preedit("é".into(), Some((1, 2))))
        else {
            panic!()
        };
        assert_eq!(p.cursor, None);
        assert!(input.event(Ime::Commit("fictional".into())).is_some());
        input.target(Some(2));
        assert!(input.event(Ime::Commit("old".into())).is_none());
        input.event(Ime::Enabled);
        input.target(None);
        assert!(input.event(Ime::Commit("late".into())).is_none());
    }
}
