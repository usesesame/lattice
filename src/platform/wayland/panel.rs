use super::{MAX_LOGICAL, State};
use crate::platform::panel::{Place, place};
use rustix::fs::MemfdFlags;
use std::os::fd::AsFd;
use wayland_client::globals::GlobalList;
use wayland_client::protocol::{
    wl_buffer::WlBuffer, wl_compositor::WlCompositor, wl_shm, wl_subcompositor::WlSubcompositor,
    wl_subsurface::WlSubsurface, wl_surface::WlSurface,
};
use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop};
use wayland_protocols::wp::viewporter::client::{
    wp_viewport::WpViewport, wp_viewporter::WpViewporter,
};
use wayland_protocols_wlr::layer_shell::v1::client::{
    zwlr_layer_shell_v1::{Layer, ZwlrLayerShellV1},
    zwlr_layer_surface_v1::{self, Anchor, KeyboardInteractivity, ZwlrLayerSurfaceV1},
};

pub(super) struct Overlay {
    compositor: WlCompositor,
    subcompositor: WlSubcompositor,
    viewporter: WpViewporter,
    layers: ZwlrLayerShellV1,
    clear: WlBuffer,
}

impl Overlay {
    pub fn find(
        globals: &GlobalList,
        compositor: &WlCompositor,
        shm: &wl_shm::WlShm,
        viewporter: Option<&WpViewporter>,
        qh: &QueueHandle<State>,
    ) -> Option<Self> {
        let layers = globals.bind(qh, 1..=4, ()).ok()?;
        let subcompositor = globals.bind(qh, 1..=1, ()).ok()?;
        let viewporter = viewporter?.clone();
        let pixel = rustix::fs::memfd_create("lattice-clear", MemfdFlags::CLOEXEC).ok()?;
        rustix::fs::ftruncate(&pixel, 4).ok()?;
        let pool = shm.create_pool(pixel.as_fd(), 4, qh, ());
        let clear = pool.create_buffer(0, 1, 1, 4, wl_shm::Format::Argb8888, qh, ());
        pool.destroy();
        Some(Self {
            compositor: compositor.clone(),
            subcompositor,
            viewporter,
            layers,
            clear,
        })
    }

    pub fn open(
        &self,
        surface: &WlSurface,
        size: (i32, i32),
        name: &str,
        qh: &QueueHandle<State>,
    ) -> Panel {
        let backdrop = self.compositor.create_surface(qh, ());
        let layer =
            self.layers
                .get_layer_surface(&backdrop, None, Layer::Overlay, name.into(), qh, ());
        layer.set_anchor(Anchor::all());
        layer.set_exclusive_zone(-1);
        layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
        let part = self
            .subcompositor
            .get_subsurface(surface, &backdrop, qh, ());
        part.set_desync();
        let stretch = self.viewporter.get_viewport(&backdrop, qh, ());
        backdrop.commit();
        Panel {
            backdrop,
            layer,
            part,
            stretch,
            clear: self.clear.clone(),
            size,
            place: None,
        }
    }
}

pub(super) struct Panel {
    backdrop: WlSurface,
    layer: ZwlrLayerSurfaceV1,
    part: WlSubsurface,
    stretch: WpViewport,
    clear: WlBuffer,
    size: (i32, i32),
    place: Option<Place>,
}

impl Panel {
    pub fn is_behind(&self, surface: &WlSurface) -> bool {
        &self.backdrop == surface
    }

    pub fn origin(&self) -> (i32, i32) {
        self.place.map_or((0, 0), |place| (place.x, place.y))
    }

    fn fill(&mut self, screen: (i32, i32)) -> (i32, i32) {
        let screen = (
            screen.0.clamp(1, MAX_LOGICAL),
            screen.1.clamp(1, MAX_LOGICAL),
        );
        let place = place(screen, self.size);
        self.place = Some(place);
        self.part.set_position(place.x, place.y);
        self.stretch.set_destination(screen.0, screen.1);
        self.backdrop.attach(Some(&self.clear), 0, 0);
        self.backdrop.damage_buffer(0, 0, 1, 1);
        self.backdrop.commit();
        (place.width, place.height)
    }

    pub fn close(self) {
        self.part.destroy();
        self.stretch.destroy();
        self.layer.destroy();
        self.backdrop.destroy();
    }
}

impl Dispatch<ZwlrLayerSurfaceV1, ()> for State {
    fn event(
        state: &mut Self,
        layer: &ZwlrLayerSurfaceV1,
        event: zwlr_layer_surface_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(panel) = state.panel_mut().filter(|panel| &panel.layer == layer) else {
            return;
        };
        match event {
            zwlr_layer_surface_v1::Event::Configure {
                serial,
                width,
                height,
            } => {
                layer.ack_configure(serial);
                let side = |v: u32| i32::try_from(v).unwrap_or(MAX_LOGICAL);
                let size = panel.fill((side(width), side(height)));
                state.settle(size);
            }
            zwlr_layer_surface_v1::Event::Closed => state.ask_to_close(),
            _ => {}
        }
    }
}

delegate_noop!(State: ignore ZwlrLayerShellV1);
delegate_noop!(State: ignore WlSubcompositor);
delegate_noop!(State: ignore WlSubsurface);
