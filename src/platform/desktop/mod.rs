mod access;
mod clipboard;
mod input;
mod presenter;
#[cfg(target_os = "windows")]
mod settings;
#[cfg(target_os = "macos")]
use super::macos_settings as settings;
#[cfg(target_os = "windows")]
mod title_bar;

use super::{
    App, Cursor, DEFAULT_FRAME_INTERVAL, Event, Modifiers, PlatformError, Reply, Waker,
    WindowOptions, clamped_desktop_surface, frame_interval_from_millihertz,
    pace_animation_deadline, requires_presented_target,
};
use crate::raster::SurfaceInfo;
use presenter::{Frame, Presenter};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalPosition, LogicalSize, PhysicalSize};
use winit::event::{TouchPhase, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{CursorIcon, Theme, Window, WindowId};

fn error(e: impl std::fmt::Display) -> PlatformError {
    PlatformError(format!("native window: {e}"))
}

#[cfg(target_os = "windows")]
fn handle(window: &Window) -> Result<windows_sys::Win32::Foundation::HWND, PlatformError> {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let RawWindowHandle::Win32(raw) = window.window_handle().map_err(error)?.as_raw() else {
        return Err(error("expected a Win32 window"));
    };
    Ok(raw.hwnd.get() as _)
}

#[cfg(target_os = "windows")]
fn exclude_from_capture(window: &Window) -> Result<(), PlatformError> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowDisplayAffinity, SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE, WDA_NONE,
    };
    let hwnd = handle(window)?;
    let mut affinity = WDA_NONE;
    let excluded = unsafe {
        SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) != 0
            && GetWindowDisplayAffinity(hwnd, &mut affinity) != 0
            && affinity != WDA_NONE
    };
    excluded.then_some(()).ok_or_else(|| {
        error("Windows did not keep this window out of screenshots, so it stays closed")
    })
}

struct Frames {
    info: Option<SurfaceInfo>,
    hidden: bool,
    presented: bool,
    awaiting_session: bool,
    requested: bool,
    retry: Option<Instant>,
    last_frame_start: Option<Instant>,
    frame_interval: Duration,
}

impl Default for Frames {
    fn default() -> Self {
        Self {
            info: None,
            hidden: false,
            presented: false,
            awaiting_session: false,
            requested: false,
            retry: None,
            last_frame_start: None,
            frame_interval: DEFAULT_FRAME_INTERVAL,
        }
    }
}

impl Frames {
    fn visible(&self) -> bool {
        self.info.is_some() && !self.hidden
    }

    fn invalidate(&mut self) {
        self.presented = false;
        self.requested = false;
        self.retry = None;
        self.last_frame_start = None;
    }

    fn reset_session(&mut self) {
        self.invalidate();
        self.awaiting_session = true;
    }

    fn begin_frame(&mut self, now: Instant) {
        self.last_frame_start = Some(now);
    }

    fn did_present(&mut self) {
        self.presented = true;
        self.awaiting_session = false;
    }

    fn deadline(&self, animation: Option<Instant>) -> Option<Instant> {
        if self.visible() && !self.requested {
            self.retry.or_else(|| {
                pace_animation_deadline(animation, self.last_frame_start, self.frame_interval)
            })
        } else {
            None
        }
    }

    fn accepts(&self, event: &Event) -> bool {
        (!self.awaiting_session || !event.is_session_input())
            && (self.presented || !requires_presented_target(event))
    }
}

struct Host<'a> {
    app: &'a mut dyn App,
    options: WindowOptions,
    access: access::Handlers,
    adapter: Option<accesskit_winit::Adapter>,
    presenter: Presenter,
    clipboard: clipboard::Clipboard,
    window: Option<Arc<Window>>,
    frames: Frames,
    modifiers: Modifiers,
    focused: bool,
    moves: input::Moves,
    composition: input::Composition,
    pending: Arc<AtomicBool>,
    failure: Option<PlatformError>,
}

impl Host<'_> {
    fn redraw(&mut self) {
        if let Some(window) = &self.window
            && self.frames.visible()
            && !self.frames.requested
            && self.frames.retry.is_none()
        {
            self.frames.requested = true;
            window.request_redraw();
        }
    }

    fn reset_session(&mut self) {
        self.frames.reset_session();
        self.presenter.reset_session();
        self.clipboard.reset();
        self.modifiers = Modifiers::default();
        self.moves.forget();
        if let Some(tree) = self.access.retire()
            && let Some(adapter) = &mut self.adapter
        {
            adapter.update_if_active(|| tree);
        }
        if self.composition.target(None)
            && let Some(window) = &self.window
        {
            window.set_ime_allowed(false);
        }
    }

    fn reply(&mut self, el: &ActiveEventLoop, reply: Reply) {
        if reply.session_reset {
            self.reset_session();
        }
        drop(self.app.clipboard());
        if reply.close {
            el.exit();
            return;
        }
        if let Some(window) = &self.window
            && let Some(command) = self.app.take_window_command()
        {
            match command {
                super::WindowCommand::Minimize => window.set_minimized(true),
                super::WindowCommand::ToggleMaximize => {
                    window.set_maximized(!window.is_maximized())
                }
                super::WindowCommand::Hide => window.set_visible(false),
                super::WindowCommand::ShowAndFocus => {
                    window.set_minimized(false);
                    window.set_visible(true);
                    window.focus_window();
                }
                super::WindowCommand::Close => {
                    #[cfg(target_os = "windows")]
                    title_bar::command(window, command);
                    #[cfg(not(target_os = "windows"))]
                    el.exit();
                }
            }
        }
        if let Some(window) = &self.window {
            if let Some(cursor) = reply.cursor {
                window.set_cursor(match cursor {
                    Cursor::Default => CursorIcon::Default,
                    Cursor::Pointer => CursorIcon::Pointer,
                    Cursor::Text => CursorIcon::Text,
                    Cursor::NotAllowed => CursorIcon::NotAllowed,
                    Cursor::Grab => CursorIcon::Grab,
                    Cursor::Move => CursorIcon::Move,
                    Cursor::ColResize => CursorIcon::ColResize,
                    Cursor::RowResize => CursorIcon::RowResize,
                    Cursor::NwseResize => CursorIcon::NwseResize,
                    Cursor::NeswResize => CursorIcon::NeswResize,
                });
            }
            let input = (self.focused && self.frames.visible() && !self.frames.awaiting_session)
                .then(|| self.app.text_input())
                .flatten();
            let field = input.as_ref().map(|i| i.field);
            let previous = self.composition.field;
            if self.composition.target(field) {
                if previous.is_some() {
                    window.set_ime_allowed(false);
                }
                if field.is_some() {
                    window.set_ime_allowed(true);
                }
            }
            if let Some(input) = input {
                let r = input.rect;
                window.set_ime_cursor_area(
                    LogicalPosition::new(r.x, r.y),
                    LogicalSize::new(r.width.max(1) as u32, r.height.max(1) as u32),
                );
            }
        }
        if reply.redraw || reply.session_reset {
            self.redraw();
        }
    }

    fn dispatch(&mut self, el: &ActiveEventLoop, event: Event) {
        if el.exiting() {
            return;
        }
        let tick = self.app.tick(Instant::now());
        self.reply(el, tick);
        if !el.exiting() && self.frames.accepts(&event) {
            let reply = self.clipboard.dispatch(
                self.app,
                self.window.as_ref(),
                self.focused && self.frames.visible() && self.frames.presented,
                &event,
            );
            self.reply(el, reply);
        }
    }

    fn resize(
        &mut self,
        el: &ActiveEventLoop,
        size: PhysicalSize<u32>,
        scale: f64,
    ) -> Result<(), PlatformError> {
        let info = clamped_desktop_surface(size.width, size.height, scale)?;
        if let Some(window) = &self.window {
            let rate = window
                .current_monitor()
                .and_then(|m| m.refresh_rate_millihertz());
            self.frames.frame_interval = frame_interval_from_millihertz(rate);
        }
        if self.frames.info == info {
            return Ok(());
        }
        self.frames.info = info;
        self.frames.invalidate();
        self.presenter.invalidate();
        self.access.suspend();
        self.dispatch(el, Event::TouchCancel);
        self.dispatch(el, Event::PointerLeft);
        if let Some(info) = info {
            let (width, height) = info.logical_size();
            self.dispatch(
                el,
                Event::Resized {
                    width,
                    height,
                    scale: info.scale,
                },
            );
            self.redraw();
        }
        Ok(())
    }

    fn draw(&mut self, el: &ActiveEventLoop) -> Result<(), PlatformError> {
        self.frames.requested = false;
        let Some(info) = self.frames.info else {
            return Ok(());
        };
        if self.frames.hidden {
            return Ok(());
        }
        #[cfg(target_os = "windows")]
        if self.app.windows_title_bar().is_some()
            && let Some(window) = &self.window
        {
            self.app.title_bar_changed(title_bar::state(window));
        }
        let frame_start = Instant::now();
        let mut reply = self.app.tick(frame_start);
        if std::mem::take(&mut reply.session_reset) {
            self.reset_session();
        }
        if reply.close {
            el.exit();
            return Ok(());
        }
        let window = self.window.as_ref().unwrap();
        self.frames.retry = None;
        self.frames.begin_frame(frame_start);
        let frame = self.presenter.present(window, self.app, info)?;
        if self
            .app
            .session_monitor()
            .is_some_and(|monitor| monitor.pending())
        {
            self.reset_session();
            self.redraw();
            return Ok(());
        }
        match frame {
            Frame::Presented(backend) => {
                self.frames.did_present();
                if let Some(adapter) = &mut self.adapter {
                    adapter.update_if_active(|| {
                        self.access
                            .update(|full| self.app.accessibility(&self.options.title, full))
                    });
                }
                self.app.presented(backend);
            }
            Frame::Unchanged => {}
            #[cfg(feature = "gpu")]
            Frame::Deferred => {
                self.access.suspend();
                self.frames.retry = Some(Instant::now() + Duration::from_millis(32));
                if std::mem::take(&mut self.frames.presented) {
                    self.dispatch(el, Event::TouchCancel);
                }
            }
            Frame::Empty => {
                self.access.suspend();
                if std::mem::take(&mut self.frames.presented) {
                    self.dispatch(el, Event::TouchCancel);
                }
            }
        }
        self.reply(
            el,
            Reply {
                redraw: false,
                ..reply
            },
        );
        Ok(())
    }

    fn deliver_move(&mut self, el: &ActiveEventLoop, waited: Option<Event>) {
        if let Some(event) = waited
            && self.frames.visible()
        {
            self.dispatch(el, event);
        }
    }

    fn handle(&mut self, el: &ActiveEventLoop, event: WindowEvent) -> Result<(), PlatformError> {
        let scale = self.window.as_ref().unwrap().scale_factor();
        let waited = self.moves.before(&event, scale);
        self.deliver_move(el, waited);
        if el.exiting() {
            return Ok(());
        }
        let window = self.window.as_ref().unwrap();
        if let Some(adapter) = &mut self.adapter {
            adapter.process_event(window, &event);
        }
        match event {
            WindowEvent::ThemeChanged(theme) => {
                let reply = self.app.system_theme_changed(theme == Theme::Dark);
                self.reply(el, reply);
            }
            WindowEvent::CloseRequested => self.dispatch(el, Event::CloseRequested),
            WindowEvent::Destroyed => el.exit(),
            WindowEvent::RedrawRequested => self.draw(el)?,
            WindowEvent::Resized(size) => self.resize(el, size, window.scale_factor())?,
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                self.resize(el, window.inner_size(), scale_factor)?
            }
            WindowEvent::Occluded(hidden) => {
                self.frames.hidden = hidden;
                self.frames.invalidate();
                self.presenter.invalidate();
                self.access.suspend();
                self.dispatch(el, Event::TouchCancel);
                self.redraw();
            }
            WindowEvent::Focused(focused) => {
                if focused {
                    self.dispatch(el, Event::Settings(settings::read()));
                }
                self.focused = focused;
                self.modifiers = Modifiers::default();
                self.dispatch(el, Event::Focus(focused));
                self.dispatch(el, Event::Modifiers(input::shortcuts(self.modifiers)));
            }
            WindowEvent::ModifiersChanged(m) if !self.frames.awaiting_session => {
                let m = m.state();
                self.modifiers = Modifiers {
                    ctrl: m.control_key(),
                    shift: m.shift_key(),
                    alt: m.alt_key(),
                    logo: m.super_key(),
                };
                self.dispatch(el, Event::Modifiers(input::shortcuts(self.modifiers)));
            }
            WindowEvent::KeyboardInput {
                event,
                is_synthetic,
                ..
            } if self.focused && self.frames.visible() => {
                use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;
                if let Some(key) = input::keyboard(
                    event.logical_key.as_ref(),
                    event.text.as_deref(),
                    event.text_with_all_modifiers(),
                    event.state.is_pressed(),
                    event.repeat,
                    is_synthetic,
                    self.modifiers,
                ) {
                    self.dispatch(el, key);
                }
            }
            WindowEvent::Ime(ime) => {
                if let Some(event) = self.composition.event(ime) {
                    self.dispatch(el, event);
                }
            }
            WindowEvent::CursorLeft { .. } => self.dispatch(el, Event::PointerLeft),
            _ if !self.frames.visible() => {}
            WindowEvent::MouseInput { state, button, .. } => self.dispatch(
                el,
                Event::PointerButton {
                    button: input::button(button),
                    pressed: state.is_pressed(),
                },
            ),
            WindowEvent::MouseWheel { delta, .. } => {
                if let Some(event) = input::scroll(delta, window.scale_factor() as f32) {
                    self.dispatch(el, event);
                }
            }
            WindowEvent::Touch(t) => {
                let LogicalPosition { x, y } = t.location.to_logical::<f32>(window.scale_factor());
                let event = match i32::try_from(t.id) {
                    Ok(id) if x.is_finite() && y.is_finite() => match t.phase {
                        TouchPhase::Started => Event::TouchDown { id, x, y },
                        TouchPhase::Moved => Event::TouchMoved { id, x, y },
                        TouchPhase::Ended => Event::TouchUp { id },
                        TouchPhase::Cancelled => Event::TouchCancel,
                    },
                    _ => Event::TouchCancel,
                };
                self.dispatch(el, event);
            }
            _ => {}
        }
        Ok(())
    }

    fn fail(&mut self, el: &ActiveEventLoop, error: PlatformError) {
        self.failure = Some(error);
        el.exit();
    }
}

impl ApplicationHandler for Host<'_> {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() || el.exiting() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_visible(false)
            .with_title(&self.options.title)
            .with_inner_size(LogicalSize::new(
                self.options.width.clamp(1, 16384),
                self.options.height.clamp(1, 16384),
            ));
        #[cfg(target_os = "windows")]
        let bar = self.app.windows_title_bar();
        #[cfg(target_os = "windows")]
        let attrs = if let Some(bar) = bar {
            attrs
                .with_decorations(false)
                .with_min_inner_size(LogicalSize::new(
                    u32::from(bar.button_width) * 4,
                    u32::from(bar.height) * 2,
                ))
        } else {
            attrs
        };
        #[cfg(target_os = "windows")]
        let attrs = if let Some(id) = self.app.windows_icon_resource() {
            use winit::platform::windows::{IconExtWindows, WindowAttributesExtWindows};
            use winit::window::Icon;
            let load = |size| Icon::from_resource(id, Some(PhysicalSize::new(size, size))).ok();
            attrs.with_window_icon(load(16)).with_taskbar_icon(load(32))
        } else {
            attrs
        };
        let window = match el.create_window(attrs) {
            Ok(window) => Arc::new(window),
            Err(e) => return self.fail(el, error(e)),
        };
        #[cfg(target_os = "windows")]
        if self.app.excluded_from_capture()
            && let Err(e) = exclude_from_capture(&window)
        {
            return self.fail(el, e);
        }
        #[cfg(target_os = "windows")]
        if let Some(bar) = bar
            && let Err(e) = title_bar::install(&window, bar)
        {
            return self.fail(el, e);
        }
        self.adapter = Some(self.access.attach(el, &window));
        self.window = Some(window.clone());
        if let Some(theme) = window.theme() {
            let reply = self.app.system_theme_changed(theme == Theme::Dark);
            self.reply(el, reply);
            if el.exiting() {
                return;
            }
        }
        self.dispatch(el, Event::Settings(settings::read()));
        if el.exiting() {
            return;
        }
        window.set_visible(true);
        if self.options.start_minimized {
            window.set_minimized(true);
        }
        self.focused = window.has_focus();
        self.dispatch(el, Event::Focus(self.focused));
        if let Err(e) = self.resize(el, window.inner_size(), window.scale_factor()) {
            self.fail(el, e);
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if !el.exiting()
            && self.window.as_ref().is_some_and(|w| w.id() == id)
            && let Err(e) = self.handle(el, event)
        {
            self.fail(el, e);
        }
    }

    fn user_event(&mut self, el: &ActiveEventLoop, (): ()) {
        self.pending.store(false, Ordering::Release);
        if self.access.needs_tree() {
            self.redraw();
        }
        let waited = self.moves.rest();
        self.deliver_move(el, waited);
        if el.exiting() {
            return;
        }
        for _ in 0..access::MAX_QUEUED {
            let Some(request) = self.access.pop() else {
                break;
            };
            self.dispatch(el, Event::Access(request));
        }
        self.access.wake_if_pending();
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        if el.exiting() || self.window.is_none() {
            return;
        }
        let now = Instant::now();
        self.clipboard.expire(now);
        let reply = self.app.tick(now);
        self.reply(el, reply);
        if el.exiting() {
            return;
        }
        let waited = self.moves.rest();
        self.deliver_move(el, waited);
        if el.exiting() {
            return;
        }
        if let Some(text) = self.clipboard.pasted(Instant::now())
            && self
                .window
                .as_ref()
                .is_some_and(|window| window.has_focus())
            && self.focused
            && self.frames.visible()
            && self.frames.presented
        {
            self.dispatch(el, Event::Pasted(text));
            if el.exiting() {
                return;
            }
        }
        let frame = self.frames.deadline(self.app.frame_deadline());
        if frame.is_some_and(|t| t <= now) {
            self.frames.retry = None;
            self.redraw();
        }
        let next = self
            .app
            .task_deadline()
            .into_iter()
            .chain(frame.filter(|t| *t > now))
            .min();
        let next = next.into_iter().chain(self.clipboard.deadline()).min();
        el.set_control_flow(next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }
}

pub(super) fn run(options: WindowOptions, app: &mut dyn App) -> Result<(), PlatformError> {
    let event_loop = EventLoop::new().map_err(error)?;
    let proxy = event_loop.create_proxy();
    let pending = Arc::new(AtomicBool::new(false));
    let wake = pending.clone();
    let waker = Waker(Arc::new(move || {
        if !wake.swap(true, Ordering::AcqRel) {
            let _ = proxy.send_event(());
        }
    }));
    app.connect(waker.clone());
    let mut host = Host {
        app,
        options,
        access: access::Handlers::new(waker.clone()),
        adapter: None,
        presenter: Presenter::default(),
        clipboard: clipboard::Clipboard::new(waker),
        window: None,
        frames: Frames::default(),
        modifiers: Modifiers::default(),
        focused: false,
        moves: input::Moves::default(),
        composition: input::Composition::default(),
        pending,
        failure: None,
    };
    let result = event_loop.run_app(&mut host);
    host.clipboard.shutdown();
    host.access.close();
    result.map_err(error)?;
    host.failure.map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::Button;

    #[test]
    fn minimize_and_restore_recompute_logical_size_before_accepting_input() {
        let mut frames = Frames {
            info: clamped_desktop_surface(1200, 900, 1.).unwrap(),
            presented: true,
            ..Default::default()
        };
        let click = Event::PointerButton {
            button: Button::Left,
            pressed: true,
        };
        assert!(frames.accepts(&click));
        frames.info = clamped_desktop_surface(0, 900, 1.).unwrap();
        frames.invalidate();
        assert!(!frames.visible());
        assert!(!frames.accepts(&click));
        frames.info = clamped_desktop_surface(1200, 900, 1.5).unwrap();
        assert_eq!(frames.info.unwrap().logical_size(), (800., 600.));
        assert!(!frames.accepts(&click));
        assert!(clamped_desktop_surface(1200, 900, f64::NAN).is_err());
        for (w, h) in [(u32::MAX, u32::MAX), (8192, 4097)] {
            let clamped = clamped_desktop_surface(w, h, 1.).unwrap().unwrap();
            assert!(clamped.width > 0 && clamped.height > 0);
            assert!(clamped.width.max(clamped.height) <= 32_768);
            assert!((clamped.width as u64) * (clamped.height as u64) <= 8192 * 4096);
        }
    }

    #[test]
    fn only_a_presented_session_accepts_input_after_reset() {
        let mut frames = Frames::default();
        let event = Event::Modifiers(Modifiers::default());
        frames.did_present();
        assert!(frames.accepts(&event));
        frames.reset_session();
        assert!(!frames.accepts(&event));
        frames.invalidate();
        frames.reset_session();
        assert!(!frames.accepts(&event));
        assert!(frames.accepts(&Event::CloseRequested));
        assert!(frames.accepts(&Event::Focus(false)));
        frames.did_present();
        assert!(frames.accepts(&event));
    }

    #[test]
    fn deferred_or_hidden_windows_do_not_poll_overdue_animations() {
        let now = Instant::now();
        let later = now + Duration::from_secs(1);
        let mut frames = Frames {
            info: clamped_desktop_surface(640, 480, 1.).unwrap(),
            retry: Some(later),
            ..Default::default()
        };
        assert_eq!(frames.deadline(Some(now)), Some(later));
        frames.hidden = true;
        assert_eq!(frames.deadline(Some(now)), None);
        frames.hidden = false;
        frames.invalidate();
        assert_eq!(frames.deadline(Some(now)), Some(now));
        frames.requested = true;
        assert_eq!(frames.deadline(Some(now)), None);
    }

    #[test]
    fn presented_and_unchanged_frames_count_render_time_toward_the_interval() {
        let now = Instant::now();
        let interval = Duration::from_millis(16);
        let mut frames = Frames {
            info: clamped_desktop_surface(640, 480, 1.).unwrap(),
            frame_interval: interval,
            ..Default::default()
        };
        assert_eq!(frames.deadline(Some(now)), Some(now));
        let finished = now + Duration::from_millis(7);
        frames.begin_frame(now);
        assert_eq!(frames.deadline(Some(finished)), Some(now + interval));
        frames.did_present();
        assert_eq!(frames.deadline(Some(finished)), Some(now + interval));
        frames.reset_session();
        assert_eq!(frames.deadline(Some(finished)), Some(finished));
    }
}
