//! Zero-Dioxus reactive multiplayer & live SDUI bridge (`nativeview-sync-view`) built on
//! `nativeview-sync`, `nativeview-reactive`, and `nativeview-view`.
//!
//! Portable across native desktop/mobile/server and `wasm32-unknown-unknown` with zero `dioxus-*`,
//! `tokio`, `hyper`, `axum`, `web-sys`, `wasm-bindgen`, or `serde_json` dependencies.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod bridge;
pub mod hooks;
pub mod live_slot;
pub mod presence_hooks;
pub use nativeview_sync::{clock, presence_state, runtime};

pub use bridge::{
    use_room, use_room_status, use_sync_room, ReactiveRoomProvider, RoomProvider, SyncBridge,
    UseRoomStatus,
};
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub use clock::SystemSyncClock;
pub use clock::{ManualSyncClock, SyncClock};
pub use hooks::{
    use_synced_counter, use_synced_list, use_synced_state, use_synced_value, UseSyncedCounter,
    UseSyncedList, UseSyncedState,
};
pub use live_slot::{
    LiveInputSlot, LiveSlot, NvStreamSlot, StreamBoundary, StreamBoundaryView, StreamSlot,
    StreamSlotRole, NV_STREAM_SLOT_ATTR, NV_STREAM_SLOT_ROLE_ATTR,
};
pub use nativeview_sync::{
    OpId, PeerId, RoomId, RoomStatus, Shared, StateKey, SyncCounterKey, SyncKey, SyncKeyScope,
    SyncListKey, SyncRejectReason, SyncSlotId, SyncSlotKind, SyncValue,
};
pub use presence_hooks::{
    use_presence, use_presence_reader, UsePresence, UsePresenceReader,
};
pub use presence_state::{PeerCursor, PeerMeta, PeerPresence};
pub use runtime::{
    DirtyUiSnapshot, OutboundWakeKind, RoomHandle, SyncListItem, SyncRoomRuntime, SyncRuntime,
};

pub mod prelude {
    pub use crate::bridge::{
        use_room, use_room_status, use_sync_room, ReactiveRoomProvider, RoomProvider, SyncBridge,
        UseRoomStatus,
    };
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    pub use crate::clock::SystemSyncClock;
    pub use crate::clock::{ManualSyncClock, SyncClock};
    pub use crate::hooks::{
        use_synced_counter, use_synced_list, use_synced_state, use_synced_value, UseSyncedCounter,
        UseSyncedList, UseSyncedState,
    };
    pub use crate::live_slot::{LiveInputSlot, LiveSlot, StreamSlotRole};
    pub use crate::presence_hooks::{
        use_presence, use_presence_reader, UsePresence, UsePresenceReader,
    };
    pub use crate::presence_state::{PeerCursor, PeerMeta, PeerPresence};
    pub use crate::runtime::{OutboundWakeKind, RoomHandle, SyncListItem, SyncRuntime};
    pub use nativeview_sync::{
        OpId, PeerId, RoomId, RoomStatus, Shared, StateKey, SyncCounterKey, SyncKey, SyncKeyScope,
        SyncListKey, SyncRejectReason, SyncValue,
    };
}
