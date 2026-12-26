//! [`GestureCore`]: everything the Web gesture bridge decides, without a DOM. The `wasm32`
//! listeners decode browser events into the samples below and only add `preventDefault()` and
//! timers; native tests drive the same entry points.

use nativeview_abi::{
    EventBatchBuf, EventFlags, NV_POINTER_ID_ALL, NodeId, NvTrackpadPhase, SurfaceId, TimestampUs,
};
use nativeview_engine::ext::frame::TickDemand;
use nativeview_engine::ext::gesture::{
    PointerPhase, PointerSample, TrackpadGestureKind, TrackpadSample,
};
use nativeview_engine::tracker::{PointerKey, PointerType};
use nativeview_gestures::{
    GestureEngineState, GestureHost, GestureNodeFlags, HostEngineMark, MAX_ATTACHED_NODES,
};
use nativeview_store::NodeStore;

use crate::scene::{GestureScene, RowChange};
use crate::trackpad::{Focal, SafariGesture, SafariSamples, WheelPinch, wheel_scale};

/// Contacts tracked at once (W3C pointers that went down on the surface).
pub const MAX_CONTACTS: usize = 10;

/// The gesture nodes of one DOM `data-nv-id` ancestor chain, innermost first, and the union of
/// their flags (decides `preventDefault()` before any recognizer runs).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GestureChain {
    ids: [NodeId; MAX_ATTACHED_NODES],
    len: usize,
    flags: GestureNodeFlags,
}

impl Default for GestureChain {
    fn default() -> Self {
        Self::EMPTY
    }
}

impl GestureChain {
    /// No gesture node.
    pub const EMPTY: Self = Self {
        ids: [NodeId::NULL; MAX_ATTACHED_NODES],
        len: 0,
        flags: GestureNodeFlags::empty(),
    };

    /// The gesture nodes among `ancestors` (innermost first) according to `scene`.
    pub fn collect(scene: &GestureScene, ancestors: impl IntoIterator<Item = NodeId>) -> Self {
        let mut chain = Self::EMPTY;
        for id in ancestors {
            chain.visit(scene, id);
        }
        chain
    }

    /// Appends `id` (the next ancestor outwards) when `scene` has a gesture row for it; nodes
    /// beyond the engine's [`MAX_ATTACHED_NODES`] are ignored.
    pub fn visit(&mut self, scene: &GestureScene, id: NodeId) {
        if let Some(flags) = scene.flags(id)
            && self.len < MAX_ATTACHED_NODES
        {
            self.ids[self.len] = id;
            self.len += 1;
            self.flags = self.flags.union(flags);
        }
    }

    /// The gesture nodes, innermost first.
    #[inline]
    pub fn ids(&self) -> &[NodeId] {
        &self.ids[..self.len]
    }

    /// The union of their flags.
    #[inline]
    pub fn flags(&self) -> GestureNodeFlags {
        self.flags
    }

    /// The innermost gesture node.
    #[inline]
    pub fn hit(&self) -> Option<NodeId> {
        self.ids().first().copied()
    }
}

/// The browser seen by the engine during one callback. The browser owns scrolling (decided by
/// `touch-action` before any script runs) and the app's DOM pointer stream, so the scroll and
/// takeover requests have nothing to act on; a cancelled long-press menu suppresses the next
/// `contextmenu` event while the contact lasts.
pub struct WebGestureHost<'a> {
    store: &'a NodeStore,
    surface: SurfaceId,
    hit: Option<NodeId>,
    viewport: [f32; 2],
    block_menu: &'a mut bool,
}

impl std::fmt::Debug for WebGestureHost<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebGestureHost")
            .field("surface", &self.surface)
            .field("hit", &self.hit)
            .field("viewport", &self.viewport)
            .finish_non_exhaustive()
    }
}

impl GestureHost for WebGestureHost<'_> {
    fn store(&self) -> &NodeStore {
        self.store
    }

    fn surface(&self) -> SurfaceId {
        self.surface
    }

    fn hit(&self) -> Option<NodeId> {
        self.hit
    }

    fn viewport(&self) -> [f32; 2] {
        self.viewport
    }

    fn scroll_pending(&self, _key: PointerKey) -> bool {
        false
    }

    fn cancel_scroll(&mut self) {}

    fn cancel_context_menu(&mut self, _key: PointerKey) {
        *self.block_menu = true;
    }

    fn take_over(&mut self, _key: PointerKey, _timestamp: TimestampUs) {}
}

/// The engine, its replica scene and the browser input state (see the module docs).
#[derive(Debug)]
pub struct GestureCore {
    scene: GestureScene,
    engine: GestureEngineState,
    contacts: [Option<PointerKey>; MAX_CONTACTS],
    wheel: WheelPinch,
    safari: SafariGesture,
    safari_hit: Option<NodeId>,
    viewport: [f32; 2],
    block_menu: bool,
    stale: bool,
    /// The surface the engine's command queue is published for (view-layer manual gestures).
    published: Option<SurfaceId>,
    /// The view layer on this thread leaves recognition to this engine.
    _mark: HostEngineMark,
}

impl Drop for GestureCore {
    fn drop(&mut self) {
        if let Some(surface) = self.published {
            self.engine.commands().unpublish(surface);
        }
    }
}

impl GestureCore {
    /// A core running `engine`.
    pub fn new(engine: GestureEngineState) -> Self {
        Self {
            scene: GestureScene::default(),
            engine,
            contacts: [None; MAX_CONTACTS],
            wheel: WheelPinch::default(),
            safari: SafariGesture::default(),
            safari_hit: None,
            viewport: [0.0; 2],
            block_menu: false,
            stale: false,
            published: None,
            _mark: HostEngineMark::default(),
        }
    }

    /// The replica scene.
    #[inline]
    pub fn scene(&self) -> &GestureScene {
        &self.scene
    }

    /// The recognition engine.
    #[inline]
    pub fn engine(&self) -> &GestureEngineState {
        &self.engine
    }

    /// The recognition engine, mutably (custom kinds, settings).
    #[inline]
    pub fn engine_mut(&mut self) -> &mut GestureEngineState {
        &mut self.engine
    }

    /// The ctrl+wheel pinch burst.
    #[inline]
    pub fn wheel_pinch(&self) -> &WheelPinch {
        &self.wheel
    }

    /// Mirrors `id`'s committed row from the app's store.
    pub fn sync_row(&mut self, real: &NodeStore, id: NodeId) {
        if self.scene.sync(real, id) == RowChange::Graph {
            self.stale |= !self.engine.is_idle();
        }
    }

    /// Forgets `id`'s row (node removed or row detached).
    pub fn remove_row(&mut self, id: NodeId) {
        if self.scene.remove(id) {
            self.stale |= !self.engine.is_idle();
        }
    }

    /// Forgets everything (renderer reset) without reporting.
    pub fn reset(&mut self) {
        // Withdraw the queue while `self.engine` still owns it (the swap below leaves a stand-in).
        if let Some(surface) = self.published.take() {
            self.engine.commands().unpublish(surface);
        }
        let engine = std::mem::take(&mut self.engine);
        *self = Self::new(engine);
        self.engine.reset();
    }

    /// Takes the "a row the engine holds changed" mark: one tick cancels the stale recognizers.
    pub fn take_stale(&mut self) -> bool {
        std::mem::take(&mut self.stale)
    }

    /// The surface needs its DOM listeners: gesture rows exist, or a gesture still has to end.
    pub fn wants_listeners(&self) -> bool {
        self.scene.rows() > 0
            || !self.engine.is_idle()
            || self.engine.commands().is_pending()
            || self.wheel.active()
            || self.safari.active()
    }

    /// The surface size reported to recognizers (dp).
    pub fn set_viewport(&mut self, width: f32, height: f32) {
        self.viewport = [width, height];
    }

    /// Contact `key` went down on this surface and is not up yet.
    pub fn is_tracking(&self, key: PointerKey) -> bool {
        self.contacts.contains(&Some(key))
    }

    /// No contact is down.
    pub fn no_contacts(&self) -> bool {
        self.contacts.iter().all(Option::is_none)
    }

    /// A Safari `gesture*` sequence is claimed.
    #[inline]
    pub fn safari_active(&self) -> bool {
        self.safari.active()
    }

    /// Whether a ctrl+wheel sample over `chain` belongs to the gestures (its page zoom must be
    /// prevented): a pinch node is under it, or a claimed burst or Safari sequence is running.
    pub fn claims_wheel(&self, chain: &GestureChain) -> bool {
        self.safari.active()
            || self.wheel.active()
            || chain.flags().contains(GestureNodeFlags::HAS_PINCH)
    }

    /// Whether a Safari `gesturestart` over `chain` belongs to the gestures.
    pub fn claims_safari(chain: &GestureChain) -> bool {
        chain
            .flags()
            .intersects(GestureNodeFlags::HAS_PINCH.union(GestureNodeFlags::HAS_ROTATE))
    }

    /// Whether a mouse drag that starts over `chain` belongs to the gestures. The browser drags
    /// images and links by itself and cancels the pointer, which would end the gesture.
    pub fn claims_mouse_drag(chain: &GestureChain) -> bool {
        type F = GestureNodeFlags;
        let pan = F::HAS_PAN_X.union(F::HAS_PAN_Y);
        let swipe = F::HAS_SWIPE_X.union(F::HAS_SWIPE_Y);
        chain.flags().intersects(pan.union(swipe).union(F::HAS_MANUAL))
    }

    /// A recognizer cancelled the browser's long-press / secondary-click menu for a contact
    /// that is still down.
    #[inline]
    pub fn blocks_context_menu(&self) -> bool {
        self.block_menu
    }

    /// Publishes the engine's command queue as `surface`'s (view-layer manual gestures), once
    /// per surface.
    pub fn publish(&mut self, surface: SurfaceId) {
        if self.published != Some(surface) {
            if let Some(old) = self.published.replace(surface) {
                self.engine.commands().unpublish(old);
            }
            self.engine.commands().publish(surface);
        }
    }

    fn with_host(
        &mut self,
        surface: SurfaceId,
        hit: Option<NodeId>,
        f: impl FnOnce(&mut GestureEngineState, &mut WebGestureHost<'_>),
    ) {
        self.publish(surface);
        let Self {
            scene,
            engine,
            viewport,
            block_menu,
            ..
        } = self;
        let mut host = WebGestureHost {
            store: scene.store(),
            surface,
            hit,
            viewport: *viewport,
            block_menu,
        };
        f(engine, &mut host);
    }

    /// One W3C pointer sample. `Down` starts tracking (its `chain` is the hit); `Move`, `Up` and
    /// `Cancel` of contacts that did not go down here are ignored.
    pub fn pointer(
        &mut self,
        surface: SurfaceId,
        s: &PointerSample,
        chain: &GestureChain,
        out: &mut EventBatchBuf,
    ) {
        match s.phase {
            PointerPhase::Down => {
                if !self.is_tracking(s.key)
                    && let Some(slot) = self.contacts.iter_mut().find(|c| c.is_none())
                {
                    *slot = Some(s.key);
                }
                self.scene.link_chain(chain.ids());
            }
            PointerPhase::Move if self.is_tracking(s.key) => {}
            PointerPhase::Up | PointerPhase::Cancel if self.is_tracking(s.key) => {
                for c in &mut self.contacts {
                    if *c == Some(s.key) {
                        *c = None;
                    }
                }
            }
            _ => return,
        }
        self.with_host(surface, chain.hit(), |e, h| e.on_pointer(h, s, out));
        if self.no_contacts() {
            self.block_menu = false;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn trackpad(
        &mut self,
        surface: SurfaceId,
        kind: TrackpadGestureKind,
        phase: NvTrackpadPhase,
        delta: f32,
        focal: Focal,
        timestamp: TimestampUs,
        hit: Option<NodeId>,
        out: &mut EventBatchBuf,
    ) {
        let t = TrackpadSample {
            kind,
            phase,
            x: focal.x,
            y: focal.y,
            delta,
            modifiers: focal.modifiers,
            timestamp,
        };
        self.with_host(surface, hit, |e, h| e.on_trackpad(h, &t, out));
    }

    /// One ctrl+wheel sample of `delta_px` (see [`crate::trackpad`]). Returns whether the
    /// browser default (page zoom) must be prevented: a burst that started over a pinch node
    /// keeps it until it ends, wherever the cursor goes.
    pub fn wheel(
        &mut self,
        surface: SurfaceId,
        delta_px: f32,
        focal: Focal,
        timestamp: TimestampUs,
        chain: &GestureChain,
        out: &mut EventBatchBuf,
    ) -> bool {
        if !self.claims_wheel(chain) {
            return false;
        }
        if self.safari.active() {
            return true; // Safari reports the same pinch through `gesture*`.
        }
        if !self.wheel.active() {
            if delta_px == 0.0 {
                return true; // A zero sample (a scroll axis change) starts no burst.
            }
            self.scene.link_chain(chain.ids());
        }
        let phase = self.wheel.push(timestamp.0 / 1_000, focal);
        let scale = wheel_scale(delta_px);
        let k = TrackpadGestureKind::Magnify;
        self.trackpad(surface, k, phase, scale, focal, timestamp, chain.hit(), out);
        true
    }

    /// A plain `wheel` (no `ctrlKey`) during a ctrl+wheel burst: the pinch ended (the user let go
    /// of the modifier or the trackpad gesture became a scroll). `true` when a burst was running.
    pub fn end_wheel_pinch(
        &mut self,
        surface: SurfaceId,
        timestamp: TimestampUs,
        out: &mut EventBatchBuf,
    ) -> bool {
        if !self.wheel.cancel() {
            return false;
        }
        let (k, f) = (TrackpadGestureKind::Magnify, self.wheel.focal);
        self.trackpad(surface, k, NvTrackpadPhase::Ended, 1.0, f, timestamp, None, out);
        true
    }

    /// Safari `gesturestart`: claims the sequence (returns `true`, prevent the page zoom) when
    /// the chain has a pinch or rotation.
    pub fn safari_start(
        &mut self,
        surface: SurfaceId,
        focal: Focal,
        timestamp: TimestampUs,
        chain: &GestureChain,
        out: &mut EventBatchBuf,
    ) -> bool {
        if !Self::claims_safari(chain) {
            return false;
        }
        self.safari_finish(surface, NvTrackpadPhase::Cancelled, timestamp, out);
        if self.wheel.cancel() {
            let (k, f) = (TrackpadGestureKind::Magnify, self.wheel.focal);
            self.trackpad(
                surface,
                k,
                NvTrackpadPhase::Cancelled,
                1.0,
                f,
                timestamp,
                None,
                out,
            );
        }
        self.scene.link_chain(chain.ids());
        self.safari.start(focal);
        self.safari_hit = chain.hit();
        true
    }

    /// Safari `gesturechange` (cumulative `scale`, clockwise `rotation` in degrees); `true` while
    /// the sequence is claimed.
    pub fn safari_change(
        &mut self,
        surface: SurfaceId,
        scale: f32,
        rotation_deg: f32,
        focal: Focal,
        timestamp: TimestampUs,
        out: &mut EventBatchBuf,
    ) -> bool {
        if !self.safari.active() {
            return false;
        }
        let samples = self.safari.change(scale, rotation_deg, focal);
        self.feed_safari(surface, samples, timestamp, out);
        true
    }

    /// Safari `gestureend`; `true` when the sequence was claimed.
    pub fn safari_end(
        &mut self,
        surface: SurfaceId,
        timestamp: TimestampUs,
        out: &mut EventBatchBuf,
    ) -> bool {
        self.safari_finish(surface, NvTrackpadPhase::Ended, timestamp, out)
    }

    fn safari_finish(
        &mut self,
        surface: SurfaceId,
        phase: NvTrackpadPhase,
        timestamp: TimestampUs,
        out: &mut EventBatchBuf,
    ) -> bool {
        if !self.safari.active() {
            return false;
        }
        let samples = self.safari.finish(phase);
        self.feed_safari(surface, samples, timestamp, out);
        true
    }

    fn feed_safari(
        &mut self,
        surface: SurfaceId,
        s: SafariSamples,
        timestamp: TimestampUs,
        out: &mut EventBatchBuf,
    ) {
        let (focal, hit) = (self.safari.focal, self.safari_hit);
        if let Some((phase, ratio)) = s.magnify {
            let k = TrackpadGestureKind::Magnify;
            self.trackpad(surface, k, phase, ratio, focal, timestamp, hit, out);
        }
        if let Some((phase, rad)) = s.rotate {
            let k = TrackpadGestureKind::Rotate;
            self.trackpad(surface, k, phase, rad, focal, timestamp, hit, out);
        }
    }

    /// Window blur or a hidden page: trackpad streams and every contact are cancelled
    /// (`NV_POINTER_ID_ALL`), so no gesture outlives the focus it started with.
    pub fn blur(&mut self, surface: SurfaceId, timestamp: TimestampUs, out: &mut EventBatchBuf) {
        if self.wheel.cancel() {
            let (k, f) = (TrackpadGestureKind::Magnify, self.wheel.focal);
            self.trackpad(
                surface,
                k,
                NvTrackpadPhase::Cancelled,
                1.0,
                f,
                timestamp,
                None,
                out,
            );
        }
        self.safari_finish(surface, NvTrackpadPhase::Cancelled, timestamp, out);
        self.contacts = [None; MAX_CONTACTS];
        self.block_menu = false;
        if self.engine.is_idle() {
            return;
        }
        let all = PointerSample {
            key: PointerKey::new(PointerType::Mouse, NV_POINTER_ID_ALL),
            phase: PointerPhase::Cancel,
            button: 0,
            buttons: 0,
            x: 0.0,
            y: 0.0,
            primary: false,
            modifiers: EventFlags::EMPTY,
            timestamp,
            ext: None,
        };
        self.with_host(surface, None, |e, h| e.on_pointer(h, &all, out));
    }

    /// A timer fired at frame-clock `now_ms`: ends an idle wheel burst, then runs the engine's
    /// due deadlines (and cancels recognizers of rows that changed under them).
    pub fn tick(&mut self, surface: SurfaceId, now_ms: u64, out: &mut EventBatchBuf) {
        let timestamp = TimestampUs(now_ms * 1_000);
        if self.wheel.take_due(now_ms) {
            let (k, f) = (TrackpadGestureKind::Magnify, self.wheel.focal);
            self.trackpad(
                surface,
                k,
                NvTrackpadPhase::Ended,
                1.0,
                f,
                timestamp,
                None,
                out,
            );
        }
        self.with_host(surface, None, |e, h| e.tick(h, now_ms, out));
    }

    /// The next tick the engine and the wheel burst need.
    pub fn demand(&self, now_ms: u64) -> TickDemand {
        self.engine.demand(now_ms).merge(self.wheel.demand(now_ms))
    }
}
