use super::access::Access;
use super::ime::{Purpose, Request, Session};
use super::requires_presented_target;
use super::title_bar::{Bar, Delivery, Grab, Support, window_buttons};
use super::transfer::{
    MAX_PASTE_BYTES, MAX_WRITERS, Owner, PasteFrom, Pump, Reader, Writer, add_mime, copy_target,
    data_for, offered_mimes, paste_from,
};
use super::xkb::{Keyboard, MAX_KEYMAP_BYTES};
use super::{
    App, Button, ClipboardRequest, Cursor, Event, KeyEvent, PlatformError, PresenterChoice,
    RendererChoice, TitleBarState, WindowButtons, WindowOptions, select_presenter,
};
#[cfg(any(feature = "gpu", test))]
use super::{GpuPrepareStep, prepare_for_gpu};
use crate::raster::{Canvas, PixelRect};
use crate::secret::Secret;
use crate::style::value::Rgba;
use background_copy::{Background, Source};
pub(super) use idle_watch::IdleWatch;
use panel::{Overlay, Panel};
use rustix::event::{PollFd, PollFlags, Timespec};
use rustix::fs::{MemfdFlags, SealFlags};
use std::fs::File;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::fs::FileExt;
use std::time::{Duration, Instant};
use wayland_client::backend::WaylandError;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{
    wl_buffer, wl_callback, wl_compositor, wl_data_device, wl_data_device_manager, wl_data_offer,
    wl_data_source, wl_keyboard, wl_pointer, wl_registry, wl_seat, wl_shm, wl_shm_pool, wl_surface,
    wl_touch,
};
use wayland_client::{
    Connection, Dispatch, DispatchError, Proxy, QueueHandle, WEnum, delegate_noop,
    event_created_child,
};
use wayland_protocols::wp::cursor_shape::v1::client::{
    wp_cursor_shape_device_v1::{self, Shape},
    wp_cursor_shape_manager_v1,
};
use wayland_protocols::wp::fractional_scale::v1::client::{
    wp_fractional_scale_manager_v1, wp_fractional_scale_v1,
};
use wayland_protocols::wp::text_input::zv3::client::{
    zwp_text_input_manager_v3, zwp_text_input_v3,
};
use wayland_protocols::wp::viewporter::client::{wp_viewport, wp_viewporter};
use wayland_protocols::xdg::decoration::zv1::client::{
    zxdg_decoration_manager_v1, zxdg_toplevel_decoration_v1,
};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

pub const MAX_LOGICAL: i32 = 16_384;
pub const MAX_BUFFER_PIXELS: i64 = 8192 * 4096;
const MAX_SCALE: f64 = 4.0;
const MIN_SCALE: f64 = 0.25;
const MAX_SLOTS: usize = 3;
const MAX_RETIRED: usize = 4;
const MAX_REPEAT_RATE: i32 = 100;
const MAX_REPEAT_DELAY_MS: i32 = 5_000;
const BTN_LEFT: u32 = 0x110;
const BTN_RIGHT: u32 = 0x111;
const BTN_MIDDLE: u32 = 0x112;

struct Slot {
    buffer: wl_buffer::WlBuffer,
    file: File,
    width: i32,
    height: i32,
    busy: bool,
    stale: Option<Vec<PixelRect>>,
}

const MAX_STALE_AREAS: usize = 32;

fn plan_upload(
    stale: &mut [Option<Vec<PixelRect>>],
    index: usize,
    areas: &[PixelRect],
) -> Option<Vec<PixelRect>> {
    for s in stale.iter_mut() {
        if let Some(list) = s {
            list.extend_from_slice(areas);
            if list.len() > MAX_STALE_AREAS {
                *s = None;
            }
        }
    }
    let upload = stale.get_mut(index)?.take();
    if let Some(s) = stale.get_mut(index) {
        *s = Some(Vec::new());
    }
    upload
}

fn widen(a: PixelRect, width: usize) -> PixelRect {
    if a.width.saturating_mul(2) >= width {
        PixelRect { x: 0, width, ..a }
    } else {
        a
    }
}

struct Press {
    serial: u32,
    time: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Capabilities {
    minimize: bool,
    maximize: bool,
}

impl Capabilities {
    fn parse(values: &[u8]) -> Self {
        Self {
            minimize: has_value(values, xdg_toplevel::WmCapabilities::Minimize as u32),
            maximize: has_value(values, xdg_toplevel::WmCapabilities::Maximize as u32),
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Toplevel {
    maximized: bool,
    server_side: bool,
    capabilities: Option<Capabilities>,
}

#[derive(Default)]
struct Configure {
    current: Toplevel,
    pending: Toplevel,
}

impl Configure {
    fn decorated(&mut self, mode: WEnum<zxdg_toplevel_decoration_v1::Mode>) {
        self.pending.server_side =
            mode == WEnum::Value(zxdg_toplevel_decoration_v1::Mode::ServerSide);
    }

    fn describe(&mut self, event: &xdg_toplevel::Event) {
        match event {
            xdg_toplevel::Event::Configure { states, .. } => {
                self.pending.maximized = toplevel_states_has_maximized(states);
            }
            xdg_toplevel::Event::WmCapabilities { capabilities } => {
                self.pending.capabilities = Some(Capabilities::parse(capabilities));
            }
            _ => {}
        }
    }

    fn commit(&mut self) {
        self.current = self.pending;
    }

    fn title_bar(&self, layout: Option<WindowButtons>) -> TitleBarState {
        TitleBarState {
            maximized: self.current.maximized,
            buttons: window_buttons(layout, self.current.support()),
            ..TitleBarState::default()
        }
    }
}

impl Toplevel {
    fn support(self) -> Support {
        let announced = self.capabilities;
        Support {
            minimize: announced.is_none_or(|c| c.minimize),
            maximize: announced.is_none_or(|c| c.maximize),
            title_bar: self.server_side && announced.is_none_or(|c| c.minimize),
        }
    }
}

#[derive(Default)]
struct SessionHost {
    awaiting: bool,
    bar: Bar,
}

impl SessionHost {
    fn reset(&mut self) {
        self.awaiting = true;
        self.bar.reset();
    }
}

struct Repeat {
    code: u32,
    event: KeyEvent,
    next: Instant,
}

const WHEEL_STEP_PX: f32 = 48.0;
const MAX_WHEEL_STEPS: i32 = 20;

#[derive(Clone, Copy)]
struct FrameTarget {
    logical_size: (i32, i32),
    buffer_width: i32,
    buffer_height: i32,
    scale: f32,
    fractional: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PresentOutcome {
    Presented {
        committed: bool,
    },
    Skipped,
    #[cfg(any(feature = "gpu", test))]
    Deferred,
    Starved,
    #[cfg(any(feature = "gpu", test))]
    FallbackToCpu,
}

trait Presenter {
    fn present(
        &mut self,
        target: FrameTarget,
        surface: &wl_surface::WlSurface,
        viewport: Option<&wp_viewport::WpViewport>,
        qh: &QueueHandle<State>,
        app: &mut dyn App,
    ) -> Result<PresentOutcome, PlatformError>;

    fn release_buffer(&mut self, _buffer: &wl_buffer::WlBuffer) -> bool {
        false
    }

    fn reset_session(&mut self) {}

    fn hidden(&mut self) {
        self.reset_session();
    }
}

#[cfg(feature = "gpu")]
struct GpuPresenter {
    gpu: crate::gpu::surface::GpuSurface,
    deferred: bool,
}

#[cfg(feature = "gpu")]
impl GpuPresenter {
    fn new(
        conn: &Connection,
        surface: &wl_surface::WlSurface,
        initial_size: (i32, i32),
    ) -> Result<GpuPresenter, crate::gpu::GpuError> {
        let display_ptr = conn.backend().display_ptr().cast::<std::ffi::c_void>();
        let surface_ptr = surface.id().as_ptr().cast::<std::ffi::c_void>();
        let gpu = unsafe {
            crate::gpu::surface::GpuSurface::wayland(
                display_ptr,
                surface_ptr,
                initial_size.0.max(1) as u32,
                initial_size.1.max(1) as u32,
            )?
        };
        Ok(GpuPresenter {
            gpu,
            deferred: false,
        })
    }
}

#[cfg(feature = "gpu")]
impl Presenter for GpuPresenter {
    fn present(
        &mut self,
        target: FrameTarget,
        surface: &wl_surface::WlSurface,
        viewport: Option<&wp_viewport::WpViewport>,
        qh: &QueueHandle<State>,
        app: &mut dyn App,
    ) -> Result<PresentOutcome, PlatformError> {
        let surface_info = crate::raster::SurfaceInfo::new(
            target.buffer_width.max(1) as usize,
            target.buffer_height.max(1) as usize,
            target.scale,
            Rgba::WHITE,
        );
        let gate = app.session_monitor().map(super::session::Monitor::gate);
        let display_list = match prepare_for_gpu(app, surface_info, self.deferred) {
            GpuPrepareStep::Skip | GpuPrepareStep::Empty => {
                self.deferred = false;
                return Ok(PresentOutcome::Skipped);
            }
            GpuPrepareStep::Fallback => {
                self.deferred = false;
                return Ok(PresentOutcome::FallbackToCpu);
            }
            GpuPrepareStep::Render(list) => list,
        };
        let before_present = || {
            if gate.as_ref().is_some_and(|gate| gate.pending()) {
                return false;
            }
            match (viewport, target.fractional) {
                (Some(vp), true) => {
                    surface.set_buffer_scale(1);
                    vp.set_destination(target.logical_size.0, target.logical_size.1);
                }
                _ => surface.set_buffer_scale((target.buffer_width / target.logical_size.0).max(1)),
            }
            surface.frame(qh, ());
            true
        };
        match self
            .gpu
            .render_and_present(display_list, surface_info, before_present)
        {
            crate::gpu::surface::SurfacePresentResult::Presented => {
                self.deferred = false;
                Ok(PresentOutcome::Presented { committed: true })
            }
            crate::gpu::surface::SurfacePresentResult::Skipped => {
                self.deferred = true;
                Ok(PresentOutcome::Deferred)
            }
            crate::gpu::surface::SurfacePresentResult::FallbackToCpu(err) => {
                self.deferred = false;
                eprintln!("lattice: gpu presentation failed ({err}), switching to wl_shm");
                Ok(PresentOutcome::FallbackToCpu)
            }
        }
    }

    fn reset_session(&mut self) {
        self.gpu.scrub_session();
        self.deferred = true;
    }

    fn hidden(&mut self) {
        self.reset_session();
        self.gpu.expect_new_surface();
    }
}

fn present_with_fallback<P, F>(
    active: &mut P,
    fallback: &mut Option<F>,
    mut present: impl FnMut(&mut P) -> Result<PresentOutcome, PlatformError>,
    make_cpu: impl FnOnce(F) -> P,
) -> Result<PresentOutcome, PlatformError> {
    let outcome = present(active)?;
    #[cfg(any(feature = "gpu", test))]
    if outcome == PresentOutcome::FallbackToCpu {
        let Some(resource) = fallback.take() else {
            return Err(PlatformError(
                "GPU presentation failed and no wl_shm fallback is available".into(),
            ));
        };
        *active = make_cpu(resource);
        return present(active);
    }
    #[cfg(not(any(feature = "gpu", test)))]
    let _ = (fallback, make_cpu);
    Ok(outcome)
}

struct PresenterHost {
    active: Box<dyn Presenter>,
    fallback_shm: Option<wl_shm::WlShm>,
}

impl PresenterHost {
    fn present(
        &mut self,
        target: FrameTarget,
        surface: &wl_surface::WlSurface,
        viewport: Option<&wp_viewport::WpViewport>,
        qh: &QueueHandle<State>,
        app: &mut dyn App,
    ) -> Result<PresentOutcome, PlatformError> {
        present_with_fallback(
            &mut self.active,
            &mut self.fallback_shm,
            |p| p.present(target, surface, viewport, qh, app),
            |shm| Box::new(ShmPresenter::new(shm, Rgba::WHITE)) as Box<dyn Presenter>,
        )
    }

    fn release_buffer(&mut self, buffer: &wl_buffer::WlBuffer) -> bool {
        self.active.release_buffer(buffer)
    }

    fn reset_session(&mut self) {
        self.active.reset_session();
    }

    fn hidden(&mut self) {
        self.active.hidden();
    }
}

struct ShmPresenter {
    shm: wl_shm::WlShm,
    slots: Vec<Slot>,
    retired: Vec<Slot>,
    canvas: Canvas,
    background: Rgba,
    bytes: Vec<u8>,
}

impl ShmPresenter {
    fn new(shm: wl_shm::WlShm, background: Rgba) -> ShmPresenter {
        ShmPresenter {
            shm,
            slots: Vec::new(),
            retired: Vec::new(),
            canvas: Canvas::new(1, 1, 1.0, background),
            background,
            bytes: Vec::new(),
        }
    }

    fn slot_for(
        &mut self,
        width: i32,
        height: i32,
        qh: &QueueHandle<State>,
    ) -> Result<Option<usize>, PlatformError> {
        let (keep, old): (Vec<Slot>, Vec<Slot>) = std::mem::take(&mut self.slots)
            .into_iter()
            .partition(|s| s.width == width && s.height == height);
        self.slots = keep;
        for slot in old {
            if slot.busy {
                self.retired.push(slot);
            } else {
                slot.buffer.destroy();
            }
        }
        if let Some(i) = self.slots.iter().position(|s| !s.busy) {
            return Ok(Some(i));
        }
        if self.slots.len() >= MAX_SLOTS || self.retired.len() >= MAX_RETIRED {
            return Ok(None);
        }
        let stride = width
            .checked_mul(4)
            .ok_or_else(|| err("buffer", "too wide"))?;
        let bytes = stride
            .checked_mul(height)
            .ok_or_else(|| err("buffer", "too large"))?;
        let fd = rustix::fs::memfd_create(
            "lattice-frame",
            MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING,
        )
        .map_err(|e| err("memfd_create", e))?;
        let file = File::from(fd);
        file.set_len(bytes as u64)
            .map_err(|e| err("buffer size", e))?;
        rustix::fs::fcntl_add_seals(&file, SealFlags::SHRINK | SealFlags::SEAL)
            .map_err(|e| err("buffer seal", e))?;
        let pool = self.shm.create_pool(file.as_fd(), bytes, qh, ());
        let buffer = pool.create_buffer(0, width, height, stride, wl_shm::Format::Argb8888, qh, ());
        pool.destroy();
        self.slots.push(Slot {
            buffer,
            file,
            width,
            height,
            busy: false,
            stale: None,
        });
        Ok(Some(self.slots.len() - 1))
    }
}

impl Drop for ShmPresenter {
    fn drop(&mut self) {
        for slot in self.slots.drain(..).chain(self.retired.drain(..)) {
            slot.buffer.destroy();
        }
    }
}

impl Presenter for ShmPresenter {
    fn present(
        &mut self,
        target: FrameTarget,
        surface: &wl_surface::WlSurface,
        viewport: Option<&wp_viewport::WpViewport>,
        qh: &QueueHandle<State>,
        app: &mut dyn App,
    ) -> Result<PresentOutcome, PlatformError> {
        let Some(index) = self.slot_for(target.buffer_width, target.buffer_height, qh)? else {
            return Ok(PresentOutcome::Starved);
        };
        self.canvas.ensure(
            target.buffer_width as usize,
            target.buffer_height as usize,
            target.scale,
            self.background,
        );
        let areas = app.draw(&mut self.canvas);
        if areas.is_empty() {
            return Ok(PresentOutcome::Skipped);
        }
        let mut stale: Vec<Option<Vec<PixelRect>>> =
            self.slots.iter_mut().map(|s| s.stale.take()).collect();
        let upload = plan_upload(&mut stale, index, &areas);
        for (slot, st) in self.slots.iter_mut().zip(stale) {
            slot.stale = st;
        }
        let slot = &mut self.slots[index];
        match upload {
            Some(stale) => {
                let stride = target.buffer_width as usize * 4;
                for a in stale {
                    let a = widen(a, self.canvas.width);
                    self.canvas.write_area_argb8888(a, &mut self.bytes);
                    let row = a.width.min(self.canvas.width.saturating_sub(a.x)) * 4;
                    if row == 0 {
                        continue;
                    }
                    if row == stride {
                        slot.file
                            .write_all_at(&self.bytes, (a.y * stride) as u64)
                            .map_err(|e| err("buffer write", e))?;
                        continue;
                    }
                    for (i, chunk) in self.bytes.chunks(row).enumerate() {
                        let at = (a.y + i) * stride + a.x * 4;
                        slot.file
                            .write_all_at(chunk, at as u64)
                            .map_err(|e| err("buffer write", e))?;
                    }
                }
            }
            None => {
                self.canvas.write_argb8888(&mut self.bytes);
                slot.file
                    .write_all_at(&self.bytes, 0)
                    .map_err(|e| err("buffer write", e))?;
            }
        }
        if session_pending(app) {
            return Ok(PresentOutcome::Skipped);
        }
        slot.busy = true;
        surface.attach(Some(&slot.buffer), 0, 0);
        match (viewport, target.fractional) {
            (Some(vp), true) => {
                surface.set_buffer_scale(1);
                vp.set_destination(target.logical_size.0, target.logical_size.1);
            }
            _ => surface.set_buffer_scale((target.buffer_width / target.logical_size.0).max(1)),
        }
        for a in &areas {
            surface.damage_buffer(a.x as i32, a.y as i32, a.width as i32, a.height as i32);
        }
        Ok(PresentOutcome::Presented { committed: false })
    }

    fn release_buffer(&mut self, buffer: &wl_buffer::WlBuffer) -> bool {
        if let Some(slot) = self.slots.iter_mut().find(|s| &s.buffer == buffer) {
            slot.busy = false;
            true
        } else if let Some(i) = self.retired.iter().position(|s| &s.buffer == buffer) {
            self.retired.swap_remove(i).buffer.destroy();
            true
        } else {
            false
        }
    }

    fn reset_session(&mut self) {
        self.canvas.reset(1, 1, 1.0, self.background);
        self.canvas.glyphs.clear();
        zeroize::Zeroize::zeroize(&mut self.bytes);
        self.bytes.clear();
    }
}

struct Shell {
    wm_base: xdg_wm_base::XdgWmBase,
    decorations: Option<zxdg_decoration_manager_v1::ZxdgDecorationManagerV1>,
    title: String,
    app_id: String,
    panel: Option<(i32, i32)>,
    overlay: Option<Overlay>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Opening {
    Normal,
    Minimized,
    Maximized,
}

impl Shell {
    fn open(
        &self,
        surface: &wl_surface::WlSurface,
        qh: &QueueHandle<State>,
        opening: Opening,
    ) -> Role {
        if let (Some(size), Some(overlay)) = (self.panel, &self.overlay) {
            return Role::Panel(overlay.open(surface, size, &self.app_id, qh));
        }
        let xdg = self.wm_base.get_xdg_surface(surface, qh, ());
        let toplevel = xdg.get_toplevel(qh, ());
        toplevel.set_title(self.title.clone());
        toplevel.set_app_id(self.app_id.clone());
        if let Some((width, height)) = self.panel {
            toplevel.set_min_size(width, height);
            toplevel.set_max_size(width, height);
        }
        match opening {
            Opening::Normal => {}
            Opening::Minimized => toplevel.set_minimized(),
            Opening::Maximized => toplevel.set_maximized(),
        }
        let decoration = self.decorations.as_ref().map(|manager| {
            let decoration = manager.get_toplevel_decoration(&toplevel, qh, ());
            decoration.set_mode(if self.panel.is_some() {
                zxdg_toplevel_decoration_v1::Mode::ClientSide
            } else {
                zxdg_toplevel_decoration_v1::Mode::ServerSide
            });
            decoration
        });
        surface.commit();
        Role::Window(Window {
            xdg,
            toplevel,
            decoration,
        })
    }
}

struct Window {
    xdg: xdg_surface::XdgSurface,
    toplevel: xdg_toplevel::XdgToplevel,
    decoration: Option<zxdg_toplevel_decoration_v1::ZxdgToplevelDecorationV1>,
}

enum Role {
    Window(Window),
    Panel(Panel),
}

impl Role {
    fn close(self) {
        match self {
            Role::Window(window) => {
                if let Some(decoration) = window.decoration {
                    decoration.destroy();
                }
                window.toplevel.destroy();
                window.xdg.destroy();
            }
            Role::Panel(panel) => panel.close(),
        }
    }
}

struct State {
    qh: QueueHandle<State>,
    shell: Shell,
    role: Option<Role>,
    reopen: Opening,
    surface: wl_surface::WlSurface,
    viewport: Option<wp_viewport::WpViewport>,
    cursor_manager: Option<wp_cursor_shape_manager_v1::WpCursorShapeManagerV1>,
    touch: Option<wl_touch::WlTouch>,
    seat: Option<wl_seat::WlSeat>,
    seat_name: Option<u32>,
    pointer: Option<wl_pointer::WlPointer>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    cursor_device: Option<wp_cursor_shape_device_v1::WpCursorShapeDeviceV1>,
    pointer_serial: Option<u32>,
    pointer_outside: bool,
    wheel: bool,
    wheel_steps: [i32; 2],
    cursor: Cursor,
    configured: bool,
    toplevel: Configure,
    presses: Vec<Press>,
    size: (i32, i32),
    unmaximized: (i32, i32),
    pending_size: Option<(i32, i32)>,
    fractional_scale: Option<f64>,
    integer_scale: i32,
    released_buffers: Vec<wl_buffer::WlBuffer>,
    frame_pending: bool,
    starved: bool,
    input_blocked: bool,
    session: SessionHost,
    dirty: bool,
    settings: Option<super::settings::Watcher>,
    events: Vec<Event>,
    xkb: Option<Keyboard>,
    repeat: Option<Repeat>,
    repeat_rate: i32,
    repeat_delay: i32,
    sent: Option<(i32, i32, u64)>,
    clip: Clip,
    access: Option<Access>,
    text_input: Option<zwp_text_input_v3::ZwpTextInputV3>,
    ime: Session,
}

fn send_ime(input: &zwp_text_input_v3::ZwpTextInputV3, request: Request, origin: (i32, i32)) {
    use zwp_text_input_v3::{ChangeCause, ContentHint, ContentPurpose};
    match request {
        Request::Enable => input.enable(),
        Request::Disable => input.disable(),
        Request::SurroundingText {
            text,
            cursor,
            anchor,
        } => input.set_surrounding_text(text, cursor, anchor),
        Request::ChangeCauseOther => input.set_text_change_cause(ChangeCause::Other),
        Request::ContentType(purpose) => input.set_content_type(
            ContentHint::empty(),
            match purpose {
                Purpose::Normal => ContentPurpose::Normal,
                Purpose::Email => ContentPurpose::Email,
                Purpose::Url => ContentPurpose::Url,
                Purpose::Phone => ContentPurpose::Phone,
                Purpose::Number => ContentPurpose::Number,
            },
        ),
        Request::CursorRect(r) => {
            input.set_cursor_rectangle(r.x + origin.0, r.y + origin.1, r.width, r.height)
        }
        Request::Commit => input.commit(),
    }
}

struct Held {
    source: Source,
    id: u64,
    text: Secret,
    sensitive: bool,
}

#[derive(Default)]
struct Clip {
    manager: Option<wl_data_device_manager::WlDataDeviceManager>,
    device: Option<wl_data_device::WlDataDevice>,
    background: Option<Background>,
    focused: bool,
    input_serial: Option<u32>,
    offers: Vec<(wl_data_offer::WlDataOffer, Vec<String>)>,
    selection: Option<wl_data_offer::WlDataOffer>,
    dnd: Option<wl_data_offer::WlDataOffer>,
    held: Option<Held>,
    next_id: u64,
    owner: Owner,
    reader: Option<Reader>,
    writers: Vec<Writer>,
}

impl Clip {
    fn touch_down(&mut self, local: bool, serial: u32, id: i32, x: f64, y: f64) -> Option<Event> {
        if !local {
            return None;
        }
        self.input_serial = Some(serial);
        Some(Event::TouchDown {
            id,
            x: x as f32,
            y: y as f32,
        })
    }

    fn forget_offers(&mut self) {
        let keep = |o: &wl_data_offer::WlDataOffer| {
            self.selection.as_ref() == Some(o) || self.dnd.as_ref() == Some(o)
        };
        let (kept, gone): (Vec<_>, Vec<_>) = std::mem::take(&mut self.offers)
            .into_iter()
            .partition(|(o, _)| keep(o));
        for (o, _) in gone {
            o.destroy();
        }
        self.offers = kept;
    }

    fn reset_session(&mut self) {
        self.reader = None;
        self.input_serial = None;
        if self.held.as_ref().is_some_and(|h| h.sensitive) {
            self.release();
        } else {
            self.writers.clear();
        }
    }

    fn release(&mut self) {
        if let Some(h) = self.held.take() {
            self.owner.cancelled(h.id);
            h.source.destroy();
        }
        self.writers.clear();
    }

    fn send(&mut self, id: u64, mime: &str, fd: OwnedFd) {
        let Some(h) = self.held.as_ref().filter(|h| h.id == id) else {
            return;
        };
        if self.writers.len() >= MAX_WRITERS {
            return;
        }
        let Some(data) = data_for(mime, &h.text, h.sensitive) else {
            return;
        };
        match Writer::new(fd, data, Instant::now()) {
            Ok(w) => self.writers.push(w),
            Err(e) => eprintln!("lattice: could not send the copy: {e}"),
        }
    }

    fn cancelled(&mut self, id: u64) {
        if self.held.as_ref().is_some_and(|h| h.id == id) {
            self.release();
        }
    }

    fn offer(
        &self,
        qh: &QueueHandle<State>,
        id: u64,
        len: usize,
        mimes: &[&str],
    ) -> Result<Source, &'static str> {
        if let Some(background) = self.background.as_ref().filter(|_| !self.focused) {
            if len > MAX_PASTE_BYTES {
                return Err("the copy is larger than the clipboard limit");
            }
            return Ok(background.offer(qh, id, mimes));
        }
        let (manager, device, serial) = copy_target(
            self.manager.as_ref(),
            self.device.as_ref(),
            self.input_serial,
            len,
        )?;
        let source = manager.create_data_source(qh, id);
        for mime in mimes {
            source.offer((*mime).to_owned());
        }
        device.set_selection(Some(&source), serial);
        Ok(Source::Window(source))
    }

    fn copy(
        &mut self,
        qh: &QueueHandle<State>,
        text: Secret,
        sensitive: bool,
        clear_after: Option<Duration>,
    ) -> bool {
        let id = self.next_id + 1;
        let source = match self.offer(qh, id, text.len(), &offered_mimes(sensitive)) {
            Ok(source) => source,
            Err(why) => {
                eprintln!("lattice: {why}, so nothing was copied");
                return false;
            }
        };
        self.next_id = id;
        self.release();
        self.held = Some(Held {
            source,
            id,
            text,
            sensitive,
        });
        self.owner.set(id, Instant::now(), clear_after);
        true
    }

    fn paste(&mut self, events: &mut Vec<Event>) {
        let from = paste_from(
            self.held.as_ref().map(|h| &h.text),
            self.reader.take().is_some(),
            self.selection.as_ref(),
            &self.offers,
        );
        let (offer, mime) = match from {
            PasteFrom::Own(text) => {
                events.push(Event::Pasted(text));
                return;
            }
            PasteFrom::Offer(offer, mime) => (offer, mime),
            PasteFrom::Refused(why) => {
                eprintln!("lattice: {why}, so nothing was pasted");
                return;
            }
        };
        let pipe = rustix::pipe::pipe_with(rustix::pipe::PipeFlags::CLOEXEC);
        let Ok((r, w)) = pipe else {
            eprintln!("lattice: could not open a pipe for the paste");
            return;
        };
        offer.receive(mime, w.as_fd());
        drop(w);
        match Reader::new(r, Instant::now()) {
            Ok(reader) => self.reader = Some(reader),
            Err(e) => eprintln!("lattice: could not read the paste: {e}"),
        }
    }

    fn read(&mut self, events: &mut Vec<Event>) {
        let now = Instant::now();
        if let Some(id) = self.owner.due(now)
            && self.held.as_ref().is_some_and(|h| h.id == id)
        {
            self.release();
        }
        if let Some(r) = self.reader.as_mut()
            && let Pump::Done(text) = r.pump(now)
        {
            self.reader = None;
            match text {
                Some(t) => events.push(Event::Pasted(t)),
                None => eprintln!("lattice: the paste was refused or did not finish"),
            }
        }
    }

    fn write(&mut self) {
        let now = Instant::now();
        self.writers.retain_mut(|w| w.pump(now) == Pump::Pending);
    }

    fn next_deadline(&self) -> Option<Instant> {
        self.owner
            .next()
            .into_iter()
            .chain(self.reader.as_ref().map(Reader::deadline))
            .chain(self.writers.iter().map(Writer::deadline))
            .min()
    }
}

fn err(context: &str, e: impl std::fmt::Display) -> PlatformError {
    PlatformError(format!("{context}: {e}"))
}

pub fn clamp_logical(width: i32, height: i32, fallback: (i32, i32)) -> (i32, i32) {
    let pick = |v: i32, f: i32| if v > 0 { v } else { f };
    let w = pick(width, fallback.0).clamp(1, MAX_LOGICAL) as i64;
    let h = pick(height, fallback.1).clamp(1, MAX_LOGICAL) as i64;
    if w * h <= MAX_BUFFER_PIXELS {
        return (w as i32, h as i32);
    }
    let k = (MAX_BUFFER_PIXELS as f64 / (w * h) as f64).sqrt();
    (
        ((w as f64 * k).floor() as i32).max(1),
        ((h as f64 * k).floor() as i32).max(1),
    )
}

pub fn starting_size(options: &WindowOptions) -> (i32, i32) {
    clamp_logical(
        i32::try_from(options.width).unwrap_or(MAX_LOGICAL),
        i32::try_from(options.height).unwrap_or(MAX_LOGICAL),
        (800, 600),
    )
}

pub fn buffer_size(size: (i32, i32), scale: f64) -> (i32, i32, f32) {
    let (w, h) = (size.0.max(1) as f64, size.1.max(1) as f64);
    let mut scale = if scale.is_finite() {
        scale.clamp(MIN_SCALE, MAX_SCALE)
    } else {
        1.0
    };
    let limit = MAX_BUFFER_PIXELS as f64;
    if w * h * scale * scale > limit {
        scale = (limit / (w * h)).sqrt();
    }
    let bw = ((w * scale).round() as i64).clamp(1, MAX_BUFFER_PIXELS);
    let bh = ((h * scale).round() as i64).clamp(1, MAX_BUFFER_PIXELS / bw);
    let effective = (bw as f64 / w).min(bh as f64 / h) as f32;
    (bw as i32, bh as i32, effective)
}

pub fn integer_buffer_scale(size: (i32, i32), scale: i32) -> i32 {
    let mut s = scale.clamp(1, MAX_SCALE as i32);
    let pixels = |s: i32| size.0 as i64 * size.1 as i64 * (s as i64) * (s as i64);
    while s > 1 && pixels(s) > MAX_BUFFER_PIXELS {
        s -= 1;
    }
    s
}

impl State {
    fn window(&self) -> Option<&Window> {
        match self.role.as_ref()? {
            Role::Window(window) => Some(window),
            Role::Panel(_) => None,
        }
    }

    fn panel(&self) -> Option<&Panel> {
        match self.role.as_ref()? {
            Role::Panel(panel) => Some(panel),
            Role::Window(_) => None,
        }
    }

    fn panel_mut(&mut self) -> Option<&mut Panel> {
        match self.role.as_mut()? {
            Role::Panel(panel) => Some(panel),
            Role::Window(_) => None,
        }
    }

    fn is_outside(&self, surface: &wl_surface::WlSurface) -> bool {
        self.panel().is_some_and(|panel| panel.is_behind(surface))
    }

    fn origin(&self) -> (i32, i32) {
        self.panel().map_or((0, 0), Panel::origin)
    }

    fn settle(&mut self, size: (i32, i32)) {
        self.size = size;
        self.toplevel.commit();
        if !self.toplevel.current.maximized {
            self.unmaximized = size;
        }
        self.configured = true;
        self.note_resize();
    }

    fn ask_to_close(&mut self) {
        self.events.push(Event::CloseRequested);
    }

    fn scale_key(&self) -> u64 {
        match self.fractional_scale {
            Some(s) if self.viewport.is_some() => s.to_bits(),
            _ => self.integer_scale as u64,
        }
    }

    fn logical_scale(&self) -> f64 {
        match self.fractional_scale {
            Some(s) if self.viewport.is_some() => s,
            _ => integer_buffer_scale(self.size, self.integer_scale) as f64,
        }
    }

    fn note_resize(&mut self) {
        let key = (self.size.0, self.size.1, self.scale_key());
        if self.sent != Some(key) {
            self.sent = Some(key);
            let (_, _, scale) = buffer_size(self.size, self.logical_scale());
            self.events.push(Event::Resized {
                width: self.size.0 as f32,
                height: self.size.1 as f32,
                scale,
            });
        }
        self.dirty = true;
    }

    fn title_bar_state(&self) -> TitleBarState {
        self.toplevel
            .title_bar(self.settings.as_ref().and_then(|s| s.buttons()))
    }

    fn title_bar_stale(&self) -> bool {
        self.configured && self.session.bar.notice.stale(self.title_bar_state())
    }

    fn reset_session(&mut self) {
        self.session.reset();
        self.repeat = None;
        self.clip.reset_session();
        if let Some(kb) = &self.xkb {
            kb.reset_compose();
        }
        let origin = self.origin();
        if let Some(input) = &self.text_input {
            for request in self.ime.reset_session() {
                send_ime(input, request, origin);
            }
        }
    }

    fn apply_cursor(&mut self) {
        if let (Some(device), Some(serial)) = (&self.cursor_device, self.pointer_serial) {
            device.set_shape(
                serial,
                match self.cursor {
                    Cursor::Default => Shape::Default,
                    Cursor::Pointer => Shape::Pointer,
                    Cursor::Text => Shape::Text,
                    Cursor::NotAllowed => Shape::NotAllowed,
                    Cursor::Grab => Shape::Grab,
                    Cursor::Move => Shape::Move,
                    Cursor::ColResize => Shape::ColResize,
                    Cursor::RowResize => Shape::RowResize,
                    Cursor::NwseResize => Shape::NwseResize,
                    Cursor::NeswResize => Shape::NeswResize,
                },
            );
        }
    }

    fn frame_target(&self) -> FrameTarget {
        let fractional = self.fractional_scale.filter(|_| self.viewport.is_some());
        let (buffer_width, buffer_height, scale) = match fractional {
            Some(s) => buffer_size(self.size, s),
            None => {
                let s = integer_buffer_scale(self.size, self.integer_scale);
                (self.size.0 * s, self.size.1 * s, s as f32)
            }
        };
        FrameTarget {
            logical_size: self.size,
            buffer_width,
            buffer_height,
            scale,
            fractional: fractional.is_some(),
        }
    }

    fn draw(
        &mut self,
        app: &mut dyn App,
        presenter: &mut PresenterHost,
    ) -> Result<(), PlatformError> {
        let target = self.frame_target();
        let outcome =
            presenter.present(target, &self.surface, self.viewport.as_ref(), &self.qh, app)?;
        if session_pending(app) {
            self.dirty = true;
            self.input_blocked = true;
            self.session.awaiting = true;
            presenter.reset_session();
            return Ok(());
        }
        apply_draw_gate(outcome, &mut self.input_blocked, &mut self.session.awaiting);
        if self.input_blocked && app.event(&Event::TouchCancel).session_reset {
            self.reset_session();
            presenter.reset_session();
        }
        match outcome {
            PresentOutcome::Starved => {
                self.starved = true;
            }
            PresentOutcome::Skipped => {
                self.starved = false;
                self.dirty = false;
                if due(app.frame_deadline(), Instant::now()) {
                    self.request_frame();
                    self.surface.commit();
                }
            }
            #[cfg(any(feature = "gpu", test))]
            PresentOutcome::Deferred => {
                self.starved = false;
                self.dirty = true;
                self.request_frame();
                self.surface.commit();
            }
            PresentOutcome::Presented { committed } => {
                self.starved = false;
                if committed {
                    self.frame_pending = true;
                    app.presented(super::FrameBackend::Vulkan);
                } else {
                    self.request_frame();
                    self.surface.commit();
                    app.presented(super::FrameBackend::Cpu);
                }
                self.dirty = false;
            }
            #[cfg(any(feature = "gpu", test))]
            PresentOutcome::FallbackToCpu => {
                self.starved = false;
            }
        }
        Ok(())
    }

    fn request_frame(&mut self) {
        self.surface.frame(&self.qh, ());
        self.frame_pending = true;
    }

    fn should_draw(&self, wake: Option<Instant>, now: Instant) -> bool {
        Pacing::of(self).should_draw(self.dirty, wake, now)
    }

    fn motion_deadline(&self, wake: Option<Instant>) -> Option<Instant> {
        Pacing::of(self).deadline(wake)
    }

    fn focus(&mut self, focused: bool) {
        self.clip.focused = focused;
        self.events.push(Event::Focus(focused));
    }

    fn stop_repeat(&mut self) {
        self.repeat = None;
    }

    fn hide(&mut self, presenter: &mut PresenterHost) {
        let Some(role) = self.role.take() else {
            return;
        };
        self.reopen = if self.toplevel.current.maximized {
            Opening::Maximized
        } else {
            Opening::Normal
        };
        role.close();
        self.surface.attach(None, 0, 0);
        self.surface.commit();
        self.toplevel = Configure::default();
        self.pending_size = None;
        self.configured = false;
        self.frame_pending = false;
        self.starved = false;
        self.stop_repeat();
        self.presses.clear();
        self.events.extend([Event::TouchCancel, Event::PointerLeft]);
        self.focus(false);
        presenter.hidden();
    }

    fn show(&mut self) {
        if self.role.is_none() {
            self.role = Some(self.shell.open(&self.surface, &self.qh, self.reopen));
        }
        self.dirty = true;
    }

    fn toggle_maximized(&self) {
        if let Some(window) = self.window() {
            if self.toplevel.current.maximized {
                window.toplevel.unset_maximized();
            } else {
                window.toplevel.set_maximized();
            }
        }
    }
}

fn apply_draw_gate(outcome: PresentOutcome, input_blocked: &mut bool, awaiting_session: &mut bool) {
    match outcome {
        PresentOutcome::Presented { .. } => {
            *awaiting_session = false;
            *input_blocked = false;
        }
        PresentOutcome::Skipped => {
            *input_blocked = *awaiting_session;
        }
        PresentOutcome::Starved => {
            *input_blocked = true;
        }
        #[cfg(any(feature = "gpu", test))]
        PresentOutcome::Deferred | PresentOutcome::FallbackToCpu => {
            *input_blocked = true;
        }
    }
}

fn dispatch_wayland_event(
    app: &mut dyn App,
    event: &Event,
    write_cut: &mut dyn FnMut(&Secret) -> bool,
) -> super::Reply {
    if let Event::Key(key) = event
        && key.pressed
        && crate::view::clipboard_key(key) == Some(crate::view::Clip::Cut)
    {
        return app.cut_selection(key, write_cut);
    }
    app.event(event)
}

fn due(wake: Option<Instant>, now: Instant) -> bool {
    wake.is_some_and(|t| t <= now)
}

#[derive(Clone, Copy, Debug)]
struct Pacing {
    configured: bool,
    frame_pending: bool,
    starved: bool,
}

impl Pacing {
    fn of(state: &State) -> Pacing {
        Pacing {
            configured: state.configured,
            frame_pending: state.frame_pending,
            starved: state.starved,
        }
    }

    fn free(self) -> bool {
        self.configured && !self.frame_pending
    }

    fn should_draw(self, dirty: bool, wake: Option<Instant>, now: Instant) -> bool {
        self.free() && (dirty || (!self.starved && due(wake, now)))
    }

    fn deadline(self, wake: Option<Instant>) -> Option<Instant> {
        wake.filter(|_| self.free() && !self.starved)
    }
}

fn poll_timeout(next: Option<Instant>) -> Option<Timespec> {
    next.map(|t| {
        let d = t.saturating_duration_since(Instant::now());
        Timespec {
            tv_sec: d.as_secs() as i64,
            tv_nsec: d.subsec_nanos() as i64,
        }
    })
}

pub fn run(options: WindowOptions, app: &mut dyn App) -> Result<(), PlatformError> {
    let conn = Connection::connect_to_env().map_err(|e| err("wayland connect", e))?;
    run_on(conn, RendererChoice::from_env(), options, app)
}

fn run_on(
    conn: Connection,
    choice: RendererChoice,
    options: WindowOptions,
    app: &mut dyn App,
) -> Result<(), PlatformError> {
    let (globals, mut queue) =
        registry_queue_init::<State>(&conn).map_err(|e| err("wayland registry", e))?;
    let qh = queue.handle();
    let compositor: wl_compositor::WlCompositor = globals
        .bind(&qh, 4..=6, ())
        .map_err(|e| err("wl_compositor", e))?;
    let shm: wl_shm::WlShm = globals.bind(&qh, 1..=1, ()).map_err(|e| err("wl_shm", e))?;
    let wm_base: xdg_wm_base::XdgWmBase = globals
        .bind(&qh, 1..=6, ())
        .map_err(|e| err("xdg_wm_base", e))?;
    let seat: Option<wl_seat::WlSeat> = globals.bind(&qh, 1..=7, ()).ok();
    let decorations: Option<zxdg_decoration_manager_v1::ZxdgDecorationManagerV1> =
        globals.bind(&qh, 1..=1, ()).ok();
    let cursor_manager: Option<wp_cursor_shape_manager_v1::WpCursorShapeManagerV1> =
        globals.bind(&qh, 1..=1, ()).ok();
    let fractional: Option<wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1> =
        globals.bind(&qh, 1..=1, ()).ok();
    let viewporter: Option<wp_viewporter::WpViewporter> = globals.bind(&qh, 1..=1, ()).ok();
    let data_manager: Option<wl_data_device_manager::WlDataDeviceManager> =
        globals.bind(&qh, 1..=3, ()).ok();
    let data_device = match (&data_manager, &seat) {
        (Some(m), Some(s)) => Some(m.get_data_device(s, &qh, ())),
        _ => None,
    };
    let text_inputs: Option<zwp_text_input_manager_v3::ZwpTextInputManagerV3> =
        globals.bind(&qh, 1..=1, ()).ok();
    let text_input = match (&text_inputs, &seat) {
        (Some(m), Some(s)) => Some(m.get_text_input(s, &qh, ())),
        _ => None,
    };

    let surface = compositor.create_surface(&qh, ());
    let (viewport, fraction) = match (&viewporter, &fractional) {
        (Some(v), Some(f)) => (
            Some(v.get_viewport(&surface, &qh, ())),
            Some(f.get_fractional_scale(&surface, &qh, ())),
        ),
        _ => (None, None),
    };
    let fallback = starting_size(&options);
    let shell = Shell {
        wm_base,
        decorations,
        title: options.title.clone(),
        app_id: options.app_id.clone(),
        panel: options.panel.then_some(fallback),
        overlay: options
            .panel
            .then(|| Overlay::find(&globals, &compositor, &shm, viewporter.as_ref(), &qh))
            .flatten(),
    };
    let (choice, background) = if options.panel {
        (RendererChoice::Cpu, Rgba::TRANSPARENT)
    } else {
        (choice, Rgba::WHITE)
    };
    let opening = if options.start_minimized {
        Opening::Minimized
    } else {
        Opening::Normal
    };
    let role = Some(shell.open(&surface, &qh, opening));

    let mut state = State {
        qh: qh.clone(),
        shell,
        role,
        reopen: Opening::Normal,
        surface,
        viewport,
        cursor_manager,
        touch: None,
        seat: seat.clone(),
        seat_name: globals
            .contents()
            .clone_list()
            .into_iter()
            .find(|g| g.interface == "wl_seat")
            .map(|g| g.name),
        pointer: None,
        keyboard: None,
        cursor_device: None,
        pointer_serial: None,
        pointer_outside: false,
        wheel: false,
        wheel_steps: [0; 2],
        cursor: Cursor::Default,
        configured: false,
        toplevel: Configure::default(),
        presses: Vec::new(),
        size: fallback,
        unmaximized: fallback,
        pending_size: None,
        fractional_scale: None,
        integer_scale: 1,
        released_buffers: Vec::new(),
        frame_pending: false,
        starved: false,
        input_blocked: false,
        session: SessionHost::default(),
        settings: super::settings::Watcher::start(),
        dirty: true,
        events: Vec::new(),
        xkb: Keyboard::new(),
        repeat: None,
        repeat_rate: 25,
        repeat_delay: 600,
        sent: None,
        clip: Clip {
            manager: data_manager,
            device: data_device,
            background: Background::find(&globals, seat.as_ref(), &qh),
            ..Clip::default()
        },
        access: Access::new(&options.title),
        text_input,
        ime: Session::new(),
    };
    if seat.is_none() {
        eprintln!("lattice: no wl_seat, so the window takes no input");
    }
    let shm_for_fallback = shm.clone();
    let mut presenter = match select_presenter(
        choice,
        || {
            #[cfg(feature = "gpu")]
            {
                GpuPresenter::new(&conn, &state.surface, fallback)
                    .map(|gpu| Box::new(gpu) as Box<dyn Presenter>)
                    .map_err(|e| e.to_string())
            }
            #[cfg(not(feature = "gpu"))]
            {
                Err::<Box<dyn Presenter>, String>("built without the gpu feature".into())
            }
        },
        || Box::new(ShmPresenter::new(shm, background)) as Box<dyn Presenter>,
    ) {
        PresenterChoice::Gpu(active) => PresenterHost {
            active,
            fallback_shm: Some(shm_for_fallback),
        },
        PresenterChoice::Cpu {
            presenter: active,
            fallback,
        } => {
            if choice == RendererChoice::Gpu
                && let Some(reason) = fallback
            {
                eprintln!("lattice: {reason}, falling back to wl_shm");
            }
            PresenterHost {
                active,
                fallback_shm: None,
            }
        }
    };

    let result = event_loop(&conn, &mut queue, &mut state, app, &mut presenter);
    drop(presenter);
    if let Some(t) = state.text_input.take() {
        t.destroy();
    }
    if let Some(m) = text_inputs {
        m.destroy();
    }
    state.clip.release();
    state.clip.reader = None;
    state.clip.selection = None;
    state.clip.dnd = None;
    state.clip.forget_offers();
    if let Some(d) = state.clip.device.take()
        && d.version() >= 2
    {
        d.release();
    }
    if let Some(background) = state.clip.background.take() {
        background.close();
    }
    if let Some(f) = fraction {
        f.destroy();
    }
    if let Some(role) = state.role.take() {
        role.close();
    }
    let _ = conn.flush();
    result
}

struct WakeFd(std::sync::Arc<std::os::fd::OwnedFd>);

impl WakeFd {
    fn new() -> Result<Self, PlatformError> {
        use rustix::event::{EventfdFlags, eventfd};
        eventfd(0, EventfdFlags::CLOEXEC | EventfdFlags::NONBLOCK)
            .map(|fd| Self(std::sync::Arc::new(fd)))
            .map_err(|e| err("eventfd", e))
    }

    fn waker(&self) -> super::Waker {
        let fd = self.0.clone();
        super::Waker(std::sync::Arc::new(move || {
            while rustix::io::write(&*fd, &1u64.to_ne_bytes()) == Err(rustix::io::Errno::INTR) {}
        }))
    }

    fn poll_fd(&self) -> PollFd<'_> {
        PollFd::new(&*self.0, PollFlags::IN)
    }

    fn drain(&self) -> u64 {
        let mut bytes = [0; 8];
        while rustix::io::read(&*self.0, &mut bytes) == Err(rustix::io::Errno::INTR) {}
        u64::from_ne_bytes(bytes)
    }
}

fn session_pending(app: &dyn App) -> bool {
    app.session_monitor()
        .is_some_and(super::session::Monitor::pending)
}

fn event_loop(
    conn: &Connection,
    queue: &mut wayland_client::EventQueue<State>,
    state: &mut State,
    app: &mut dyn App,
    presenter: &mut PresenterHost,
) -> Result<(), PlatformError> {
    let wake = WakeFd::new()?;
    app.connect(wake.waker());
    app.copies_in_background(state.clip.background.is_some());
    let dispatch = |e: DispatchError| err("wayland dispatch", e);
    loop {
        queue.dispatch_pending(state).map_err(dispatch)?;
        for buffer in std::mem::take(&mut state.released_buffers) {
            if presenter.release_buffer(&buffer) {
                state.starved = false;
            }
        }
        if let Some(r) = state.repeat.as_mut()
            && Instant::now() >= r.next
        {
            let rate = state.repeat_rate.clamp(1, MAX_REPEAT_RATE);
            r.next += Duration::from_millis(1000 / rate as u64);
            if r.next < Instant::now() {
                r.next = Instant::now() + Duration::from_millis(1000 / rate as u64);
            }
            state.events.push(Event::Key(r.event.clone()));
        }
        state.clip.read(&mut state.events);
        if let Some(a) = state.access.as_mut() {
            a.drain(&mut state.events);
        }
        if state.configured {
            let title_bar = state.title_bar_state();
            state.dirty |= state.session.bar.notice.tell(app, title_bar);
        }
        let mut reply = app.tick(Instant::now());
        let mut presses = std::mem::take(&mut state.presses).into_iter();
        super::merge_moves(&mut state.events);
        for event in std::mem::take(&mut state.events) {
            state.session.bar.track(&event);
            let press = match event {
                Event::PointerButton {
                    button: Button::Left,
                    pressed: true,
                } => presses.next(),
                _ => None,
            };
            if let (Event::Focus(focused), Some(a)) = (&event, state.access.as_mut()) {
                a.window_focus(*focused);
            }
            if reply.close {
                break;
            }
            if (state.session.awaiting || reply.session_reset) && event.is_session_input() {
                continue;
            }
            if state.input_blocked && requires_presented_target(&event) {
                continue;
            }
            let maximize = state.toplevel.current.support().maximize;
            let (clip, qh) = (&mut state.clip, &state.qh);
            let sent = state.session.bar.deliver(
                app,
                &event,
                press.as_ref().map(|press| press.time),
                maximize,
                false,
                |app, event| {
                    dispatch_wayland_event(app, event, &mut |text| {
                        clip.copy(qh, text.clone(), false, None)
                    })
                },
            );
            let r = match sent {
                Delivery::App(reply) => reply,
                Delivery::Taken(Grab::Move) => {
                    if let (Some(window), Some(seat), Some(press)) =
                        (state.window(), &state.seat, press)
                    {
                        window.toplevel._move(seat, press.serial);
                    }
                    continue;
                }
                Delivery::Taken(Grab::ToggleMaximize) => {
                    state.toggle_maximized();
                    continue;
                }
                Delivery::Released(_) | Delivery::Withheld => continue,
            };
            reply.session_reset |= r.session_reset;
            reply.redraw |= r.redraw;
            reply.close |= r.close;
            reply.cursor = r.cursor.or(reply.cursor);
        }
        if let Some(watcher) = state.settings.as_mut() {
            watcher.dispatch(app, &mut reply);
        }
        if reply.close {
            return Ok(());
        }
        if let Some(command) = app.take_window_command() {
            match command {
                super::WindowCommand::Minimize => {
                    if let Some(window) = state.window() {
                        window.toplevel.set_minimized();
                    }
                }
                super::WindowCommand::Hide => state.hide(presenter),
                super::WindowCommand::ToggleMaximize => state.toggle_maximized(),
                super::WindowCommand::ShowAndFocus => state.show(),
                super::WindowCommand::Close => return Ok(()),
            }
        }
        if reply.session_reset {
            state.reset_session();
            presenter.reset_session();
        }
        if session_pending(app) {
            continue;
        }
        state.clip.write();
        state.dirty |= reply.redraw || reply.session_reset;
        for request in app.clipboard() {
            match request {
                ClipboardRequest::Copy {
                    text,
                    sensitive,
                    clear_after,
                } => {
                    app.clipboard_written(state.clip.copy(&state.qh, text, sensitive, clear_after))
                }
                ClipboardRequest::Paste => state.clip.paste(&mut state.events),
            }
        }
        if !state.events.is_empty() {
            continue;
        }

        if let Some(c) = reply.cursor
            && c != state.cursor
        {
            state.cursor = c;
            state.apply_cursor();
        }
        if state.title_bar_stale() {
            continue;
        }
        if state.should_draw(app.frame_deadline(), Instant::now()) {
            state.draw(app, presenter)?;
        }
        if session_pending(app) {
            continue;
        }
        if let Some(a) = state.access.as_mut() {
            a.sync(app);
        }
        let origin = state.origin();
        if let Some(input) = state.text_input.as_ref() {
            for request in state.ime.sync(app.text_input()) {
                send_ime(input, request, origin);
            }
        }
        let want_write = match conn.flush() {
            Ok(()) => false,
            Err(WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => true,
            Err(e) => return Err(err("wayland flush", e)),
        };
        let Some(guard) = queue.prepare_read() else {
            continue;
        };
        let next = state
            .repeat
            .as_ref()
            .map(|r| r.next)
            .into_iter()
            .chain(state.clip.next_deadline())
            .chain(app.task_deadline())
            .chain(state.motion_deadline(app.frame_deadline()))
            .min();
        let timeout = poll_timeout(next);
        let ready = {
            let fd = guard.connection_fd();
            let mut flags = PollFlags::IN | PollFlags::ERR;
            if want_write {
                flags |= PollFlags::OUT;
            }
            let reader = state.clip.reader.as_ref().map(Reader::fd);
            let writers: Vec<_> = state.clip.writers.iter().map(Writer::fd).collect();
            let access = state.access.as_ref().map(Access::fd);
            let settings = state.settings.as_ref().map(super::settings::Watcher::fd);
            let mut fds = vec![PollFd::new(&fd, flags), wake.poll_fd()];
            fds.extend(access.iter().map(|a| PollFd::new(a, PollFlags::IN)));
            fds.extend(settings.iter().map(|a| PollFd::new(a, PollFlags::IN)));
            fds.extend(reader.iter().map(|r| PollFd::new(r, PollFlags::IN)));
            fds.extend(writers.iter().map(|w| PollFd::new(w, PollFlags::OUT)));
            match rustix::event::poll(&mut fds, timeout.as_ref()) {
                Ok(n) => {
                    if fds[1].revents().contains(PollFlags::IN) {
                        wake.drain();
                    }
                    n > 0
                        && fds[0]
                            .revents()
                            .intersects(PollFlags::IN | PollFlags::ERR | PollFlags::HUP)
                }
                Err(rustix::io::Errno::INTR) => false,
                Err(e) => return Err(err("poll", e)),
            }
        };
        if ready {
            match guard.read() {
                Ok(_) => {}
                Err(WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(e) => return Err(err("wayland read", e)),
            }
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(
        state: &mut Self,
        _: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::GlobalRemove { name } = event
            && state.seat_name == Some(name)
        {
            state.stop_repeat();
            state.seat = None;
            state.seat_name = None;
            state.touch = None;
            state.pointer = None;
            state.keyboard = None;
            state
                .events
                .extend([Event::TouchCancel, Event::PointerLeft]);
            state.focus(false);
        }
    }
}

delegate_noop!(State: ignore wl_compositor::WlCompositor);
delegate_noop!(State: ignore wl_shm::WlShm);
delegate_noop!(State: ignore wl_shm_pool::WlShmPool);
delegate_noop!(State: ignore zxdg_decoration_manager_v1::ZxdgDecorationManagerV1);
delegate_noop!(State: ignore wp_cursor_shape_manager_v1::WpCursorShapeManagerV1);
delegate_noop!(State: ignore wp_cursor_shape_device_v1::WpCursorShapeDeviceV1);
delegate_noop!(State: ignore wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1);
delegate_noop!(State: ignore wp_viewporter::WpViewporter);
delegate_noop!(State: ignore wp_viewport::WpViewport);
delegate_noop!(State: ignore wl_data_device_manager::WlDataDeviceManager);
delegate_noop!(State: ignore zwp_text_input_manager_v3::ZwpTextInputManagerV3);

impl Dispatch<zwp_text_input_v3::ZwpTextInputV3, ()> for State {
    fn event(
        state: &mut Self,
        _: &zwp_text_input_v3::ZwpTextInputV3,
        event: zwp_text_input_v3::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use zwp_text_input_v3::Event as E;
        match event {
            E::Enter { surface } if surface == state.surface || state.is_outside(&surface) => {
                state.ime.enter()
            }
            E::Leave { surface } if surface == state.surface || state.is_outside(&surface) => {
                let reset = state.ime.leave();
                state.events.push(Event::Ime(reset));
            }
            E::PreeditString {
                text,
                cursor_begin,
                cursor_end,
            } => state.ime.preedit_string(text, cursor_begin, cursor_end),
            E::CommitString { text } => state.ime.commit_string(text),
            E::DeleteSurroundingText {
                before_length,
                after_length,
            } => state
                .ime
                .delete_surrounding_text(before_length, after_length),
            E::Done { serial } => {
                if let Some(done) = state.ime.done(serial) {
                    state.events.push(Event::Ime(done));
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_data_device::WlDataDevice, ()> for State {
    fn event(
        state: &mut Self,
        _: &wl_data_device::WlDataDevice,
        event: wl_data_device::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let clip = &mut state.clip;
        match event {
            wl_data_device::Event::DataOffer { id } => clip.offers.push((id, Vec::new())),
            wl_data_device::Event::Selection { id } => {
                clip.selection = id;
                clip.forget_offers();
            }
            wl_data_device::Event::Enter { id, .. } => {
                clip.dnd = id;
                clip.forget_offers();
            }
            wl_data_device::Event::Leave | wl_data_device::Event::Drop => {
                clip.dnd = None;
                clip.forget_offers();
            }
            _ => {}
        }
    }

    event_created_child!(State, wl_data_device::WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (wl_data_offer::WlDataOffer, ()),
    ]);
}

impl Dispatch<wl_data_offer::WlDataOffer, ()> for State {
    fn event(
        state: &mut Self,
        offer: &wl_data_offer::WlDataOffer,
        event: wl_data_offer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_data_offer::Event::Offer { mime_type } = event
            && let Some((_, list)) = state.clip.offers.iter_mut().find(|(o, _)| o == offer)
        {
            add_mime(list, mime_type);
        }
    }
}

impl Dispatch<wl_data_source::WlDataSource, u64> for State {
    fn event(
        state: &mut Self,
        source: &wl_data_source::WlDataSource,
        event: wl_data_source::Event,
        id: &u64,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_source::Event::Send { mime_type, fd } => {
                state.clip.send(*id, &mime_type, fd);
            }
            wl_data_source::Event::Cancelled => {
                state.clip.cancelled(*id);
                source.destroy();
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_buffer::WlBuffer, ()> for State {
    fn event(
        state: &mut Self,
        buffer: &wl_buffer::WlBuffer,
        event: wl_buffer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_buffer::Event::Release = event {
            state.released_buffers.push(buffer.clone());
        }
    }
}

impl Dispatch<wl_callback::WlCallback, ()> for State {
    fn event(
        state: &mut Self,
        _: &wl_callback::WlCallback,
        event: wl_callback::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_callback::Event::Done { .. } = event {
            state.frame_pending = false;
        }
    }
}

impl Dispatch<wl_surface::WlSurface, ()> for State {
    fn event(
        state: &mut Self,
        _: &wl_surface::WlSurface,
        event: wl_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_surface::Event::PreferredBufferScale { factor } = event {
            state.integer_scale = factor.clamp(1, MAX_SCALE as i32);
            if state.configured {
                state.note_resize();
            }
        }
    }
}

impl Dispatch<wp_fractional_scale_v1::WpFractionalScaleV1, ()> for State {
    fn event(
        state: &mut Self,
        _: &wp_fractional_scale_v1::WpFractionalScaleV1,
        event: wp_fractional_scale_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event {
            state.fractional_scale = Some((scale as f64 / 120.0).clamp(MIN_SCALE, MAX_SCALE));
            if state.configured {
                state.note_resize();
            }
        }
    }
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for State {
    fn event(
        _: &mut Self,
        wm_base: &xdg_wm_base::XdgWmBase,
        event: xdg_wm_base::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            wm_base.pong(serial);
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, ()> for State {
    fn event(
        state: &mut Self,
        xdg: &xdg_surface::XdgSurface,
        event: xdg_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if state.window().is_none_or(|window| &window.xdg != xdg) {
            return;
        }
        if let xdg_surface::Event::Configure { serial } = event {
            xdg.ack_configure(serial);
            let size = state.pending_size.take().unwrap_or(state.size);
            state.settle(size);
        }
    }
}

fn has_value(values: &[u8], target: u32) -> bool {
    values
        .as_chunks::<4>()
        .0
        .iter()
        .any(|&chunk| u32::from_ne_bytes(chunk) == target)
}

fn toplevel_states_has_maximized(states: &[u8]) -> bool {
    has_value(states, xdg_toplevel::State::Maximized as u32)
}

impl Dispatch<zxdg_toplevel_decoration_v1::ZxdgToplevelDecorationV1, ()> for State {
    fn event(
        state: &mut Self,
        decoration: &zxdg_toplevel_decoration_v1::ZxdgToplevelDecorationV1,
        event: zxdg_toplevel_decoration_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let current = state.window().and_then(|window| window.decoration.as_ref());
        if current != Some(decoration) {
            return;
        }
        if let zxdg_toplevel_decoration_v1::Event::Configure { mode } = event {
            state.toplevel.decorated(mode);
        }
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, ()> for State {
    fn event(
        state: &mut Self,
        toplevel: &xdg_toplevel::XdgToplevel,
        event: xdg_toplevel::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if state
            .window()
            .is_none_or(|window| &window.toplevel != toplevel)
        {
            return;
        }
        state.toplevel.describe(&event);
        match event {
            xdg_toplevel::Event::Configure { width, height, .. } => {
                let ours = if state.toplevel.pending.maximized {
                    state.size
                } else {
                    state.unmaximized
                };
                state.pending_size = Some(clamp_logical(width, height, ours));
            }
            xdg_toplevel::Event::Close => state.ask_to_close(),
            _ => {}
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for State {
    fn event(
        state: &mut Self,
        seat: &wl_seat::WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if state.seat_name.is_none() {
            return;
        }
        let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(caps),
        } = event
        else {
            return;
        };
        if caps.contains(wl_seat::Capability::Touch) {
            state.touch.get_or_insert_with(|| seat.get_touch(qh, ()));
        } else if let Some(touch) = state.touch.take() {
            state.events.push(Event::TouchCancel);
            if seat_version(seat) >= 3 {
                touch.release();
            }
        }
        let has_pointer = caps.contains(wl_seat::Capability::Pointer);
        if has_pointer && state.pointer.is_none() {
            let pointer = seat.get_pointer(qh, ());
            state.cursor_device = state
                .cursor_manager
                .as_ref()
                .map(|m| m.get_pointer(&pointer, qh, ()));
            state.pointer = Some(pointer);
        } else if !has_pointer && let Some(p) = state.pointer.take() {
            if let Some(d) = state.cursor_device.take() {
                d.destroy();
            }
            state.pointer_serial = None;
            state.events.push(Event::PointerLeft);
            if seat_version(seat) >= 3 {
                p.release();
            }
        }
        let has_keyboard = caps.contains(wl_seat::Capability::Keyboard);
        if has_keyboard && state.keyboard.is_none() {
            state.keyboard = Some(seat.get_keyboard(qh, ()));
        } else if !has_keyboard && let Some(k) = state.keyboard.take() {
            state.stop_repeat();
            if let Some(kb) = &state.xkb {
                kb.reset_compose();
            }
            state.focus(false);
            if seat_version(seat) >= 3 {
                k.release();
            }
        }
    }
}

impl Dispatch<wl_touch::WlTouch, ()> for State {
    fn event(
        state: &mut Self,
        touch: &wl_touch::WlTouch,
        event: wl_touch::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if state.touch.as_ref() != Some(touch) {
            return;
        }
        state.events.push(match event {
            wl_touch::Event::Down {
                surface,
                serial,
                id,
                x,
                y,
                ..
            } => {
                if state.is_outside(&surface) {
                    return state.ask_to_close();
                }
                let Some(down) = state
                    .clip
                    .touch_down(surface == state.surface, serial, id, x, y)
                else {
                    return;
                };
                down
            }
            wl_touch::Event::Motion { id, x, y, .. } => Event::TouchMoved {
                id,
                x: x as f32,
                y: y as f32,
            },
            wl_touch::Event::Up { id, .. } => Event::TouchUp { id },
            wl_touch::Event::Cancel => Event::TouchCancel,
            _ => return,
        });
    }
}
fn seat_version(seat: &wl_seat::WlSeat) -> u32 {
    wayland_client::Proxy::version(seat)
}

impl Dispatch<wl_pointer::WlPointer, ()> for State {
    fn event(
        state: &mut Self,
        device: &wl_pointer::WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if state.pointer.as_ref() != Some(device) {
            return;
        }
        match event {
            wl_pointer::Event::Enter {
                serial,
                surface,
                surface_x,
                surface_y,
            } => {
                state.pointer_serial = Some(serial);
                state.pointer_outside = state.is_outside(&surface);
                if state.pointer_outside {
                    state.cursor = Cursor::Default;
                }
                state.apply_cursor();
                if state.pointer_outside {
                    return;
                }
                state.events.push(Event::PointerMoved {
                    x: surface_x as f32,
                    y: surface_y as f32,
                });
            }
            wl_pointer::Event::Leave { .. } => {
                state.pointer_serial = None;
                state.pointer_outside = false;
                state.events.push(Event::PointerLeft);
            }
            wl_pointer::Event::Button {
                state: WEnum::Value(pressed),
                ..
            } if state.pointer_outside => {
                if pressed == wl_pointer::ButtonState::Pressed {
                    state.ask_to_close();
                }
            }
            wl_pointer::Event::Motion { .. }
            | wl_pointer::Event::Axis { .. }
            | wl_pointer::Event::AxisDiscrete { .. }
                if state.pointer_outside => {}
            wl_pointer::Event::Motion {
                surface_x,
                surface_y,
                ..
            } => state.events.push(Event::PointerMoved {
                x: surface_x as f32,
                y: surface_y as f32,
            }),
            wl_pointer::Event::Button {
                button,
                serial,
                time,
                state: WEnum::Value(pressed),
            } => {
                state.clip.input_serial = Some(serial);
                if button == BTN_LEFT && pressed == wl_pointer::ButtonState::Pressed {
                    state.presses.push(Press { serial, time });
                }
                state.events.push(Event::PointerButton {
                    button: match button {
                        BTN_LEFT => Button::Left,
                        BTN_RIGHT => Button::Right,
                        BTN_MIDDLE => Button::Middle,
                        other => Button::Other(other),
                    },
                    pressed: pressed == wl_pointer::ButtonState::Pressed,
                })
            }
            wl_pointer::Event::AxisSource {
                axis_source: WEnum::Value(source),
            } => state.wheel = source == wl_pointer::AxisSource::Wheel,
            wl_pointer::Event::AxisDiscrete {
                axis: WEnum::Value(axis),
                discrete,
            } => {
                let i = (axis == wl_pointer::Axis::HorizontalScroll) as usize;
                state.wheel_steps[i] = state.wheel_steps[i].saturating_add(discrete);
            }
            wl_pointer::Event::Frame => {
                state.wheel = false;
                state.wheel_steps = [0; 2];
            }
            wl_pointer::Event::Axis {
                axis: WEnum::Value(axis),
                value,
                ..
            } => {
                let horizontal = axis == wl_pointer::Axis::HorizontalScroll;
                let i = horizontal as usize;
                let steps = std::mem::take(&mut state.wheel_steps[i]);
                let notched = state.wheel && steps != 0;
                let v = if notched {
                    steps.clamp(-MAX_WHEEL_STEPS, MAX_WHEEL_STEPS) as f32 * WHEEL_STEP_PX
                } else {
                    value as f32
                };
                if !v.is_finite() {
                    return;
                }
                let (dx, dy) = if horizontal { (v, 0.0) } else { (0.0, v) };
                state.events.push(if notched {
                    Event::Wheel { dx, dy }
                } else {
                    Event::Scroll { dx, dy }
                });
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for State {
    fn event(
        state: &mut Self,
        device: &wl_keyboard::WlKeyboard,
        event: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if state.keyboard.as_ref() != Some(device) {
            return;
        }
        match event {
            wl_keyboard::Event::Keymap {
                format: WEnum::Value(wl_keyboard::KeymapFormat::XkbV1),
                fd,
                size,
            } => {
                state.repeat = None;
                let size = size as usize;
                let Some(kb) = state.xkb.as_mut() else {
                    return;
                };
                if size == 0 || size > MAX_KEYMAP_BYTES {
                    eprintln!("lattice: keymap of {size} bytes refused");
                    return;
                }
                let file = File::from(fd);
                let mut text = vec![0u8; size];
                if file.read_exact_at(&mut text, 0).is_err() || !kb.set_keymap(&text) {
                    eprintln!("lattice: could not load the keymap");
                }
            }
            wl_keyboard::Event::Enter { serial, .. } => {
                state.clip.input_serial = Some(serial);
                state.focus(true);
            }
            wl_keyboard::Event::Leave { .. } => {
                state.stop_repeat();
                if let Some(kb) = &state.xkb {
                    kb.reset_compose();
                }
                state.focus(false);
            }
            wl_keyboard::Event::Modifiers {
                mods_depressed,
                mods_latched,
                mods_locked,
                group,
                ..
            } => {
                if let Some(kb) = state.xkb.as_mut() {
                    kb.update_modifiers(mods_depressed, mods_latched, mods_locked, group);
                    let modifiers = kb.modifiers();
                    if let Some(r) = state.repeat.as_mut() {
                        r.event.modifiers = modifiers;
                    }
                    state.events.push(Event::Modifiers(modifiers));
                }
            }
            wl_keyboard::Event::Key {
                key,
                serial,
                state: WEnum::Value(key_state),
                ..
            } => {
                if state.session.awaiting {
                    return;
                }
                state.clip.input_serial = Some(serial);
                let Some(kb) = state.xkb.as_mut() else {
                    return;
                };
                let pressed = key_state == wl_keyboard::KeyState::Pressed;
                let modifiers = kb.modifiers();
                if pressed {
                    let Some(press) = kb.press(key) else {
                        return;
                    };
                    let event = KeyEvent {
                        key: press.key,
                        pressed: true,
                        repeat: false,
                        text: press.text,
                        modifiers,
                    };
                    state.repeat = (press.repeats && state.repeat_rate > 0).then(|| Repeat {
                        code: key,
                        event: KeyEvent {
                            repeat: true,
                            ..event.clone()
                        },
                        next: Instant::now()
                            + Duration::from_millis(
                                state.repeat_delay.clamp(0, MAX_REPEAT_DELAY_MS) as u64,
                            ),
                    });
                    state.events.push(Event::Key(event));
                } else {
                    if state.repeat.as_ref().is_some_and(|r| r.code == key) {
                        state.repeat = None;
                    }
                    if let Some(k) = kb.key(key) {
                        state.events.push(Event::Key(KeyEvent {
                            key: k,
                            pressed: false,
                            repeat: false,
                            text: None,
                            modifiers,
                        }));
                    }
                }
            }
            wl_keyboard::Event::RepeatInfo { rate, delay } => {
                state.repeat_rate = rate.clamp(0, MAX_REPEAT_RATE);
                state.repeat_delay = delay.clamp(0, MAX_REPEAT_DELAY_MS);
                if state.repeat_rate == 0 {
                    state.stop_repeat();
                }
            }
            _ => {}
        }
    }
}

mod background_copy;
mod idle_watch;
mod panel;

#[cfg(test)]
mod on_screen;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::Reply;

    #[test]
    fn a_second_paste_cannot_redirect_an_earlier_transfer() {
        let (r, _writer) = rustix::pipe::pipe().unwrap();
        let mut clip = Clip {
            reader: Some(Reader::new(r, Instant::now()).unwrap()),
            ..Clip::default()
        };
        let mut events = Vec::new();
        clip.paste(&mut events);
        assert!(events.is_empty());
        assert!(clip.reader.is_none());
    }

    #[test]
    fn reset_retires_clipboard_pipes_and_stale_serials() {
        let (r, w) = rustix::pipe::pipe().unwrap();
        let mut clip = Clip {
            input_serial: Some(11),
            reader: Some(Reader::new(r, Instant::now()).unwrap()),
            writers: vec![Writer::new(w, Secret::from("fictional"), Instant::now()).unwrap()],
            ..Clip::default()
        };
        clip.reset_session();
        assert!(clip.input_serial.is_none() && clip.reader.is_none() && clip.writers.is_empty());
        assert!(clip.next_deadline().is_none());
        assert!(Event::Pasted(Secret::new()).is_session_input());
        assert!(Event::Ime(super::super::ime::ImeEvent::Reset).is_session_input());
        assert!(!Event::Focus(false).is_session_input());
        assert!(
            !Event::Resized {
                width: 320.,
                height: 450.,
                scale: 1.25
            }
            .is_session_input()
        );
    }

    #[test]
    fn touch_only_copy_uses_the_local_surface_serial() {
        let mut clip = Clip::default();
        assert!(clip.touch_down(false, 8, 1, 5., 6.).is_none());
        assert!(copy_target(Some(()), Some(()), clip.input_serial, 3).is_err());
        assert!(matches!(
            clip.touch_down(true, 9, 2, 5., 6.),
            Some(Event::TouchDown { id: 2, .. })
        ));
        assert_eq!(
            copy_target(Some(()), Some(()), clip.input_serial, 3),
            Ok(((), (), 9))
        );
        assert!(clip.touch_down(false, 10, 3, 5., 6.).is_none());
        assert_eq!(clip.input_serial, Some(9));
    }

    #[test]
    fn compositor_sizes_are_bounded() {
        assert_eq!(clamp_logical(0, 0, (800, 600)), (800, 600));
        assert_eq!(clamp_logical(-5, i32::MAX, (800, 600)), (800, MAX_LOGICAL));
        assert_eq!(clamp_logical(1, 1, (800, 600)), (1, 1));
        let (w, h) = clamp_logical(MAX_LOGICAL, MAX_LOGICAL, (800, 600));
        assert!(w as i64 * h as i64 <= MAX_BUFFER_PIXELS && w > 4000 && w == h);
    }

    #[test]
    fn the_starting_size_is_bounded_like_a_configure() {
        for (width, height) in [
            (u32::MAX, u32::MAX),
            (16_384, 16_384),
            (0, 0),
            (1, u32::MAX),
        ] {
            let (w, h) = starting_size(&WindowOptions::new("", "", width, height));
            assert!(w >= 1 && h >= 1);
            assert!(w as i64 * h as i64 <= MAX_BUFFER_PIXELS, "{width}x{height}");
        }
    }

    #[test]
    fn buffers_stay_under_the_pixel_limit() {
        assert_eq!(buffer_size((100, 50), 1.5), (150, 75, 1.5));
        for (size, scale) in [
            ((MAX_LOGICAL, MAX_LOGICAL), 4.0),
            ((MAX_LOGICAL, 1), 4.0),
            ((1, MAX_LOGICAL), f64::NAN),
            ((3000, 2000), f64::INFINITY),
            ((1, 1), 0.0),
        ] {
            let (w, h, s) = buffer_size(size, scale);
            assert!(w >= 1 && h >= 1, "{size:?} {scale}");
            assert!(w as i64 * h as i64 <= MAX_BUFFER_PIXELS, "{size:?} {scale}");
            assert!(s.is_finite() && s > 0.0, "{size:?} {scale}");
        }
        assert_eq!(integer_buffer_scale((1920, 1080), 2), 2);
        assert_eq!(integer_buffer_scale((MAX_LOGICAL, MAX_LOGICAL), 4), 1);
        assert_eq!(integer_buffer_scale((800, 600), 99), 4);
        assert_eq!(integer_buffer_scale((800, 600), -3), 1);
    }

    fn px(x: usize, y: usize) -> PixelRect {
        PixelRect {
            x,
            y,
            width: 4,
            height: 4,
        }
    }

    #[test]
    fn a_buffer_gets_everything_that_changed_since_it_was_last_written() {
        let mut stale: Vec<Option<Vec<PixelRect>>> = vec![None, None];
        assert_eq!(plan_upload(&mut stale, 0, &[px(0, 0)]), None);
        assert_eq!(plan_upload(&mut stale, 1, &[px(8, 8)]), None);
        assert_eq!(
            plan_upload(&mut stale, 0, &[px(16, 16)]),
            Some(vec![px(8, 8), px(16, 16)])
        );
        assert_eq!(plan_upload(&mut stale, 1, &[]), Some(vec![px(16, 16)]));
        assert_eq!(
            plan_upload(&mut stale, 1, &[px(1, 1)]),
            Some(vec![px(1, 1)])
        );
        assert_eq!(plan_upload(&mut stale, 5, &[px(1, 1)]), None);
    }

    #[test]
    fn a_wide_area_becomes_whole_rows_and_a_narrow_one_stays() {
        let a = PixelRect {
            x: 10,
            y: 3,
            width: 50,
            height: 7,
        };
        assert_eq!(
            widen(a, 100),
            PixelRect {
                x: 0,
                width: 100,
                ..a
            }
        );
        assert_eq!(widen(a, 101), a);
    }

    #[test]
    fn a_buffer_that_fell_too_far_behind_is_written_in_full() {
        let mut stale: Vec<Option<Vec<PixelRect>>> = vec![Some(Vec::new()), Some(Vec::new())];
        for i in 0..=MAX_STALE_AREAS {
            plan_upload(&mut stale, 0, &[px(i, 0)]);
        }
        assert_eq!(plan_upload(&mut stale, 1, &[]), None);
        assert_eq!(stale[1], Some(Vec::new()));
    }

    fn pacing(frame_pending: bool, starved: bool) -> Pacing {
        Pacing {
            configured: true,
            frame_pending,
            starved,
        }
    }

    #[test]
    fn an_idle_window_draws_nothing_and_sets_no_timer() {
        let now = Instant::now();
        let p = pacing(false, false);
        assert!(!p.should_draw(false, None, now));
        assert_eq!(p.deadline(None), None);
        assert!(
            !due(None, now),
            "an empty draw with no motion commits nothing"
        );
    }

    #[test]
    fn motion_draws_once_per_callback() {
        let now = Instant::now();
        assert!(pacing(false, false).should_draw(false, Some(now), now));
        assert!(
            due(Some(now), now),
            "an empty motion frame still asks for a callback"
        );
        let waiting = pacing(true, false);
        assert!(!waiting.should_draw(false, Some(now), now));
        assert!(!waiting.should_draw(true, Some(now), now));
        assert_eq!(
            waiting.deadline(Some(now)),
            None,
            "a pending callback sets no timer"
        );
        let unconfigured = Pacing {
            configured: false,
            ..pacing(false, false)
        };
        assert!(!unconfigured.should_draw(true, Some(now), now));
        assert_eq!(unconfigured.deadline(Some(now)), None);
    }

    #[test]
    fn a_delay_sets_a_timer_and_draws_nothing_early() {
        let now = Instant::now();
        let later = now + Duration::from_millis(250);
        let p = pacing(false, false);
        assert!(!p.should_draw(false, Some(later), now));
        assert_eq!(p.deadline(Some(later)), Some(later));
        assert!(p.should_draw(false, Some(later), later));
    }

    #[test]
    fn a_window_without_free_buffers_does_not_spin() {
        let now = Instant::now();
        let p = pacing(false, true);
        assert!(!p.should_draw(false, Some(now), now));
        assert_eq!(p.deadline(Some(now)), None);
        assert!(
            p.should_draw(true, Some(now), now),
            "a real change still tries"
        );
    }

    struct CpuOnlyApp;

    impl App for CpuOnlyApp {
        fn event(&mut self, _event: &Event) -> Reply {
            Reply::default()
        }

        fn draw(&mut self, _canvas: &mut Canvas) -> Vec<PixelRect> {
            Vec::new()
        }

        fn clipboard(&mut self) -> Vec<ClipboardRequest> {
            Vec::new()
        }

        fn accessibility(&mut self, _title: &str, _full: bool) -> accesskit::TreeUpdate {
            accesskit::TreeUpdate {
                nodes: Vec::new(),
                tree: None,
                tree_id: accesskit::TreeId::ROOT,
                focus: accesskit::NodeId(0),
            }
        }

        fn text_input(&mut self) -> Option<crate::platform::ime::TextInput> {
            None
        }

        fn tick(&mut self, _now: Instant) -> Reply {
            Reply::default()
        }

        fn wake(&mut self) -> Option<Instant> {
            None
        }
    }

    #[test]
    fn worker_wakes_poll_and_rearms_after_drain() {
        let fd = WakeFd::new().unwrap();
        let mut rt = crate::ui::Runtime::new(
            StaticProgram,
            crate::style::cascade::Stylist::new(Default::default()),
            crate::layout::FixedAdvance,
        );
        rt.connect(fd.waker());
        let ready = || {
            rustix::event::poll(
                &mut [fd.poll_fd()],
                Some(&Timespec {
                    tv_sec: 0,
                    tv_nsec: 0,
                }),
            )
            .unwrap()
        };
        for _ in 0..2 {
            assert_eq!(ready(), 0);
            let tx = rt.sender().clone();
            let (sent, received) = std::sync::mpsc::sync_channel(0);
            let worker = std::thread::spawn(move || {
                tx.send(()).unwrap();
                sent.send(()).unwrap();
                tx.send(()).unwrap();
                sent.send(()).unwrap();
                tx.send(()).unwrap();
            });
            received.recv().unwrap();
            assert_eq!(ready(), 1);
            received.recv().unwrap();
            worker.join().unwrap();
            assert_eq!(fd.drain(), 1);
            assert_eq!(ready(), 0);
            assert!(rt.task_deadline().is_some());
            assert!(!rt.advance(Duration::ZERO).redraw);
            assert_eq!(rt.task_deadline(), None);
        }
    }

    struct StaticProgram;

    impl crate::ui::Program for StaticProgram {
        type Msg = ();

        fn view(&self) -> crate::ui::El<Self::Msg> {
            crate::ui::el("div").style("width: 40px; height: 20px; background: #369")
        }

        fn update(&mut self, _msg: Self::Msg, _cx: &mut crate::ui::Context<Self::Msg>) {}
    }

    #[test]
    fn deferred_content_cannot_receive_activation_but_lock_and_resize_are_delivered() {
        assert!(requires_presented_target(&Event::PointerButton {
            button: Button::Left,
            pressed: false
        }));
        assert!(requires_presented_target(&Event::TouchDown {
            id: 1,
            x: 4.,
            y: 8.
        }));
        let key = |key| {
            Event::Key(KeyEvent {
                key,
                modifiers: super::super::Modifiers {
                    ctrl: true,
                    ..Default::default()
                },
                pressed: true,
                repeat: false,
                text: None,
            })
        };
        assert!(requires_presented_target(&key(super::super::Key::Enter)));
        assert!(!requires_presented_target(&key(super::super::Key::Char(
            'l'
        ))));
        assert!(!requires_presented_target(&Event::Resized {
            width: 128.,
            height: 86.,
            scale: 2.
        }));
    }

    #[test]
    fn gpu_prepare_skips_unchanged_frames_and_falls_back_for_cpu_only_apps() {
        let surface = crate::raster::SurfaceInfo::new(100, 80, 1.0, Rgba::WHITE);
        let mut cpu_only = CpuOnlyApp;
        assert!(matches!(
            prepare_for_gpu(&mut cpu_only, surface, false),
            GpuPrepareStep::Fallback
        ));

        let stylist = crate::style::cascade::Stylist::new(crate::css::sheet::MediaEnv {
            width: 100.0,
            height: 80.0,
            ..Default::default()
        });
        let mut runtime =
            crate::ui::Runtime::new(StaticProgram, stylist, crate::layout::FixedAdvance);
        assert!(matches!(
            prepare_for_gpu(&mut runtime, surface, false),
            GpuPrepareStep::Render(list) if !list.items.is_empty()
        ));
        assert!(matches!(
            prepare_for_gpu(&mut runtime, surface, false),
            GpuPrepareStep::Skip
        ));
    }

    #[test]
    fn gpu_deferred_frame_retries_unchanged_display_list_until_presented() {
        let surface = crate::raster::SurfaceInfo::new(100, 80, 1.0, Rgba::WHITE);
        let stylist = crate::style::cascade::Stylist::new(crate::css::sheet::MediaEnv {
            width: 100.0,
            height: 80.0,
            ..Default::default()
        });
        let mut runtime =
            crate::ui::Runtime::new(StaticProgram, stylist, crate::layout::FixedAdvance);

        let mut deferred = false;
        let first_len = match prepare_for_gpu(&mut runtime, surface, deferred) {
            GpuPrepareStep::Render(list) => list.items.len(),
            _ => panic!("expected initial Render"),
        };
        assert!(first_len > 0);
        deferred = true;

        let retry_len = match prepare_for_gpu(&mut runtime, surface, deferred) {
            GpuPrepareStep::Render(list) => list.items.len(),
            _ => panic!("expected retry Render while deferred"),
        };
        assert_eq!(retry_len, first_len);
        let mut mode = 0u8;
        let mut fallback = Some("shm");
        let outcome = present_with_fallback(
            &mut mode,
            &mut fallback,
            |_| Ok(PresentOutcome::Deferred),
            |_| unreachable!(),
        )
        .expect("deferred passes through");
        assert_eq!(outcome, PresentOutcome::Deferred);
        assert_eq!(fallback, Some("shm"));
        deferred = false;

        assert!(matches!(
            prepare_for_gpu(&mut runtime, surface, deferred),
            GpuPrepareStep::Skip
        ));
    }

    #[test]
    fn runtime_gpu_fallback_replaces_presenter_and_renders_via_cpu() {
        #[derive(PartialEq, Eq, Debug)]
        enum Mode {
            Gpu,
            Cpu,
        }
        let mut active = Mode::Gpu;
        let mut fallback = Some("shm");
        let mut cpu_presents = 0usize;

        let first = present_with_fallback(
            &mut active,
            &mut fallback,
            |mode| match mode {
                Mode::Gpu => Ok(PresentOutcome::FallbackToCpu),
                Mode::Cpu => {
                    cpu_presents += 1;
                    Ok(PresentOutcome::Presented { committed: false })
                }
            },
            |shm| {
                assert_eq!(shm, "shm");
                Mode::Cpu
            },
        )
        .expect("fallback succeeds");
        assert_eq!(first, PresentOutcome::Presented { committed: false });
        assert_eq!(active, Mode::Cpu);
        assert_eq!(fallback, None);
        assert_eq!(cpu_presents, 1);

        let second = present_with_fallback(
            &mut active,
            &mut fallback,
            |mode| {
                assert_eq!(*mode, Mode::Cpu);
                cpu_presents += 1;
                Ok(PresentOutcome::Presented { committed: false })
            },
            |_| unreachable!(),
        )
        .expect("stays on cpu");
        assert_eq!(second, PresentOutcome::Presented { committed: false });
        assert_eq!(cpu_presents, 2);

        let exhausted = present_with_fallback(
            &mut active,
            &mut fallback,
            |_| Ok(PresentOutcome::FallbackToCpu),
            |_| unreachable!(),
        );
        assert!(exhausted.is_err());
    }

    #[test]
    fn the_buttons_follow_what_the_compositor_says_once_it_configures_the_window() {
        use crate::platform::WindowCommand::Close;
        use xdg_toplevel::WmCapabilities::{Maximize, Minimize};
        use zxdg_toplevel_decoration_v1::Mode::{ClientSide, ServerSide};
        let values = |values: &[u32]| values.iter().flat_map(|v| v.to_ne_bytes()).collect();
        let states = |maximized: bool| xdg_toplevel::Event::Configure {
            width: 640,
            height: 400,
            states: values(if maximized {
                &[xdg_toplevel::State::Maximized as u32]
            } else {
                &[]
            }),
        };
        let can = |list: &[xdg_toplevel::WmCapabilities]| xdg_toplevel::Event::WmCapabilities {
            capabilities: values(&list.iter().map(|&c| c as u32).collect::<Vec<_>>()),
        };
        let mut toplevel = Configure::default();
        let usual = TitleBarState::default();
        assert_eq!(toplevel.title_bar(None), usual);

        toplevel.describe(&can(&[]));
        toplevel.describe(&states(true));
        assert_eq!(toplevel.title_bar(None), usual);
        toplevel.commit();
        let told = toplevel.title_bar(None);
        assert!(told.maximized);
        assert_eq!(told.buttons, WindowButtons::new([], [Close]));

        toplevel.describe(&can(&[Minimize, Maximize]));
        toplevel.describe(&states(false));
        toplevel.decorated(WEnum::Value(ServerSide));
        assert_eq!(toplevel.title_bar(None), told);
        toplevel.commit();
        let framed = toplevel.title_bar(None);
        assert!(!framed.maximized);
        assert_eq!(framed.buttons, WindowButtons::new([], []));

        toplevel.decorated(WEnum::Value(ClientSide));
        toplevel.commit();
        assert_eq!(toplevel.title_bar(None), usual);
    }

    #[test]
    fn an_older_compositor_that_draws_the_frame_leaves_no_buttons_to_the_app() {
        use crate::platform::WindowCommand::Close;
        use zxdg_toplevel_decoration_v1::Mode::{ClientSide, ServerSide};
        let mut toplevel = Configure::default();
        toplevel.decorated(WEnum::Value(ServerSide));
        toplevel.commit();
        let none = WindowButtons::new([], []);
        assert_eq!(toplevel.title_bar(None).buttons, none);

        toplevel.decorated(WEnum::Value(ClientSide));
        toplevel.commit();
        assert_eq!(toplevel.title_bar(None), TitleBarState::default());

        toplevel.decorated(WEnum::Value(ServerSide));
        toplevel.describe(&xdg_toplevel::Event::WmCapabilities {
            capabilities: Vec::new(),
        });
        toplevel.commit();
        let close = WindowButtons::new([], [Close]);
        assert_eq!(toplevel.title_bar(None).buttons, close);
    }

    #[test]
    fn a_session_reset_waits_for_a_frame_and_repeats_the_title_bar() {
        let mut session = SessionHost::default();
        assert!(!session.awaiting);
        assert!(!session.bar.notice.stale(TitleBarState::default()));
        session.reset();
        assert!(session.awaiting);
        assert!(session.bar.notice.stale(TitleBarState::default()));
    }

    #[test]
    fn wayland_skipped_frame_keeps_awaiting_session_blocked_until_presented() {
        let mut input_blocked = true;
        let mut awaiting_session = true;

        apply_draw_gate(
            PresentOutcome::Skipped,
            &mut input_blocked,
            &mut awaiting_session,
        );
        assert!(awaiting_session);
        assert!(input_blocked);

        apply_draw_gate(
            PresentOutcome::Presented { committed: true },
            &mut input_blocked,
            &mut awaiting_session,
        );
        assert!(!awaiting_session);
        assert!(!input_blocked);

        apply_draw_gate(
            PresentOutcome::Skipped,
            &mut input_blocked,
            &mut awaiting_session,
        );
        assert!(!awaiting_session);
        assert!(!input_blocked);
    }

    #[test]
    fn wayland_cut_preserves_selection_when_clipboard_write_fails() {
        struct FieldProgram(String);
        impl crate::ui::Program for FieldProgram {
            type Msg = String;
            fn view(&self) -> crate::ui::El<String> {
                crate::ui::el("input")
                    .id("note")
                    .attr("value", &self.0)
                    .on_input(|s| s)
            }
            fn update(&mut self, msg: String, _cx: &mut crate::ui::Context<String>) {
                self.0 = msg;
            }
        }

        let stylist = crate::style::cascade::Stylist::new(crate::css::sheet::MediaEnv {
            width: 300.0,
            height: 80.0,
            ..Default::default()
        });
        let mut runtime = crate::ui::Runtime::new(
            FieldProgram("alpha".into()),
            stylist,
            crate::layout::FixedAdvance,
        );
        let input = runtime
            .view()
            .doc
            .descendants(runtime.view().doc.root())
            .into_iter()
            .find(|&n| {
                runtime
                    .view()
                    .doc
                    .element(n)
                    .is_some_and(|e| e.id.as_deref() == Some("note"))
            })
            .unwrap();
        runtime.view_mut().focus(Some(input), true);

        let select_all = Event::Key(KeyEvent {
            key: crate::platform::Key::Char('a'),
            pressed: true,
            repeat: false,
            text: None,
            modifiers: crate::platform::Modifiers {
                ctrl: true,
                ..Default::default()
            },
        });
        let cut = Event::Key(KeyEvent {
            key: crate::platform::Key::Char('x'),
            pressed: true,
            repeat: false,
            text: None,
            modifiers: crate::platform::Modifiers {
                ctrl: true,
                ..Default::default()
            },
        });

        let _ = dispatch_wayland_event(&mut runtime, &select_all, &mut |_| unreachable!());
        let mut copied = None;
        let _ = dispatch_wayland_event(&mut runtime, &cut, &mut |secret| {
            copied = Some(secret.expose().to_string());
            false
        });
        assert_eq!(copied.as_deref(), Some("alpha"));
        assert_eq!(runtime.program.0, "alpha");

        let repeated_cut = Event::Key(KeyEvent {
            key: crate::platform::Key::Char('x'),
            pressed: true,
            repeat: true,
            text: None,
            modifiers: crate::platform::Modifiers {
                ctrl: true,
                ..Default::default()
            },
        });
        let _ = dispatch_wayland_event(&mut runtime, &repeated_cut, &mut |_| false);
        assert_eq!(runtime.program.0, "alpha");

        let _ = dispatch_wayland_event(&mut runtime, &cut, &mut |secret| {
            copied = Some(secret.expose().to_string());
            true
        });
        assert_eq!(copied.as_deref(), Some("alpha"));
        assert_eq!(runtime.program.0, "");
    }

    #[test]
    fn prepare_for_gpu_distinguishes_empty_from_unchanged_skip() {
        struct EmptyApp;
        impl App for EmptyApp {
            fn event(&mut self, _: &Event) -> Reply {
                Reply::default()
            }
            fn draw(&mut self, _: &mut Canvas) -> Vec<PixelRect> {
                Vec::new()
            }
            fn prepare(
                &mut self,
                _: crate::raster::SurfaceInfo,
            ) -> Option<crate::view::PreparedFrame<'_>> {
                Some(crate::view::PreparedFrame::Empty)
            }
            fn clipboard(&mut self) -> Vec<ClipboardRequest> {
                Vec::new()
            }
            fn accessibility(&mut self, _: &str, _: bool) -> accesskit::TreeUpdate {
                accesskit::TreeUpdate {
                    nodes: Vec::new(),
                    tree: None,
                    tree_id: accesskit::TreeId::ROOT,
                    focus: accesskit::NodeId(0),
                }
            }
            fn text_input(&mut self) -> Option<crate::platform::ime::TextInput> {
                None
            }
            fn tick(&mut self, _: Instant) -> Reply {
                Reply::default()
            }
            fn wake(&mut self) -> Option<Instant> {
                None
            }
        }

        let surface = crate::raster::SurfaceInfo::new(100, 80, 1.0, Rgba::WHITE);
        let mut empty = EmptyApp;
        assert!(matches!(
            prepare_for_gpu(&mut empty, surface, false),
            GpuPrepareStep::Empty
        ));
        assert!(matches!(
            prepare_for_gpu(&mut empty, surface, true),
            GpuPrepareStep::Empty
        ));
    }

    #[test]
    fn toplevel_states_detects_maximized_flag() {
        let mut raw = Vec::new();
        raw.extend_from_slice(&(xdg_toplevel::State::Activated as u32).to_ne_bytes());
        assert!(!toplevel_states_has_maximized(&raw));
        raw.extend_from_slice(&(xdg_toplevel::State::Maximized as u32).to_ne_bytes());
        assert!(toplevel_states_has_maximized(&raw));
        assert!(!toplevel_states_has_maximized(&[1, 0, 0]));
    }

    #[test]
    fn window_support_comes_from_capabilities_and_the_decoration_mode() {
        use xdg_toplevel::WmCapabilities::{Fullscreen, Maximize, Minimize, WindowMenu};
        let bytes = |values: &[u32]| -> Vec<u8> {
            values
                .iter()
                .flat_map(|value| value.to_ne_bytes())
                .collect()
        };
        let all = bytes(&[WindowMenu, Maximize, Fullscreen, Minimize].map(|c| c as u32));
        let no_minimize = bytes(&[Fullscreen, Maximize].map(|c| c as u32));
        let mut torn = no_minimize.clone();
        torn.extend_from_slice(&(Minimize as u32).to_ne_bytes()[..3]);
        let support = |minimize, maximize, title_bar| Support {
            minimize,
            maximize,
            title_bar,
        };
        for (name, capabilities, server_side, expected) in [
            ("GNOME", Some(&all), false, support(true, true, false)),
            ("KDE", Some(&all), true, support(true, true, true)),
            (
                "Hyprland",
                Some(&no_minimize),
                true,
                support(false, true, false),
            ),
            (
                "sway",
                Some(&bytes(&[Fullscreen as u32])),
                true,
                support(false, false, false),
            ),
            ("no frame", None, false, support(true, true, false)),
            ("Plasma 5", None, true, support(true, true, true)),
            (
                "empty",
                Some(&Vec::new()),
                true,
                support(false, false, false),
            ),
            (
                "unknown",
                Some(&bytes(&[0, 99, u32::MAX])),
                true,
                support(false, false, false),
            ),
            ("torn", Some(&torn), true, support(false, true, false)),
            (
                "one byte",
                Some(&vec![4]),
                true,
                support(false, false, false),
            ),
        ] {
            let toplevel = Toplevel {
                maximized: false,
                server_side,
                capabilities: capabilities.map(|values| Capabilities::parse(values)),
            };
            assert_eq!(toplevel.support(), expected, "{name}");
        }
    }
}
