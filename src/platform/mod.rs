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
    Menu,
    F10,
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
    TouchDown { id: i32, x: f32, y: f32 },
    TouchMoved { id: i32, x: f32, y: f32 },
    TouchUp { id: i32 },
    TouchCancel,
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
    ShowContextMenu,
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
            AccessAction::ShowContextMenu => &"ShowContextMenu",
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
        (A::ShowContextMenu, None) => AccessAction::ShowContextMenu,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum RendererChoice {
    #[default]
    Auto,
    Gpu,
    Cpu,
}

impl RendererChoice {
    pub fn parse(value: Option<&str>) -> RendererChoice {
        let Some(raw) = value else {
            return RendererChoice::Auto;
        };
        let trimmed = raw.trim();
        if trimmed.eq_ignore_ascii_case("gpu") {
            RendererChoice::Gpu
        } else if trimmed.eq_ignore_ascii_case("cpu") {
            RendererChoice::Cpu
        } else {
            RendererChoice::Auto
        }
    }

    pub fn from_env() -> RendererChoice {
        Self::parse(std::env::var("LATTICE_RENDERER").ok().as_deref())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectedRenderer {
    Gpu,
    Cpu,
}

pub enum PresenterChoice<G, C, E> {
    Gpu(G),
    Cpu { presenter: C, fallback: Option<E> },
}

impl<G, C, E> PresenterChoice<G, C, E> {
    pub fn selected(&self) -> SelectedRenderer {
        match self {
            PresenterChoice::Gpu(_) => SelectedRenderer::Gpu,
            PresenterChoice::Cpu { .. } => SelectedRenderer::Cpu,
        }
    }
}

pub fn select_presenter<G, C, E>(
    choice: RendererChoice,
    try_gpu: impl FnOnce() -> Result<G, E>,
    make_cpu: impl FnOnce() -> C,
) -> PresenterChoice<G, C, E> {
    match choice {
        RendererChoice::Cpu => PresenterChoice::Cpu {
            presenter: make_cpu(),
            fallback: None,
        },
        RendererChoice::Auto | RendererChoice::Gpu => match try_gpu() {
            Ok(gpu) => PresenterChoice::Gpu(gpu),
            Err(reason) => PresenterChoice::Cpu {
                presenter: make_cpu(),
                fallback: Some(reason),
            },
        },
    }
}

#[derive(Clone)]
pub struct Waker(std::sync::Arc<dyn Fn() + Send + Sync>);

impl Waker {
    pub fn wake(&self) {
        (self.0)()
    }
}

pub trait App {
    fn event(&mut self, event: &Event) -> Reply;
    fn draw(&mut self, canvas: &mut Canvas) -> Vec<crate::raster::PixelRect>;
    fn prepare(
        &mut self,
        _surface: crate::raster::SurfaceInfo,
    ) -> Option<crate::view::PreparedFrame<'_>> {
        None
    }
    fn clipboard(&mut self) -> Vec<ClipboardRequest>;
    fn accessibility(&mut self, title: &str, full: bool) -> accesskit::TreeUpdate;
    fn text_input(&mut self) -> Option<ime::TextInput>;
    fn connect(&mut self, _waker: Waker) {}
    fn shutdown(&mut self) {}
    fn frame_deadline(&mut self) -> Option<std::time::Instant> {
        self.wake()
    }
    fn task_deadline(&self) -> Option<std::time::Instant> {
        None
    }
    fn tick(&mut self, now: std::time::Instant) -> Reply;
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
        let result = wayland::run(options, app);
        app.shutdown();
        result
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (options, app);
        Err(PlatformError(
            "no window backend for this platform yet".into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renderer_choice_parses_env_values_deterministically() {
        assert_eq!(RendererChoice::parse(None), RendererChoice::Auto);
        assert_eq!(RendererChoice::parse(Some("")), RendererChoice::Auto);
        assert_eq!(RendererChoice::parse(Some("auto")), RendererChoice::Auto);
        assert_eq!(RendererChoice::parse(Some(" AUTO ")), RendererChoice::Auto);
        assert_eq!(RendererChoice::parse(Some("gpu")), RendererChoice::Gpu);
        assert_eq!(RendererChoice::parse(Some("  GpU\n")), RendererChoice::Gpu);
        assert_eq!(RendererChoice::parse(Some("cpu")), RendererChoice::Cpu);
        assert_eq!(RendererChoice::parse(Some("\tCPU ")), RendererChoice::Cpu);
        assert_eq!(RendererChoice::parse(Some("vulkan")), RendererChoice::Auto);
        assert_eq!(RendererChoice::parse(Some("invalid")), RendererChoice::Auto);
    }

    #[test]
    fn renderer_selection_skips_gpu_for_cpu_and_falls_back_on_gpu_failure() {
        let mut gpu_attempts = 0usize;
        let cpu_only = select_presenter(
            RendererChoice::Cpu,
            || {
                gpu_attempts += 1;
                Ok::<&str, &str>("gpu")
            },
            || "shm",
        );
        assert_eq!(gpu_attempts, 0);
        assert_eq!(cpu_only.selected(), SelectedRenderer::Cpu);
        assert!(matches!(
            cpu_only,
            PresenterChoice::Cpu {
                presenter: "shm",
                fallback: None
            }
        ));

        let auto_ok = select_presenter(
            RendererChoice::Auto,
            || {
                gpu_attempts += 1;
                Ok::<&str, &str>("gpu")
            },
            || "shm",
        );
        assert_eq!(gpu_attempts, 1);
        assert_eq!(auto_ok.selected(), SelectedRenderer::Gpu);
        assert!(matches!(auto_ok, PresenterChoice::Gpu("gpu")));

        let auto_fallback = select_presenter(
            RendererChoice::Auto,
            || {
                gpu_attempts += 1;
                Err::<&str, &str>("no adapter")
            },
            || "shm",
        );
        assert_eq!(gpu_attempts, 2);
        assert_eq!(auto_fallback.selected(), SelectedRenderer::Cpu);
        assert!(matches!(
            auto_fallback,
            PresenterChoice::Cpu {
                presenter: "shm",
                fallback: Some("no adapter")
            }
        ));

        let gpu_fallback = select_presenter(
            RendererChoice::Gpu,
            || {
                gpu_attempts += 1;
                Err::<&str, &str>("surface failed")
            },
            || "shm",
        );
        assert_eq!(gpu_attempts, 3);
        assert_eq!(gpu_fallback.selected(), SelectedRenderer::Cpu);
        assert!(matches!(
            gpu_fallback,
            PresenterChoice::Cpu {
                presenter: "shm",
                fallback: Some("surface failed")
            }
        ));
    }
}
