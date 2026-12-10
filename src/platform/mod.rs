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
