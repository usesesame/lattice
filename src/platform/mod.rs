#[cfg(target_os = "linux")]
mod access;
#[cfg(any(target_os = "windows", target_os = "macos", test))]
#[cfg_attr(target_os = "linux", allow(dead_code))]
mod frames;
pub mod ime;
#[cfg(target_os = "linux")]
mod last_input;
#[cfg(any(target_os = "macos", test))]
mod macos_settings;
#[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
mod panel;
#[cfg(any(target_os = "windows", target_os = "macos", test))]
mod paste;
pub mod session;
#[cfg(target_os = "linux")]
mod settings;
pub mod shell;
#[cfg(target_os = "linux")]
mod title_bar;
#[cfg(target_os = "linux")]
pub mod transfer;
#[cfg(target_os = "linux")]
mod wayland;
#[cfg(target_os = "linux")]
mod x11;
#[cfg(target_os = "linux")]
mod xkb;

#[cfg(target_os = "linux")]
pub use last_input::LastInput;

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
    PointerPassed { x: f32, y: f32 },
    PointerLeft,
    TouchDown { id: i32, x: f32, y: f32 },
    TouchMoved { id: i32, x: f32, y: f32 },
    TouchUp { id: i32 },
    TouchCancel,
    PointerButton { button: Button, pressed: bool },
    Scroll { dx: f32, dy: f32 },
    Wheel { dx: f32, dy: f32 },
    Key(KeyEvent),
    Modifiers(Modifiers),
    Focus(bool),
    CloseRequested,
    Pasted(Secret),
    Access(AccessRequest),
    Ime(ime::ImeEvent),
    Settings(Settings),
    Shell(shell::ShellEvent),
}

impl Event {
    pub(crate) fn interrupts_paste(&self) -> bool {
        matches!(
            self,
            Self::Key(KeyEvent { pressed: true, .. })
                | Self::PointerButton { pressed: true, .. }
                | Self::TouchDown { .. }
                | Self::TouchCancel
                | Self::Focus(false)
                | Self::CloseRequested
                | Self::Access(_)
                | Self::Ime(_)
                | Self::Shell(_)
        )
    }

    pub fn is_session_input(&self) -> bool {
        match self {
            Self::Resized { .. } | Self::Settings(_) | Self::Focus(_) | Self::CloseRequested => {
                false
            }
            Self::Shell(event) => event.is_session_input(),
            _ => true,
        }
    }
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
    Increment,
    Decrement,
    SetNumericValue(f64),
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
            AccessAction::Increment => &"Increment",
            AccessAction::Decrement => &"Decrement",
            AccessAction::SetNumericValue(_) => &"SetNumericValue(..)",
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
        Some(ActionData::NumericValue(v))
            if action == A::SetValue && target_tree == accesskit::TreeId::ROOT && v.is_finite() =>
        {
            return Some(AccessRequest {
                target: target_node.0,
                action: AccessAction::SetNumericValue(v),
            });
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
        (A::Increment, None) => AccessAction::Increment,
        (A::Decrement, None) => AccessAction::Decrement,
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
    ColResize,
    RowResize,
    NwseResize,
    NeswResize,
}

impl Cursor {
    pub fn from_css(value: &str) -> Cursor {
        match value {
            "pointer" => Cursor::Pointer,
            "text" => Cursor::Text,
            "not-allowed" => Cursor::NotAllowed,
            "grab" => Cursor::Grab,
            "move" => Cursor::Move,
            "col-resize" => Cursor::ColResize,
            "row-resize" => Cursor::RowResize,
            "nwse-resize" => Cursor::NwseResize,
            "nesw-resize" => Cursor::NeswResize,
            _ => Cursor::Default,
        }
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn merge_moves(events: &mut [Event]) {
    for next in 1..events.len() {
        if let (Event::PointerMoved { x, y }, Event::PointerMoved { .. }) =
            (&events[next - 1], &events[next])
        {
            events[next - 1] = Event::PointerPassed { x: *x, y: *y };
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Reply {
    pub session_reset: bool,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameBackend {
    Vulkan,
    DirectX12,
    Metal,
    Cpu,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TitleBar {
    pub height: u16,
    pub button_width: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowCommand {
    Minimize,
    ToggleMaximize,
    Hide,
    ShowAndFocus,
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowButtons {
    order: [WindowCommand; 3],
    left: usize,
    shown: usize,
}

impl WindowButtons {
    pub fn new(
        left: impl IntoIterator<Item = WindowCommand>,
        right: impl IntoIterator<Item = WindowCommand>,
    ) -> Self {
        let mut buttons = Self {
            order: [WindowCommand::Close; 3],
            left: 0,
            shown: 0,
        };
        left.into_iter().for_each(|button| buttons.push(button));
        buttons.left = buttons.shown;
        right.into_iter().for_each(|button| buttons.push(button));
        buttons
    }

    pub fn left(&self) -> &[WindowCommand] {
        &self.order[..self.left]
    }

    pub fn right(&self) -> &[WindowCommand] {
        &self.order[self.left..self.shown]
    }

    fn push(&mut self, button: WindowCommand) {
        let drawn = matches!(
            button,
            WindowCommand::Minimize | WindowCommand::ToggleMaximize | WindowCommand::Close
        );
        if drawn && !self.order[..self.shown].contains(&button) {
            self.order[self.shown] = button;
            self.shown += 1;
        }
    }
}

impl Default for WindowButtons {
    fn default() -> Self {
        Self::new(
            [],
            [
                WindowCommand::Minimize,
                WindowCommand::ToggleMaximize,
                WindowCommand::Close,
            ],
        )
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TitleBarState {
    pub maximized: bool,
    pub hovered: Option<WindowCommand>,
    pub buttons: WindowButtons,
}

pub trait App {
    fn windows_icon_resource(&self) -> Option<u16> {
        None
    }
    fn clipboard_written(&mut self, _success: bool) {}
    fn copies_in_background(&mut self, _available: bool) {}
    fn windows_title_bar(&self) -> Option<TitleBar> {
        None
    }
    fn excluded_from_capture(&self) -> bool {
        false
    }
    fn title_bar_changed(&mut self, _state: TitleBarState) {}
    fn drags_window(&self, _x: f32, _y: f32) -> bool {
        false
    }
    fn take_window_command(&mut self) -> Option<WindowCommand> {
        None
    }
    fn system_theme_changed(&mut self, _dark: bool) -> Reply {
        Reply::default()
    }
    fn presented(&mut self, _backend: FrameBackend) {}
    fn event(&mut self, event: &Event) -> Reply;
    fn draw(&mut self, canvas: &mut Canvas) -> Vec<crate::raster::PixelRect>;
    fn prepare(
        &mut self,
        _surface: crate::raster::SurfaceInfo,
    ) -> Option<crate::view::PreparedFrame<'_>> {
        None
    }
    fn cut_selection(&mut self, _key: &KeyEvent, _write: &mut dyn FnMut(&Secret) -> bool) -> Reply {
        Reply::default()
    }
    fn clipboard(&mut self) -> Vec<ClipboardRequest>;
    fn accessibility(&mut self, title: &str, full: bool) -> accesskit::TreeUpdate;
    fn text_input(&mut self) -> Option<ime::TextInput>;
    fn session_monitor(&self) -> Option<&session::Monitor> {
        None
    }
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

#[derive(Clone, Debug, Default)]
pub struct WindowOptions {
    pub title: String,
    pub app_id: String,
    pub width: u32,
    pub height: u32,
    pub start_minimized: bool,
    pub panel: bool,
}

impl WindowOptions {
    pub fn new(
        title: impl Into<String>,
        app_id: impl Into<String>,
        width: u32,
        height: u32,
    ) -> Self {
        Self {
            title: title.into(),
            app_id: app_id.into(),
            width,
            height,
            start_minimized: false,
            panel: false,
        }
    }
}

#[derive(Debug)]
pub struct PlatformError(pub String);

impl std::fmt::Display for PlatformError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for PlatformError {}

#[cfg(any(feature = "gpu", all(test, target_os = "linux")))]
#[allow(dead_code)]
enum GpuPrepareStep<'a> {
    Skip,
    Empty,
    Fallback,
    Render(&'a crate::paint::DisplayList),
}

#[cfg(any(feature = "gpu", all(test, target_os = "linux")))]
fn prepare_for_gpu<'a>(
    app: &'a mut dyn App,
    surface_info: crate::raster::SurfaceInfo,
    retry_unchanged: bool,
) -> GpuPrepareStep<'a> {
    let Some(prepared) = app.prepare(surface_info) else {
        return GpuPrepareStep::Fallback;
    };
    match prepared {
        crate::view::PreparedFrame::Empty => GpuPrepareStep::Empty,
        crate::view::PreparedFrame::Unchanged { display_list, .. } if retry_unchanged => {
            GpuPrepareStep::Render(display_list)
        }
        crate::view::PreparedFrame::Unchanged { .. } => GpuPrepareStep::Skip,
        crate::view::PreparedFrame::Ready { display_list, .. } => {
            GpuPrepareStep::Render(display_list)
        }
    }
}

#[cfg(any(target_os = "windows", target_os = "macos", test))]
#[allow(dead_code)]
pub(crate) const DEFAULT_FRAME_INTERVAL: Duration = Duration::from_micros(16_667);

#[cfg(any(target_os = "windows", target_os = "macos", test))]
#[allow(dead_code)]
pub(crate) fn frame_interval_from_millihertz(millihertz: Option<u32>) -> Duration {
    let Some(mhz) = millihertz.filter(|&v| v > 0) else {
        return DEFAULT_FRAME_INTERVAL;
    };
    let micros = (1_000_000_000u64 / u64::from(mhz)).clamp(4_000, 33_333);
    Duration::from_micros(micros)
}

#[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos", test))]
pub(crate) fn pace_animation_deadline(
    animation: Option<std::time::Instant>,
    last_frame_start: Option<std::time::Instant>,
    interval: Duration,
) -> Option<std::time::Instant> {
    let target = animation?;
    let Some(prev) = last_frame_start else {
        return Some(target);
    };
    let floor = prev.checked_add(interval).unwrap_or(target);
    Some(target.max(floor))
}

#[cfg(any(target_os = "windows", target_os = "macos", test))]
#[allow(dead_code)]
pub(crate) fn clamped_desktop_surface(
    width: u32,
    height: u32,
    scale: f64,
) -> Result<Option<crate::raster::SurfaceInfo>, PlatformError> {
    if width == 0 || height == 0 {
        return Ok(None);
    }
    if !scale.is_finite() || scale <= 0.0 {
        return Err(PlatformError("native window: invalid display scale".into()));
    }
    let scale = scale.clamp(0.25, 8.0);
    let max_dim = 32_768u64;
    let max_pixels = 8_192u64 * 4_096u64;
    let mut w = u64::from(width).min(max_dim);
    let mut h = u64::from(height).min(max_dim);
    let pixels = w.saturating_mul(h);
    if pixels > max_pixels {
        let ratio = (max_pixels as f64 / pixels as f64).sqrt();
        w = ((w as f64 * ratio).floor() as u64).clamp(1, max_dim);
        h = ((h as f64 * ratio).floor() as u64).clamp(1, max_pixels / w);
    }
    Ok(Some(crate::raster::SurfaceInfo::new(
        w as usize,
        h as usize,
        scale as f32,
        crate::style::value::Rgba::WHITE,
    )))
}

fn requires_presented_target(e: &Event) -> bool {
    matches!(
        e,
        Event::PointerButton { .. }
            | Event::TouchDown { .. }
            | Event::TouchUp { .. }
            | Event::Access(_)
    ) || matches!(e,Event::Key(k) if matches!(k.key,Key::Enter|Key::Space|Key::Menu|Key::F10))
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
mod desktop;

#[cfg(any(target_os = "linux", test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LinuxDisplayBackend {
    Wayland,
    X11,
}

#[cfg(any(target_os = "linux", test))]
pub(crate) fn select_linux_backend(
    wayland_available: bool,
    x11_display: Option<&std::ffi::OsStr>,
) -> LinuxDisplayBackend {
    if wayland_available {
        LinuxDisplayBackend::Wayland
    } else if x11_display.is_some_and(|v| !v.is_empty()) {
        LinuxDisplayBackend::X11
    } else {
        LinuxDisplayBackend::Wayland
    }
}

#[cfg(target_os = "linux")]
fn linux_backend() -> LinuxDisplayBackend {
    let wayland_socket = std::env::var_os("WAYLAND_SOCKET").is_some_and(|v| !v.is_empty());
    let wayland_available = wayland_socket
        || (std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty())
            && wayland_client::Connection::connect_to_env().is_ok());
    let x11_display = std::env::var_os("DISPLAY");
    select_linux_backend(wayland_available, x11_display.as_deref())
}

pub fn panel_shows_what_is_behind() -> bool {
    #[cfg(target_os = "linux")]
    return linux_backend() == LinuxDisplayBackend::Wayland;
    #[cfg(not(target_os = "linux"))]
    false
}

pub fn run(options: WindowOptions, app: &mut dyn App) -> Result<(), PlatformError> {
    #[cfg(target_os = "linux")]
    let result = match linux_backend() {
        LinuxDisplayBackend::Wayland => wayland::run(options, app),
        LinuxDisplayBackend::X11 => x11::run(options, app),
    };
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    let result = desktop::run(options, app);
    #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
    let result = {
        let _ = options;
        Err(PlatformError(
            "no window backend for this platform yet".into(),
        ))
    };
    app.shutdown();
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn only_the_last_waiting_move_counts_and_nothing_changes_its_place() {
        let at = |x: f32| Event::PointerMoved { x, y: 5. };
        let over = |x: f32| Event::PointerPassed { x, y: 5. };
        let touch = |x: f32| Event::TouchMoved { id: 1, x, y: 5. };
        let press = |pressed| Event::PointerButton {
            button: Button::Left,
            pressed,
        };
        let mut events = [
            at(1.),
            at(2.),
            press(true),
            at(3.),
            at(4.),
            at(5.),
            press(false),
            Event::PointerLeft,
            at(6.),
            touch(1.),
            touch(2.),
        ];
        merge_moves(&mut events);
        assert_eq!(
            events,
            [
                over(1.),
                at(2.),
                press(true),
                over(3.),
                over(4.),
                at(5.),
                press(false),
                Event::PointerLeft,
                at(6.),
                touch(1.),
                touch(2.),
            ]
        );
    }

    #[test]
    fn resize_cursors_come_from_their_css_names() {
        assert_eq!(Cursor::from_css("col-resize"), Cursor::ColResize);
        assert_eq!(Cursor::from_css("row-resize"), Cursor::RowResize);
        assert_eq!(Cursor::from_css("nwse-resize"), Cursor::NwseResize);
        assert_eq!(Cursor::from_css("nesw-resize"), Cursor::NeswResize);
        assert_eq!(Cursor::from_css("unknown-resize"), Cursor::Default);
    }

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

    #[test]
    fn desktop_frame_pacing_caps_continuous_animation_deadlines() {
        let now = std::time::Instant::now();
        let sixty = frame_interval_from_millihertz(Some(60_000));
        assert_eq!(sixty, Duration::from_micros(16_666));
        assert_eq!(
            frame_interval_from_millihertz(Some(144_000)),
            Duration::from_micros(6_944)
        );
        assert_eq!(
            frame_interval_from_millihertz(Some(1_000_000)),
            Duration::from_micros(4_000)
        );
        assert_eq!(
            frame_interval_from_millihertz(Some(1_000)),
            Duration::from_micros(33_333)
        );
        assert_eq!(frame_interval_from_millihertz(None), DEFAULT_FRAME_INTERVAL);

        assert_eq!(pace_animation_deadline(Some(now), None, sixty), Some(now));
        assert_eq!(
            pace_animation_deadline(Some(now), Some(now), sixty),
            Some(now + sixty)
        );
        let draw_finished = now + Duration::from_millis(7);
        assert_eq!(
            pace_animation_deadline(Some(draw_finished), Some(now), sixty),
            Some(now + sixty)
        );
        let later = now + Duration::from_millis(50);
        assert_eq!(
            pace_animation_deadline(Some(later), Some(now), sixty),
            Some(later)
        );
        assert_eq!(pace_animation_deadline(None, Some(now), sixty), None);
    }

    #[test]
    fn clamped_desktop_surface_clamps_oversized_dimensions_and_rejects_nan() {
        assert_eq!(clamped_desktop_surface(0, 800, 1.0).unwrap(), None);
        assert!(clamped_desktop_surface(800, 600, f64::NAN).is_err());
        assert!(clamped_desktop_surface(800, 600, 0.0).is_err());

        let huge = clamped_desktop_surface(16_384, 16_384, 12.0)
            .unwrap()
            .unwrap();
        assert!((huge.width as u64) * (huge.height as u64) <= 8_192 * 4_096);
        assert_eq!(huge.scale, 8.0);

        let tiny_scale = clamped_desktop_surface(1200, 800, 0.1).unwrap().unwrap();
        assert_eq!(tiny_scale.width, 1200);
        assert_eq!(tiny_scale.height, 800);
        assert_eq!(tiny_scale.scale, 0.25);
    }

    #[test]
    fn shell_events_obey_session_input_and_presented_target_boundaries() {
        let activate = Event::Shell(shell::ShellEvent::Activate);
        let quick = Event::Shell(shell::ShellEvent::QuickAccess);
        let lock = Event::Shell(shell::ShellEvent::TrayLock);
        let quit = Event::Shell(shell::ShellEvent::TrayQuit);

        assert!(!activate.is_session_input());
        assert!(!lock.is_session_input());
        assert!(!quit.is_session_input());
        assert!(quick.is_session_input());

        for ev in [activate, quick, lock, quit] {
            assert!(!requires_presented_target(&ev));
            assert!(ev.interrupts_paste());
        }
    }

    #[test]
    fn window_options_new_defaults_start_minimized_to_false() {
        let opts = WindowOptions::new("Sesame", "dev.sesame.desktop", 960, 640);
        assert!(!opts.start_minimized);
        assert_eq!(opts.width, 960);
        assert_eq!(opts.height, 640);
    }

    #[test]
    fn window_buttons_keep_their_order_and_hold_each_button_once() {
        use WindowCommand::{Close, Hide, Minimize, ShowAndFocus, ToggleMaximize};
        let usual = TitleBarState::default().buttons;
        assert!(usual.left().is_empty());
        assert_eq!(usual.right(), [Minimize, ToggleMaximize, Close]);

        let split = WindowButtons::new([Close, Hide, Close], [ToggleMaximize, Close, Minimize]);
        assert_eq!(split.left(), [Close]);
        assert_eq!(split.right(), [ToggleMaximize, Minimize]);

        let none = WindowButtons::new([Hide, ShowAndFocus], []);
        assert!(none.left().is_empty() && none.right().is_empty());
        assert_eq!(none, WindowButtons::new([], []));
        assert_ne!(
            WindowButtons::new([Close], []),
            WindowButtons::new([], [Close])
        );
    }

    #[test]
    fn linux_backend_selection_prefers_wayland_and_falls_back_to_x11() {
        use std::ffi::OsStr;

        assert_eq!(
            select_linux_backend(true, Some(OsStr::new(":0"))),
            LinuxDisplayBackend::Wayland
        );
        assert_eq!(
            select_linux_backend(false, Some(OsStr::new(":0"))),
            LinuxDisplayBackend::X11
        );
        assert_eq!(
            select_linux_backend(false, Some(OsStr::new(""))),
            LinuxDisplayBackend::Wayland
        );
        assert_eq!(
            select_linux_backend(false, None),
            LinuxDisplayBackend::Wayland
        );
    }
}
