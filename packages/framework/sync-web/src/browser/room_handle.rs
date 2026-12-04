//! `BrowserRoomHandle` adapter unifying `nativeview-sync-dioxus` and `nativeview-sync-view`
//! `RoomHandle` inside `wasm_impl`.

use std::rc::Rc;

use nativeview_sync::{Shared, SyncClient};

use super::BrowserSyncClock;

#[derive(Clone, Copy)]
pub(crate) enum MappedOutboundWake {
    Sync,
    Presence,
}

pub(crate) trait BrowserRoomHandle: Clone + 'static {
    fn set_browser_clock(&self);
    fn with_sync_client_mut<R>(&self, f: impl FnOnce(&mut SyncClient) -> R) -> Option<R>;
    fn clear_cursor(&self);
    fn set_mapped_outbound_cb(&self, cb: Rc<dyn Fn(MappedOutboundWake)>) -> u64;
}

#[cfg(feature = "dioxus")]
impl BrowserRoomHandle for nativeview_sync_dioxus::RoomHandle {
    fn set_browser_clock(&self) {
        self.set_clock(Shared::new(BrowserSyncClock::new()));
    }

    fn with_sync_client_mut<R>(&self, f: impl FnOnce(&mut SyncClient) -> R) -> Option<R> {
        self.with_client_mut(f)
    }

    fn clear_cursor(&self) {
        self.clear_local_cursor();
    }

    fn set_mapped_outbound_cb(&self, cb: Rc<dyn Fn(MappedOutboundWake)>) -> u64 {
        self.set_outbound_callback(Shared::new(move |kind| {
            let mapped = match kind {
                nativeview_sync_dioxus::OutboundWakeKind::Presence => MappedOutboundWake::Presence,
                nativeview_sync_dioxus::OutboundWakeKind::SyncDelta
                | nativeview_sync_dioxus::OutboundWakeKind::Lifecycle => MappedOutboundWake::Sync,
            };
            cb(mapped);
        }))
    }
}

#[cfg(feature = "view")]
impl BrowserRoomHandle for nativeview_sync_view::RoomHandle {
    fn set_browser_clock(&self) {
        self.set_clock(Shared::new(BrowserSyncClock::new()));
    }

    fn with_sync_client_mut<R>(&self, f: impl FnOnce(&mut SyncClient) -> R) -> Option<R> {
        self.with_client_mut(f)
    }

    fn clear_cursor(&self) {
        self.clear_local_cursor();
    }

    fn set_mapped_outbound_cb(&self, cb: Rc<dyn Fn(MappedOutboundWake)>) -> u64 {
        self.set_outbound_callback(Shared::new(move |kind| {
            let mapped = match kind {
                nativeview_sync_view::OutboundWakeKind::Presence => MappedOutboundWake::Presence,
                nativeview_sync_view::OutboundWakeKind::SyncDelta
                | nativeview_sync_view::OutboundWakeKind::Lifecycle => MappedOutboundWake::Sync,
            };
            cb(mapped);
        }))
    }
}
