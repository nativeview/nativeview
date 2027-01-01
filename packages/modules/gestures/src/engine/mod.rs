//! [`GestureEngineState`]: the zero-allocation recognition engine shared by every host. It reads
//! `nv.gesture` graphs from the store, runs one state-machine instance per recognizer leaf of
//! every node under a contact (a fixed pool), arbitrates them against each other (composition,
//! tree priority, `GestureHandle` relations) and against the host (scroll, long-press menu, the
//! app's pointer events through [`GestureHost`]), and emits `NV_TABLE_GESTURE` events.
//!
//! Everything is fixed capacity: [`MAX_ATTACHED_NODES`] gesture nodes, [`MAX_INSTANCES`]
//! recognizers, `MAX_ACTIVE_POINTERS` contacts, and lazily armed frame-clock deadlines (idle
//! engines demand no frames).

mod arbiter;
mod command;
mod feed;
mod host;
mod nodes;
mod notice;
mod pointers;
mod recognize;

use nativeview_abi::runtime::NvGestureSettings;
use nativeview_abi::{EventBatchBuf, NodeId, NvGestureTouchPhase, TimestampUs};
use nativeview_engine::ext::frame::TickDemand;
use nativeview_engine::ext::gesture::{
    GestureState, MultiDeadline, PointerPhase, PointerSample, TrackpadSample,
};
use nativeview_engine::tracker::PointerKey;

pub use command::{
    CommandAction, GestureCommand, GestureCommandQueue, GestureStateManager, HostEngineMark,
    MAX_PENDING_COMMANDS, host_engine_installed,
};
pub use host::GestureHost;
pub use notice::{Notice, Said};

use crate::custom::RecognizerRegistry;
use crate::events::TouchSnapshot;
use host::Cx;
use nodes::{AttachedNode, Instance};
use pointers::PointerTable;
use recognize::Rec;

/// Gesture nodes tracked at once (the nodes under the active contacts).
pub const MAX_ATTACHED_NODES: usize = 8;
/// Recognizer instances across the attached nodes.
pub const MAX_INSTANCES: usize = 32;

/// Deadline ids `>= NODE_DEADLINE` belong to nodes (sequence windows); lower ids to instances.
const NODE_DEADLINE: u32 = 0x100;
const DEADLINE_SLOTS: usize = MAX_INSTANCES + MAX_ATTACHED_NODES;

/// One input to a recognizer.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Input<'a> {
    Down(&'a PointerSample),
    Move(&'a PointerSample),
    Up(&'a PointerSample),
    /// The OS (or the host) cancelled a tracked contact.
    Cancel(PointerKey),
    Trackpad(&'a TrackpadSample),
    /// A deadline fired: its event time and the frame clock.
    Deadline(TimestampUs, u64),
}

/// Active count of sorted instance indices in [`GestureEngineState::order`].
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct InstanceOrderLen(pub(crate) u8);

impl InstanceOrderLen {
    #[inline(always)]
    pub(crate) const fn as_usize(self) -> usize {
        self.0 as usize
    }
}

/// The gesture recognition engine (see the module docs). Drive it from a [`GestureHost`]:
/// samples through [`Self::on_pointer`] / [`Self::on_trackpad`], frames through [`Self::tick`]
/// when [`Self::demand`] asks for them.
#[derive(Debug)]
pub struct GestureEngineState {
    settings: NvGestureSettings,
    viewport: [f32; 2],
    pointers: PointerTable,
    nodes: [Option<AttachedNode>; MAX_ATTACHED_NODES],
    pool: [Option<Instance>; MAX_INSTANCES],
    order: [u8; MAX_INSTANCES],
    order_len: InstanceOrderLen,
    order_dirty: bool,
    deadlines: MultiDeadline<DEADLINE_SLOTS>,
    registry: RecognizerRegistry,
    commands: GestureCommandQueue,
    /// Contacts the host took over since the last callback.
    stolen: u16,
    /// A recognizer left `Began`: waiting recognizers retry.
    retry: bool,
    /// The contact of the `Down` being processed.
    fresh: u16,
    /// The contact change being processed (reported by manual recognizers).
    touch: NvGestureTouchPhase,
    /// The last sample's event time and the frame-clock time of the first frame after it (maps
    /// frames to event time).
    clock: (TimestampUs, Option<u64>),
}

impl Default for GestureEngineState {
    fn default() -> Self {
        Self::new()
    }
}

impl GestureEngineState {
    /// An idle engine with the policy settings and the built-in custom kinds.
    pub fn new() -> Self {
        Self::with_registry(RecognizerRegistry::default())
    }

    /// An idle engine with custom kinds `registry`.
    pub fn with_registry(registry: RecognizerRegistry) -> Self {
        Self {
            settings: NvGestureSettings::DEFAULT,
            viewport: [0.0; 2],
            pointers: PointerTable::default(),
            nodes: [None; MAX_ATTACHED_NODES],
            pool: [None; MAX_INSTANCES],
            order: [0; MAX_INSTANCES],
            order_len: InstanceOrderLen(0),
            order_dirty: false,
            deadlines: MultiDeadline::new(),
            registry,
            commands: GestureCommandQueue::default(),
            stolen: 0,
            retry: false,
            fresh: 0,
            touch: NvGestureTouchPhase::None,
            clock: (TimestampUs(0), None),
        }
    }

    /// The custom recognizer kinds (register before gestures using them attach).
    pub fn registry_mut(&mut self) -> &mut RecognizerRegistry {
        &mut self.registry
    }

    /// Installs live OS settings (resolved against the policy defaults).
    pub fn set_settings(&mut self, settings: NvGestureSettings) {
        self.settings = settings.resolved();
    }

    /// The settings in effect.
    pub fn settings(&self) -> NvGestureSettings {
        self.settings
    }

    /// A handle to the command queue (`GestureStateManager` commands).
    pub fn commands(&self) -> GestureCommandQueue {
        self.commands.clone()
    }

    fn prologue<H: GestureHost>(&mut self, cx: &mut Cx<'_, H>) {
        self.viewport = cx.host.viewport();
        self.run_takeovers(cx);
        self.sweep_removed(cx);
        self.refresh_order();
        self.run_notices(cx);
        self.run_commands(cx);
        self.settle(cx);
    }

    fn epilogue<H: GestureHost>(&mut self, cx: &mut Cx<'_, H>) {
        self.settle(cx);
        self.collect();
        self.refresh_order();
    }

    /// One raw pointer sample; recognized gestures are appended to `out`.
    pub fn on_pointer<H: GestureHost>(
        &mut self,
        host: &mut H,
        s: &PointerSample,
        out: &mut EventBatchBuf,
    ) {
        let mut cx = Cx { host, out };
        self.clock = (s.timestamp, None);
        self.prologue(&mut cx);
        self.touch = match s.phase {
            PointerPhase::Down => NvGestureTouchPhase::Down,
            PointerPhase::Move => NvGestureTouchPhase::Move,
            PointerPhase::Up => NvGestureTouchPhase::Up,
            PointerPhase::Cancel => NvGestureTouchPhase::Cancel,
            PointerPhase::Leave => NvGestureTouchPhase::None,
        };
        match s.phase {
            PointerPhase::Down => {
                self.commands.forget_pointer(s.key);
                self.pointer_down(&mut cx, s);
            }
            PointerPhase::Move => self.pointer_move(&mut cx, s),
            PointerPhase::Up => self.pointer_up(&mut cx, s),
            PointerPhase::Cancel => self.pointer_cancel(&mut cx, s),
            PointerPhase::Leave => {}
        }
        self.touch = NvGestureTouchPhase::None;
        self.epilogue(&mut cx);
    }

    /// One OS trackpad `Magnify` / `Rotate` sample (`host.hit()`: the node under its focal point).
    pub fn on_trackpad<H: GestureHost>(
        &mut self,
        host: &mut H,
        t: &TrackpadSample,
        out: &mut EventBatchBuf,
    ) {
        let mut cx = Cx { host, out };
        self.clock = (t.timestamp, None);
        self.prologue(&mut cx);
        self.trackpad(&mut cx, t);
        self.epilogue(&mut cx);
    }

    /// Fires the deadlines due at frame-clock `now_ms` and applies queued commands.
    pub fn tick<H: GestureHost>(&mut self, host: &mut H, now_ms: u64, out: &mut EventBatchBuf) {
        let mut cx = Cx { host, out };
        self.prologue(&mut cx);
        self.run_deadlines(&mut cx, now_ms);
        self.epilogue(&mut cx);
    }

    /// Applies queued commands without running deadlines (between frames, after callbacks
    /// queued them).
    pub fn apply_commands<H: GestureHost>(&mut self, host: &mut H, out: &mut EventBatchBuf) {
        let mut cx = Cx { host, out };
        self.prologue(&mut cx);
        self.epilogue(&mut cx);
    }

    /// The frame the engine needs next: `Idle` without pending deadlines, commands or takeovers.
    pub fn demand(&self, now_ms: u64) -> TickDemand {
        let urgent = self.stolen != 0 || self.retry || self.commands.is_pending();
        let custom = self
            .pool
            .iter()
            .flatten()
            .fold(TickDemand::Idle, |acc, x| match x.rec {
                Rec::Custom(c) if x.state.is_live() => acc.merge(
                    c.object
                        .and_then(|o| self.registry.get(o))
                        .map_or(TickDemand::Idle, |o| o.demand(now_ms)),
                ),
                _ => acc,
            });
        let d = self.deadlines.demand(now_ms).merge(custom);
        if urgent {
            d.merge(TickDemand::NextFrame)
        } else {
            d
        }
    }

    /// The host took contact `key` (its scroll or long-press menu won, or a drag and drop
    /// started): recognizers using it are cancelled at the next callback.
    pub fn on_host_takeover(&mut self, key: PointerKey) {
        if let Some(k) = self.pointers.index_of(key) {
            self.stolen |= 1 << k;
        }
    }

    /// Forgets every contact, recognizer and deadline without reporting anything (the scene was
    /// rebuilt).
    pub fn reset(&mut self) {
        self.clear();
        let mut sink = [None; MAX_PENDING_COMMANDS];
        let _ = self.commands.drain(&mut sink);
        let _ = self.commands.take_notices();
    }

    fn clear(&mut self) {
        for n in 0..MAX_ATTACHED_NODES {
            if self.nodes[n].is_some() {
                self.detach(n);
            }
        }
        self.pointers.clear();
        self.deadlines.clear();
        self.stolen = 0;
        self.retry = false;
        self.refresh_order();
    }

    fn find(&self, node: NodeId, slot: u16) -> Option<&Instance> {
        let n = self.node_index(node)?;
        self.pool
            .iter()
            .flatten()
            .find(|x| x.node as usize == n && u16::from(x.slot) == slot)
    }

    /// The state of recognizer `slot` on `node` (`None` while the node is not attached, which
    /// means `Undetermined`).
    pub fn state_of(&self, node: NodeId, slot: u16) -> Option<GestureState> {
        self.find(node, slot).map(|x| x.state)
    }

    /// The contacts recognizer `slot` on `node` tracks.
    pub fn touch_snapshot(&self, node: NodeId, slot: u16) -> Option<TouchSnapshot> {
        self.find(node, slot)
            .map(|x| self.pointers.snapshot(x.ptrs))
    }

    /// Gesture nodes currently attached.
    pub fn attached_nodes(&self) -> usize {
        self.nodes.iter().flatten().count()
    }

    /// No contact, node, recognizer or deadline is held.
    pub fn is_idle(&self) -> bool {
        self.attached_nodes() == 0
            && self.deadlines.is_empty()
            && self.pointers.iter(u16::MAX).next().is_none()
    }
}
