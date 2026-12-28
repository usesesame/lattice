use super::State;
use wayland_client::globals::GlobalList;
use wayland_client::protocol::{wl_data_source::WlDataSource, wl_seat::WlSeat};
use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop, event_created_child};
use wayland_protocols::ext::data_control::v1::client::{
    ext_data_control_device_v1::{self, ExtDataControlDeviceV1},
    ext_data_control_manager_v1::ExtDataControlManagerV1,
    ext_data_control_offer_v1::ExtDataControlOfferV1,
    ext_data_control_source_v1::{self, ExtDataControlSourceV1},
};

pub(super) struct Background {
    manager: ExtDataControlManagerV1,
    seat: WlSeat,
}

pub(super) enum Source {
    Window(WlDataSource),
    Background(ExtDataControlSourceV1, ExtDataControlDeviceV1),
}

impl Background {
    pub fn find(
        globals: &GlobalList,
        seat: Option<&WlSeat>,
        qh: &QueueHandle<State>,
    ) -> Option<Self> {
        Some(Self {
            seat: seat?.clone(),
            manager: globals.bind(qh, 1..=1, ()).ok()?,
        })
    }

    pub fn offer(&self, qh: &QueueHandle<State>, id: u64, mimes: &[&str]) -> Source {
        let source = self.manager.create_data_source(qh, id);
        for mime in mimes {
            source.offer((*mime).to_owned());
        }
        let device = self.manager.get_data_device(&self.seat, qh, ());
        device.set_selection(Some(&source));
        Source::Background(source, device)
    }

    pub fn close(self) {
        self.manager.destroy();
    }
}

impl Source {
    pub fn destroy(&self) {
        match self {
            Self::Window(source) => source.destroy(),
            Self::Background(source, device) => {
                source.destroy();
                device.destroy();
            }
        }
    }
}

impl Dispatch<ExtDataControlSourceV1, u64> for State {
    fn event(
        state: &mut Self,
        source: &ExtDataControlSourceV1,
        event: ext_data_control_source_v1::Event,
        id: &u64,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            ext_data_control_source_v1::Event::Send { mime_type, fd } => {
                state.clip.send(*id, &mime_type, fd);
            }
            ext_data_control_source_v1::Event::Cancelled => {
                state.clip.cancelled(*id);
                source.destroy();
            }
            _ => {}
        }
    }
}

impl Dispatch<ExtDataControlDeviceV1, ()> for State {
    fn event(
        _: &mut Self,
        _: &ExtDataControlDeviceV1,
        event: ext_data_control_device_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let ext_data_control_device_v1::Event::Selection { id: Some(offer) }
        | ext_data_control_device_v1::Event::PrimarySelection { id: Some(offer) } = event
        {
            offer.destroy();
        }
    }

    event_created_child!(State, ExtDataControlDeviceV1, [
        ext_data_control_device_v1::EVT_DATA_OFFER_OPCODE => (ExtDataControlOfferV1, ()),
    ]);
}

delegate_noop!(State: ignore ExtDataControlOfferV1);
delegate_noop!(State: ExtDataControlManagerV1);
