#[cfg(target_os = "linux")]
mod access;
pub mod ime;
#[cfg(target_os = "linux")]
mod settings;
#[cfg(target_os = "linux")]
pub mod transfer;
#[cfg(target_os = "linux")]
mod wayland;
#[cfg(target_os = "linux")]
mod xkb;

use crate::raster::Canvas;
use crate::secret::Secret;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Modifiers {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub logo: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Key {
    Enter,
    Tab,
    Backspace,
    Delete,
    Escape,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    Space,
    Insert,
    Char(char),
    Other(u32),
}

#[derive(Clone, PartialEq)]
pub struct KeyEvent {
    pub key: Key,
    pub pressed: bool,
    pub repeat: bool,
    pub text: Option<crate::secret::Secret>,
    pub modifiers: Modifiers,
}

impl std::fmt::Debug for KeyEvent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let key: &dyn std::fmt::Debug = match &self.key {
            Key::Char(_) => &"Char(..)",
            other => other,
        };
        f.debug_struct("KeyEvent")
            .field("key", key)
            .field("pressed", &self.pressed)
            .field("repeat", &self.repeat)
            .field("text", &self.text.as_ref().map(|_| ".."))
            .field("modifiers", &self.modifiers)
            .finish()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
    Middle,
    Other(u32),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Resized { width: f32, height: f32, scale: f32 },
    PointerMoved { x: f32, y: f32 },
    PointerLeft,
    PointerButton { button: Button, pressed: bool },
    Scroll { dx: f32, dy: f32 },
    Key(KeyEvent),
    Modifiers(Modifiers),
    Focus(bool),
    CloseRequested,
    Pasted(Secret),
    Access(AccessRequest),
    Ime(ime::ImeEvent),
    Settings(Settings),
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Settings {
    pub reduced_motion: bool,
    pub blink: crate::motion::blink::BlinkSettings,
}

pub const MAX_ACCESS_VALUE: usize = 64 * 1024;

#[derive(Clone, PartialEq)]
pub enum AccessAction {
    Click,
    Focus,
    ScrollIntoView,
    SetValue(Secret),
    SetSelection {
        anchor: (u64, usize),
        focus: (u64, usize),
    },
}

#[derive(Clone, PartialEq)]
pub struct AccessRequest {
    pub target: u64,
    pub action: AccessAction,
}

impl std::fmt::Debug for AccessRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let action: &dyn std::fmt::Debug = match &self.action {
            AccessAction::Click => &"Click",
            AccessAction::Focus => &"Focus",
            AccessAction::ScrollIntoView => &"ScrollIntoView",
            AccessAction::SetValue(_) => &"SetValue(..)",
            AccessAction::SetSelection { .. } => &"SetSelection",
        };
        f.debug_struct("AccessRequest")
            .field("target", &self.target)
            .field("action", action)
            .finish()
    }
}

fn wipe(text: Box<str>) {
    use zeroize::Zeroize;
    let mut bytes = text.into_boxed_bytes();
    bytes.zeroize();
}

pub fn access_request(request: accesskit::ActionRequest) -> Option<AccessRequest> {
    use accesskit::{Action as A, ActionData};
    let accesskit::ActionRequest {
        action,
        target_tree,
        target_node,
        data,
    } = request;
    let value = match data {
        Some(ActionData::Value(text)) => {
            let fits = text.len() <= MAX_ACCESS_VALUE;
            let secret = fits.then(|| Secret::from(&*text));
            wipe(text);
            Some(secret)
        }
        Some(ActionData::SetTextSelection(s)) => {
            if target_tree != accesskit::TreeId::ROOT || action != A::SetTextSelection {
                return None;
            }
            return Some(AccessRequest {
                target: target_node.0,
                action: AccessAction::SetSelection {
                    anchor: (s.anchor.node.0, s.anchor.character_index),
                    focus: (s.focus.node.0, s.focus.character_index),
                },
            });
        }
        Some(ActionData::ScrollHint(_)) if action == A::ScrollIntoView => None,
        Some(_) => return None,
        None => None,
    };
    if target_tree != accesskit::TreeId::ROOT {
        return None;
    }
    let action = match (action, value) {
        (A::Click, None) => AccessAction::Click,
        (A::Focus, None) => AccessAction::Focus,
        (A::ScrollIntoView, None) => AccessAction::ScrollIntoView,
        (A::SetValue, Some(Some(v))) => AccessAction::SetValue(v),
        _ => return None,
    };
    Some(AccessRequest {
        target: target_node.0,
        action,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Cursor {
    #[default]
    Default,
    Pointer,
    Text,
    NotAllowed,
    Grab,
    Move,
}

impl Cursor {
    pub fn from_css(value: &str) -> Cursor {
        match value {
            "pointer" => Cursor::Pointer,
            "text" => Cursor::Text,
            "not-allowed" => Cursor::NotAllowed,
            "grab" => Cursor::Grab,
            "move" => Cursor::Move,
            _ => Cursor::Default,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Reply {
    pub redraw: bool,
    pub close: bool,
    pub cursor: Option<Cursor>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ClipboardRequest {
    Copy {
        text: Secret,
        sensitive: bool,
        clear_after: Option<Duration>,
    },
    Paste,
}

pub trait App {
    fn event(&mut self, event: &Event) -> Reply;
    fn draw(&mut self, canvas: &mut Canvas) -> Vec<crate::raster::PixelRect>;
    fn clipboard(&mut self) -> Vec<ClipboardRequest>;
    fn accessibility(&mut self, title: &str, full: bool) -> accesskit::TreeUpdate;
    fn text_input(&mut self) -> Option<ime::TextInput>;
    fn tick(&mut self, now: std::time::Instant);
    fn wake(&mut self) -> Option<std::time::Instant>;
}

#[derive(Clone, Debug)]
pub struct WindowOptions {
    pub title: String,
    pub app_id: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug)]
pub struct PlatformError(pub String);

impl std::fmt::Display for PlatformError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for PlatformError {}

pub fn run(options: WindowOptions, app: &mut dyn App) -> Result<(), PlatformError> {
    #[cfg(target_os = "linux")]
    {
        wayland::run(options, app)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (options, app);
        Err(PlatformError(
            "no window backend for this platform yet".into(),
        ))
    }
}
