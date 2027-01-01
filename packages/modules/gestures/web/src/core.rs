//! [`GestureCore`]: everything the Web gesture bridge decides, without a DOM. The `wasm32`
//! listeners decode browser events into the samples below and only add `preventDefault()` and
//! timers; native tests drive the same entry points.

use nativeview_abi::{
    EventBatchBuf, EventFlags, NV_POINTER_ID_ALL, NodeId, NvTrackpadPhase, SurfaceId, TimestampUs,
};
use nativeview_engine::ext::frame::TickDemand;
use nativeview_engine::ext::gesture::{
    ContactNotice, PointerPhase, PointerSample, TrackpadGestureKind, TrackpadSample,
};
use nativeview_engine::tracker::{PointerKey, PointerType};
use nativeview_gestures::{GestureEngineState, GestureNodeFlags, HostEngineMark, Said};
use nativeview_store::NodeStore;

use crate::click::OwedClick;
pub use crate::host::{GestureChain, WebGestureHost};
use crate::scene::{GestureScene, RowChange};
use crate::trackpad::{Focal, SafariGesture, SafariSamples, WheelPinch, wheel_scale};

/// Contacts tracked at once (W3C pointers that went down on the surface).
pub const MAX_CONTACTS: usize = 10;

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
    click: OwedClick,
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
            click: OwedClick::None,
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

    /// The surface needs its DOM listeners: gesture rows exist, or a gesture still has to end or to
    /// swallow its click.
    pub fn wants_listeners(&self) -> bool {
        self.scene.rows() > 0
            || !self.engine.is_idle()
            || self.engine.commands().is_pending()
            || self.wheel.active()
            || self.safari.active()
            || self.click.is_owed()
    }

    /// The surface size reported to recognizers (dp).
    pub fn set_viewport(&mut self, width: f32, height: f32) {
        self.viewport = [width, height];
    }

    /// Contact `key` went down on this surface and is not up yet.
    pub fn is_tracking(&self, key: PointerKey) -> bool {
        self.contacts.contains(&Some(key))
    }

    /// The samples of contact `key` matter: it is tracked, or a blur took it from the gesture that
    /// still has to swallow its click.
    pub fn follows(&self, key: PointerKey) -> bool {
        self.is_tracking(key) || self.click.is_held_by(key)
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

    /// A gesture claimed a contact whose derived `click` may still come.
    #[inline]
    pub fn suppresses_click(&self) -> bool {
        self.click.is_owed()
    }

    /// A contact goes down somewhere in the window: the click of the gesture before it did not
    /// come. Returns whether one was still expected. A further finger of the running gesture
    /// changes nothing.
    pub fn forget_suppressed_click(&mut self) -> bool {
        self.no_contacts() && self.click.take()
    }

    /// Whether to swallow a click, which happens once per gesture and only to the click that is
    /// `derived` from its contact ([`nativeview_backend_web::is_derived_click`]).
    pub fn take_suppressed_click(&mut self, derived: bool) -> bool {
        derived && self.click.take()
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
            contacts,
            viewport,
            block_menu,
            click,
            ..
        } = self;
        let mut host = WebGestureHost {
            store: scene.store(),
            surface,
            hit,
            viewport: *viewport,
            contacts,
            block_menu,
            click,
            commands: engine.commands(),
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
        if matches!(s.phase, PointerPhase::Up | PointerPhase::Cancel) {
            self.click.lift(s.key, s.timestamp);
        }
        match s.phase {
            PointerPhase::Down => {
                self.forget_suppressed_click();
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
        for &node in chain.around_control() {
            self.engine.commands().notify(Said { key: s.key, node, notice: ContactNotice::Grabbed });
        }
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
    /// (`NV_POINTER_ID_ALL`), so no gesture outlives the focus it started with. A click that a
    /// contact still owes stays suppressed.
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

    /// A timer fired at frame-clock `now_ms`: ends an idle wheel burst and the wait for a click,
    /// then runs the engine's due deadlines (and cancels recognizers of rows that changed under
    /// them).
    pub fn tick(&mut self, surface: SurfaceId, now_ms: u64, out: &mut EventBatchBuf) {
        let timestamp = TimestampUs(now_ms * 1_000);
        self.click.tick(now_ms);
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

    /// The next tick the engine, the wheel burst and the wait for a click need.
    pub fn demand(&self, now_ms: u64) -> TickDemand {
        self.engine.demand(now_ms).merge(self.wheel.demand(now_ms)).merge(self.click.demand(now_ms))
    }
}
