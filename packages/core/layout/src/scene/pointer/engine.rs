//! Installable gesture engine ([`GestureEngine`]): a module recognizer suite (taps, pans,
//! pinches, rotations, custom recognizers) the scene feeds every raw pointer and trackpad sample,
//! next to the built-in core arenas (Tap, CapturePan, ScrollDrag, ContextMenu).
//!
//! The engine runs before the core resolves a sample, reads the scene through
//! [`GestureEngineCx`] (the store, the hit, the live settings, each pointer's core arena) and
//! arbitrates against the core through requests on the same context:
//!
//! - [`GestureEngineCx::request_cancel_scroll`]: every core scroll drag yields (a pending one
//!   rejects, a running one ends without momentum), e.g. when a two-finger pinch activates;
//! - [`GestureEngineCx::request_cancel_context_menu`]: the pointer's pending long-press menu
//!   rejects (an engine long press won);
//! - [`GestureEngineCx::request_app_drag`]: the app keeps the pointer, while the core drops
//!   its pending tap, scroll and menu;
//! - [`GestureEngineCx::request_take_over`]: the engine owns the pointer from now on: its core
//!   arena is dropped and the app gets W3C `pointercancel`, then no more samples until it ends.
//!
//! The engine learns about the reverse direction through [`GestureEngine::on_core_takeover`]
//! (a core scroll drag or long-press menu won, or a host drag and drop took the pointer). A
//! window blur reaches it as a `Cancel` sample of `NV_POINTER_ID_ALL`. Deadlines run on the
//! scene's frame clock ([`GestureEngine::demand`], [`GestureEngine::tick`]). Without an engine the
//! scene pays one `Option` check per sample.

use nativeview_abi::runtime::NvGestureSettings;
use nativeview_abi::{EventBatchBuf, NodeId, SurfaceId, TimestampUs};
use nativeview_engine::ext::frame::TickDemand;
use nativeview_engine::ext::gesture::{
    CoreRecognizer, GestureArenas, MemberState, PanAxes, PointerSample, TrackpadSample,
};
use nativeview_engine::tracker::{PointerKey, MAX_ACTIVE_POINTERS};
use nativeview_engine::Viewport;
use nativeview_store::NodeStore;

/// A surface's gesture recognizer suite, installed with
/// [`LaidOutScene::set_gesture_engine`](crate::LaidOutScene::set_gesture_engine). Every callback
/// runs on the pointer path: implementations must not allocate in steady state.
pub trait GestureEngine: Send {
    /// The resolved live OS gesture settings (on install and on every change).
    fn set_settings(&mut self, settings: NvGestureSettings);

    /// One raw pointer sample, before the core resolves it. Recognized gestures go to `out`.
    fn on_pointer(&mut self, cx: &mut GestureEngineCx<'_>, sample: &PointerSample, out: &mut EventBatchBuf);

    /// One OS trackpad `Magnify` / `Rotate` sample (`cx.hit`: the node under its focal point).
    fn on_trackpad(&mut self, cx: &mut GestureEngineCx<'_>, sample: &TrackpadSample, out: &mut EventBatchBuf);

    /// Fires the deadlines due at frame-clock `now_ms`.
    fn tick(&mut self, cx: &mut GestureEngineCx<'_>, now_ms: u64, out: &mut EventBatchBuf);

    /// The frame the engine needs next (`Idle` without a pending deadline).
    fn demand(&self, now_ms: u64) -> TickDemand;

    /// The core took pointer `key` over: `Some(ScrollDrag | ContextMenu)` won the core arena, or
    /// `None` for a host gesture (drag and drop). The engine cancels what that pointer drives.
    fn on_core_takeover(&mut self, key: PointerKey, by: Option<CoreRecognizer>);
    /// The scene dropped every pointer, arena and deadline
    /// ([`LaidOutScene::reset`](crate::LaidOutScene::reset)): forget every tracked contact and
    /// pending deadline without emitting events (nobody is listening to the old tree).
    fn reset(&mut self);
}

/// What an installed engine sees of one pointer's core arena.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CoreArenaView {
    /// The pan axes the pointer's scroll drag may move (`(false, false)` without one).
    pub scroll_axes: PanAxes,
    /// A scroll drag is still deciding (it decides once, at the slop).
    pub scroll_pending: bool,
    /// The scroll drag won: the pointer scrolls.
    pub scrolling: bool,
    /// A long-press context menu is still pending.
    pub context_menu_pending: bool,
    /// A core takeover member won: the app no longer sees the pointer.
    pub taken_over: bool,
}

/// A pointer can have only one owner. A simultaneous recognizer taking the stream
/// supersedes an app drag, and either claim already includes menu cancellation.
#[derive(Debug, Clone, Copy, Default)]
pub(super) enum PointerClaim {
    #[default]
    CancelMenu,
    AppDrag,
    TakeOver(TimestampUs),
}

/// Arbitration requests an engine leaves on its [`GestureEngineCx`].
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct EngineRequests {
    pub(crate) cancel_scroll: bool,
    claims: [(PointerKey, PointerClaim); MAX_ACTIVE_POINTERS],
    len: u8,
}

impl EngineRequests {
    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        !self.cancel_scroll && self.len == 0
    }

    #[inline]
    pub(super) fn claims(&self) -> &[(PointerKey, PointerClaim)] {
        &self.claims[..self.len as usize]
    }

    fn claim(&mut self, key: PointerKey, claim: PointerClaim) {
        use PointerClaim::{AppDrag, CancelMenu, TakeOver};
        let len = self.len as usize;
        if let Some((_, current)) = self.claims[..len].iter_mut().find(|(k, _)| *k == key) {
            if matches!((*current, claim), (CancelMenu, _) | (AppDrag, TakeOver(_))) {
                *current = claim;
            }
        } else if let Some(slot) = self.claims.get_mut(len) {
            *slot = (key, claim);
            self.len += 1;
        }
    }
}

/// The scene as an installed [`GestureEngine`] sees it during one callback.
pub struct GestureEngineCx<'a> {
    /// The store the scene lays out.
    pub store: &'a NodeStore,
    /// The surface the sample arrived on.
    pub surface: SurfaceId,
    /// The deepest interaction target of the sample (a `Down`, an uncaptured `Move` / `Up`, a
    /// trackpad sample; `None` on ticks).
    pub hit: Option<NodeId>,
    /// The deepest painted node of a `Down` or a trackpad sample (gesture nodes need not be
    /// interaction targets).
    pub painted: Option<NodeId>,
    /// The resolved live OS gesture settings.
    pub settings: NvGestureSettings,
    /// The surface viewport (screen-edge gestures measure against it).
    pub viewport: Viewport,
    arenas: &'a GestureArenas,
    pub(crate) requests: EngineRequests,
}

impl<'a> GestureEngineCx<'a> {
    pub(crate) fn new(
        store: &'a NodeStore,
        surface: SurfaceId,
        settings: NvGestureSettings,
        viewport: Viewport,
        arenas: &'a GestureArenas,
    ) -> Self {
        Self { store, surface, hit: None, painted: None, settings, viewport, arenas, requests: EngineRequests::default() }
    }

    /// Pointer `key`'s core arena, while one is open.
    pub fn core_arena(&self, key: PointerKey) -> Option<CoreArenaView> {
        let a = self.arenas.get(key)?;
        let pending = |kind| a.members().iter().any(|m| m.kind == kind && m.state == MemberState::Pending);
        let has_scroll = a.members().iter().any(|m| m.kind == CoreRecognizer::ScrollDrag);
        Some(CoreArenaView {
            scroll_axes: if has_scroll { a.pan() } else { (false, false) },
            scroll_pending: pending(CoreRecognizer::ScrollDrag),
            scrolling: a.scrolling(),
            context_menu_pending: pending(CoreRecognizer::ContextMenu),
            taken_over: a.taken_over(),
        })
    }

    /// Every core scroll drag yields: a pending one rejects, a running one ends without momentum.
    #[inline]
    pub fn request_cancel_scroll(&mut self) {
        self.requests.cancel_scroll = true;
    }

    /// Pointer `key`'s pending long-press context menu rejects.
    pub fn request_cancel_context_menu(&mut self, key: PointerKey) {
        self.requests.claim(key, PointerClaim::CancelMenu);
    }

    /// The app continues a recognized drag using pointer events. Retire this contact's
    /// pending gestures and press feedback while preserving capture and event delivery.
    pub fn request_app_drag(&mut self, key: PointerKey) {
        self.requests.claim(key, PointerClaim::AppDrag);
    }

    /// The engine owns pointer `key` from event time `timestamp` on: its core arena is dropped and
    /// the app gets `pointercancel` (and `lostpointercapture`), then nothing until it ends.
    pub fn request_take_over(&mut self, key: PointerKey, timestamp: TimestampUs) {
        self.requests.claim(key, PointerClaim::TakeOver(timestamp));
    }
}
