//! Reactive multiplayer and live Server-Driven UI (SDUI) hooks for
//! [`nativeview-view`](https://docs.rs/nativeview-view) and
//! [`nativeview-sync`](https://docs.rs/nativeview-sync).
//!
//! ![Native View Engine Fullstack Architecture](https://nativeview.org/assets/docs/fullstack-flow.svg)
//!
//! ## Overview
//!
//! `nativeview-sync-view` bridges a sans-I/O [`RoomHandle`] into
//! `nativeview-reactive` without polling timers or tombstone pools. Mounting a
//! [`RoomProvider`] wires a pre-poll drain hook to the active `SurfaceWaker`
//! and recycles per-slot detached `Trigger`s the instant a hook unmounts or
//! rebinds.
//!
//! Presence hooks are split across independent metadata and cursor triggers so
//! 20–30 Hz pointer movements never re-render components that only read
//! [`UsePresenceReader::online_count`] or [`UsePresenceReader::peers_meta`].
//! The crate is portable across native hosts, server-side `UiHostPool`
//! sessions, and `wasm32-unknown-unknown` with zero async-runtime or browser
//! dependencies.
//!
//! Most applications access these primitives through the `nativeview` umbrella
//! crate or import `nativeview_sync_view::prelude::*`.
//!
//! **Rust-only crate:** `nativeview-sync-view` provides Rust `nativeview-reactive` and `view!`
//! hook bindings (`RoomProvider`, `use_synced_state`, `use_synced_list`, `use_synced_counter`,
//! `use_presence`, `LiveSlot`) and does not ship Swift, Kotlin, Dart, C++, or TypeScript client
//! bindings. Multi-language apps should use the headless
//! [`nativeview-sync`](https://github.com/nativeview/nativeview/tree/main/packages/framework/sync)
//! SDK (`SyncClient`) and subscribe to its push events (`doc_changed`, `presence_changed`,
//! `outbound_ready`) in their native UI layer; see [Language SDKs](https://nativeview.org/docs/sdks).
//!
//! ## Quick Start
//!
//! ```rust
//! use nativeview_abi::{FrameId, SurfaceId};
//! use nativeview_sync_view::prelude::*;
//! use nativeview_view::{ReactiveSurface, Text};
//!
//! const TITLE: SyncKey<String> = SyncKey::of("doc.title");
//! const LIKES: SyncCounterKey = SyncCounterKey::of("doc.likes");
//!
//! let room = RoomHandle::local_client(RoomId::of("lobby"), &SystemSyncRandom).unwrap();
//! room.set_lww(TITLE, &"Roadmap".to_owned()).unwrap();
//!
//! let mut surface = ReactiveSurface::new(SurfaceId::from_raw_or_null(1), move || {
//!     RoomProvider::new(room.clone(), || {
//!         let title = use_synced_state(TITLE, String::new);
//!         let likes = use_synced_counter(LIKES);
//!         likes.increment(1);
//!
//!         LiveSlot::new("summary").children((
//!             Text(move || title.get().as_str().to_owned()),
//!             Text(move || format!("Likes: {}", likes.value())),
//!         ))
//!     })
//! });
//! surface.reconcile(FrameId(1));
//! ```
//!
//! ## Key Types & Architecture
//!
//! - **Room Context & Bridge**: [`RoomProvider`] installs a [`SyncBridge`] in
//!   the reactive scope; [`ReactiveRoomProvider`] cleanly tears down and
//!   remounts subtrees when switching rooms. Read the ambient room with
//!   [`use_room`] / [`use_room_status`].
//! - **Synced CRDT Hooks**: [`use_synced_state`] / [`use_synced_value`]
//!   ([`UseSyncedState`]), [`use_synced_list`] ([`UseSyncedList`]), and
//!   [`use_synced_counter`] ([`UseSyncedCounter`]) return `Copy` handles with
//!   optimistic writes and zero-allocation warm reads.
//! - **Collaborative Text**: [`use_synced_text`] ([`UseSyncedText`]) edits a text
//!   that merges by character, reports changes as ranges so an editor keeps its
//!   caret, and turns selections into stable [`SyncedSelection`]s for presence.
//! - **Split-Trigger Presence**: [`use_presence`] ([`UsePresence`]) and
//!   [`use_presence_reader`] ([`UsePresenceReader`]) separate coarse
//!   membership/metadata updates from high-frequency cursor ticks.
//! - **Zero-JS Streaming Slots**: [`LiveSlot`] and [`LiveInputSlot`] mark
//!   Declarative Shadow DOM output and protected input boundaries for
//!   `nativeview-sync-server`.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

pub mod bridge;
pub mod hooks;
pub mod live_slot;
pub mod people_hook;
pub mod presence_hooks;
pub mod text_hook;
pub use nativeview_sync::{clock, presence_state, random, runtime};

pub use bridge::{
    ReactiveRoomProvider, RoomProvider, SyncBridge, UseRoomStatus, use_room, use_room_status,
    use_sync_room,
};
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub use clock::SystemSyncClock;
pub use clock::{ManualSyncClock, SyncClock};
pub use hooks::{
    UseSyncedCounter, UseSyncedList, UseSyncedState, use_synced_counter, use_synced_list,
    use_synced_state, use_synced_value,
};
pub use live_slot::{
    LiveInputSlot, LiveSlot, NV_STREAM_SLOT_ATTR, NV_STREAM_SLOT_ROLE_ATTR, StreamBoundary,
    StreamBoundaryView, StreamSlot, StreamSlotRole,
};
pub use nativeview_sync::{
    OpId, PeerId, PeerRole, Person, PersonId, RoomId, RoomStatus, Shared, StateKey, SyncCounterKey,
    SyncKey, SyncKeyScope, SyncListKey, SyncRejectReason, SyncSlotId, SyncSlotKind, SyncTextKey,
    SyncValue, SyncedSelection, SyncedTextChange, TextUpdate,
};
pub use people_hook::{UsePeople, use_people};
pub use presence_hooks::{UsePresence, UsePresenceReader, use_presence, use_presence_reader};
pub use presence_state::{PeerCursor, PeerMeta, PeerPresence, PresentPerson};
#[cfg(not(target_arch = "wasm32"))]
pub use random::SystemSyncRandom;
pub use random::{ManualSyncRandom, SyncRandom};
pub use runtime::{
    DirtyUiSnapshot, OutboundWakeKind, RoomHandle, SyncListItem, SyncRoomRuntime, SyncRuntime,
    TextEditor,
};
pub use text_hook::{UseSyncedText, use_synced_text};

/// Commonly used `nativeview-sync-view` providers, hooks, presence types, and CRDT keys.
pub mod prelude {
    pub use crate::bridge::{
        ReactiveRoomProvider, RoomProvider, SyncBridge, UseRoomStatus, use_room, use_room_status,
        use_sync_room,
    };
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    pub use crate::clock::SystemSyncClock;
    pub use crate::clock::{ManualSyncClock, SyncClock};
    pub use crate::hooks::{
        UseSyncedCounter, UseSyncedList, UseSyncedState, use_synced_counter, use_synced_list,
        use_synced_state, use_synced_value,
    };
    pub use crate::live_slot::{LiveInputSlot, LiveSlot, StreamSlotRole};
    pub use crate::people_hook::{UsePeople, use_people};
    pub use crate::presence_hooks::{
        UsePresence, UsePresenceReader, use_presence, use_presence_reader,
    };
    pub use crate::presence_state::{PeerCursor, PeerMeta, PeerPresence, PresentPerson};
    #[cfg(not(target_arch = "wasm32"))]
    pub use crate::random::SystemSyncRandom;
    pub use crate::random::{ManualSyncRandom, SyncRandom};
    pub use crate::runtime::{OutboundWakeKind, RoomHandle, SyncListItem, SyncRuntime};
    pub use crate::text_hook::{UseSyncedText, use_synced_text};
    pub use nativeview_sync::{
        OpId, PeerId, PeerRole, Person, PersonId, RoomId, RoomStatus, Shared, StateKey,
        SyncCounterKey, SyncKey, SyncKeyScope, SyncListKey, SyncRejectReason, SyncTextKey,
        SyncValue, SyncedSelection, SyncedTextChange, TextUpdate,
    };
}
