//! Wayland `Dispatch` state machine for [`super::wayland`].

use std::collections::HashMap;
use std::fs::File;
use std::io::Write;
use std::thread;

use wayland_client::protocol::{
    wl_data_device, wl_data_device_manager, wl_data_offer, wl_data_source, wl_keyboard, wl_pointer,
    wl_registry, wl_seat,
};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, WEnum};

use crate::linux_proto::{LinuxClipboardData, WaylandSerialTracker};

pub(super) struct WaylandState {
    pub(super) seat: Option<wl_seat::WlSeat>,
    pub(super) keyboard: Option<wl_keyboard::WlKeyboard>,
    pub(super) pointer: Option<wl_pointer::WlPointer>,
    pub(super) data_device_manager: Option<wl_data_device_manager::WlDataDeviceManager>,
    pub(super) data_device: Option<wl_data_device::WlDataDevice>,
    pub(super) serials: WaylandSerialTracker,
    pub(super) pending_offers: HashMap<wayland_client::backend::ObjectId, Vec<String>>,
    pub(super) selection_offer: Option<(wl_data_offer::WlDataOffer, Vec<String>)>,
    pub(super) owned_source: Option<wl_data_source::WlDataSource>,
    pub(super) owned_data: Option<LinuxClipboardData>,
}

impl WaylandState {
    pub(super) fn new() -> Self {
        Self {
            seat: None,
            keyboard: None,
            pointer: None,
            data_device_manager: None,
            data_device: None,
            serials: WaylandSerialTracker::default(),
            pending_offers: HashMap::new(),
            selection_offer: None,
            owned_source: None,
            owned_data: None,
        }
    }

    pub(super) fn ensure_data_device(&mut self, qh: &QueueHandle<Self>) {
        if self.data_device.is_none()
            && let (Some(mgr), Some(seat)) = (&self.data_device_manager, &self.seat)
        {
            self.data_device = Some(mgr.get_data_device(seat, qh, ()));
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, ()> for WaylandState {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = event
        {
            if interface == "wl_seat" && state.seat.is_none() {
                state.seat = Some(registry.bind::<wl_seat::WlSeat, _, _>(
                    name,
                    version.min(7),
                    qh,
                    (),
                ));
                state.ensure_data_device(qh);
            } else if interface == "wl_data_device_manager" && state.data_device_manager.is_none()
            {
                state.data_device_manager =
                    Some(registry.bind::<wl_data_device_manager::WlDataDeviceManager, _, _>(
                        name,
                        version.min(3),
                        qh,
                        (),
                    ));
                state.ensure_data_device(qh);
            }
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for WaylandState {
    fn event(
        state: &mut Self,
        seat: &wl_seat::WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(caps),
        } = event
        {
            if caps.contains(wl_seat::Capability::Keyboard) && state.keyboard.is_none() {
                state.keyboard = Some(seat.get_keyboard(qh, ()));
            }
            if caps.contains(wl_seat::Capability::Pointer) && state.pointer.is_none() {
                state.pointer = Some(seat.get_pointer(qh, ()));
            }
        }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for WaylandState {
    fn event(
        state: &mut Self,
        _: &wl_keyboard::WlKeyboard,
        event: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_keyboard::Event::Enter { serial, .. }
            | wl_keyboard::Event::Leave { serial, .. }
            | wl_keyboard::Event::Key { serial, .. }
            | wl_keyboard::Event::Modifiers { serial, .. } => state.serials.record(serial),
            _ => {}
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for WaylandState {
    fn event(
        state: &mut Self,
        _: &wl_pointer::WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_pointer::Event::Enter { serial, .. }
            | wl_pointer::Event::Leave { serial, .. }
            | wl_pointer::Event::Button { serial, .. } => state.serials.record(serial),
            _ => {}
        }
    }
}

impl Dispatch<wl_data_device_manager::WlDataDeviceManager, ()> for WaylandState {
    fn event(
        _: &mut Self,
        _: &wl_data_device_manager::WlDataDeviceManager,
        _: wl_data_device_manager::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_data_offer::WlDataOffer, ()> for WaylandState {
    fn event(
        state: &mut Self,
        offer: &wl_data_offer::WlDataOffer,
        event: wl_data_offer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_data_offer::Event::Offer { mime_type } = event {
            if let Some((active, mimes)) = state.selection_offer.as_mut()
                && active.id() == offer.id()
            {
                mimes.push(mime_type);
            } else {
                state
                    .pending_offers
                    .entry(offer.id())
                    .or_default()
                    .push(mime_type);
            }
        }
    }
}

impl Dispatch<wl_data_device::WlDataDevice, ()> for WaylandState {
    fn event(
        state: &mut Self,
        _: &wl_data_device::WlDataDevice,
        event: wl_data_device::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_device::Event::DataOffer { id } => {
                state.pending_offers.entry(id.id()).or_default();
            }
            wl_data_device::Event::Selection { id } => {
                if let Some((old, _)) = state.selection_offer.take() {
                    old.destroy();
                }
                if let Some(offer) = id {
                    let mimes = state.pending_offers.remove(&offer.id()).unwrap_or_default();
                    state.selection_offer = Some((offer, mimes));
                }
            }
            wl_data_device::Event::Enter {
                id: Some(offer), ..
            } => {
                let _ = state.pending_offers.remove(&offer.id());
                offer.destroy();
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_data_source::WlDataSource, ()> for WaylandState {
    fn event(
        state: &mut Self,
        source: &wl_data_source::WlDataSource,
        event: wl_data_source::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_source::Event::Send { mime_type, fd } => {
                if let Some(data) = state.owned_data.as_ref()
                    && let Some(raw) = data.bytes_for_mime(&mime_type)
                {
                    let bytes = raw.to_vec();
                    if bytes.len() <= 32 * 1024 {
                        let mut file = File::from(fd);
                        let _ = file.write_all(&bytes);
                    } else {
                        let _ = thread::Builder::new()
                            .name("nv-wl-clip-send".into())
                            .spawn(move || {
                                let mut file = File::from(fd);
                                let _ = file.write_all(&bytes);
                            });
                    }
                }
            }
            wl_data_source::Event::Cancelled => {
                if state
                    .owned_source
                    .as_ref()
                    .is_some_and(|s| s.id() == source.id())
                {
                    state.owned_source = None;
                    state.owned_data = None;
                }
                source.destroy();
            }
            _ => {}
        }
    }
}
