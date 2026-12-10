//! The custom recognizer seam: implement [`GestureRecognizer`], register it in the engine's
//! fixed-slot [`RecognizerRegistry`], and use it in a graph through
//! [`CustomConfig`](crate::CustomConfig) (`GestureSpec::custom`). The engine runs it through the
//! same state machine, composition and arbitration as the built-in recognizers.
//!
//! The registry creates [`CUSTOM_INSTANCES_PER_KIND`] recognizer objects per kind when the kind
//! is registered, so recognition itself never allocates. Two production recognizers ship here:
//! [`EdgeSwipeRecognizer`] and [`TwoFingerTapRecognizer`].

mod edge_swipe;
mod two_finger_tap;

use nativeview_abi::runtime::NvGestureSettings;
use nativeview_engine::ext::frame::TickDemand;
use nativeview_engine::ext::gesture::{GestureState, PointerSample, TrackpadSample};
use nativeview_engine::tracker::{PointerKey, PointerType};

pub use edge_swipe::{EdgeSwipeRecognizer, ScreenEdge};
pub use two_finger_tap::TwoFingerTapRecognizer;

use crate::handle::RecognizerKindId;

/// Three recognizer-defined words carried in a `Custom` gesture event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CustomGesturePayload(pub [u32; 3]);

impl CustomGesturePayload {
    /// Packs three floats.
    #[inline]
    pub fn from_f32(v: [f32; 3]) -> Self {
        Self(v.map(|x| if x.is_finite() { x.to_bits() } else { 0 }))
    }

    /// Word `i` as a float.
    #[inline]
    pub fn f32(&self, i: usize) -> f32 {
        f32::from_bits(self.0[i])
    }
}

/// What a custom recognizer wants after a sample; the engine applies it through the shared state
/// machine and arbitration (an `Activate` may wait for, or lose to, other gestures).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GestureAction {
    /// Nothing changes.
    #[default]
    None,
    /// A qualifying contact went down: `Undetermined → Began`.
    Begin,
    /// The activation threshold is met: `Began → Active`.
    Activate(CustomGesturePayload),
    /// The active gesture moved.
    Update(CustomGesturePayload),
    /// The gesture completed (from `Began`: activates and completes at once, like a tap).
    End(CustomGesturePayload),
    /// The recognizer gives up.
    Fail,
    /// The gesture is interrupted.
    Cancel,
}

/// What a custom recognizer sees of the engine during one callback.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RecognizerCx {
    /// Live OS gesture settings (resolved).
    pub settings: NvGestureSettings,
    /// Surface size (dp).
    pub viewport: [f32; 2],
    /// The leaf's four parameter words ([`CustomConfig::params`](crate::CustomConfig::params)).
    pub params: [u32; 4],
    /// Contacts the recognizer tracks, this sample included (a released contact is gone).
    pub pointer_count: u8,
    /// The recognizer's state before this callback (`Active` once its activation won).
    pub state: GestureState,
    pub(crate) deadline: Option<Option<u32>>,
}

impl RecognizerCx {
    pub(crate) fn new(
        settings: NvGestureSettings,
        viewport: [f32; 2],
        params: [u32; 4],
        pointer_count: u8,
        state: GestureState,
    ) -> Self {
        Self {
            settings,
            viewport,
            params,
            pointer_count,
            state,
            deadline: None,
        }
    }

    /// The OS slop for a device: mouse drag slop or touch / pen slop.
    #[inline]
    pub fn slop(&self, kind: PointerType) -> f32 {
        slop(&self.settings, kind)
    }

    /// Parameter word `i` as a float.
    #[inline]
    pub fn param_f32(&self, i: usize) -> f32 {
        f32::from_bits(self.params[i])
    }

    /// Calls [`GestureRecognizer::on_deadline`] `delay_ms` after this sample (event clock;
    /// replaces a pending deadline).
    #[inline]
    pub fn set_deadline(&mut self, delay_ms: u32) {
        self.deadline = Some(Some(delay_ms));
    }

    /// Drops the pending deadline.
    #[inline]
    pub fn cancel_deadline(&mut self) {
        self.deadline = Some(None);
    }
}

/// The OS slop of `kind` under `settings`.
#[inline]
pub(crate) fn slop(settings: &NvGestureSettings, kind: PointerType) -> f32 {
    if kind == PointerType::Mouse {
        settings.mouse_drag_slop_px
    } else {
        settings.touch_slop_dp
    }
}

/// A zero-allocation custom recognizer. One object recognizes one gesture at a time; the engine
/// calls [`Self::reset`] whenever the gesture finishes or is interrupted. Only samples of
/// contacts the recognizer accepted (its leaf's pointer filter, delivered from the first `Down`)
/// reach it.
pub trait GestureRecognizer: Send {
    /// The kind this recognizer implements.
    fn kind_id(&self) -> RecognizerKindId;
    /// Forgets every contact and returns to the idle state.
    fn reset(&mut self);
    /// A contact went down.
    fn on_pointer_down(&mut self, cx: &mut RecognizerCx, sample: &PointerSample) -> GestureAction;
    /// A tracked contact moved.
    fn on_pointer_move(&mut self, cx: &mut RecognizerCx, sample: &PointerSample) -> GestureAction;
    /// A tracked contact lifted.
    fn on_pointer_up(&mut self, cx: &mut RecognizerCx, sample: &PointerSample) -> GestureAction;
    /// The OS cancelled a tracked contact, or the host took it (its scroll or context menu won):
    /// return `Cancel` unless the gesture can go on without it (`None` keeps it running).
    fn on_pointer_cancel(&mut self, cx: &mut RecognizerCx, key: PointerKey) -> GestureAction;
    /// An OS trackpad sample over the node.
    fn on_trackpad(&mut self, _cx: &mut RecognizerCx, _sample: &TrackpadSample) -> GestureAction {
        GestureAction::None
    }
    /// A deadline set through [`RecognizerCx::set_deadline`] passed, or a frame arrived for which
    /// [`Self::demand`] asks (`NextFrame`; `now_ms`: frame clock).
    fn on_deadline(&mut self, _cx: &mut RecognizerCx, _now_ms: u64) -> GestureAction {
        GestureAction::None
    }
    /// Frames the recognizer needs on its own (frame clock), beyond its deadline: `AfterMs(n)`
    /// schedules a frame, `NextFrame` (or `AfterMs(0)`) asks for [`Self::on_deadline`] on it.
    fn demand(&self, _now_ms: u64) -> TickDemand {
        TickDemand::Idle
    }
}

/// Creates one recognizer object (called [`CUSTOM_INSTANCES_PER_KIND`] times on registration).
pub type RecognizerFactory = fn() -> Box<dyn GestureRecognizer>;

/// Registered custom kinds per engine.
pub const MAX_CUSTOM_KINDS: usize = 8;
/// Recognizer objects per kind: gestures of one kind that can run at once.
pub const CUSTOM_INSTANCES_PER_KIND: usize = 4;

/// Why a registration failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegistryError {
    /// All [`MAX_CUSTOM_KINDS`] slots are taken.
    Full,
    /// The kind is already registered.
    Duplicate(RecognizerKindId),
}

struct KindSlot {
    id: RecognizerKindId,
    objects: [Box<dyn GestureRecognizer>; CUSTOM_INSTANCES_PER_KIND],
    used: u8,
}

/// A checked-out recognizer object.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CustomRef {
    kind: u8,
    object: u8,
}

/// Fixed-slot table of custom recognizer kinds and their preallocated objects.
pub struct RecognizerRegistry {
    slots: [Option<KindSlot>; MAX_CUSTOM_KINDS],
}

impl core::fmt::Debug for RecognizerRegistry {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_list()
            .entries(self.slots.iter().flatten().map(|s| s.id))
            .finish()
    }
}

impl Default for RecognizerRegistry {
    /// The built-in kinds ([`EdgeSwipeRecognizer`], [`TwoFingerTapRecognizer`]).
    fn default() -> Self {
        let mut r = Self::empty();
        let _ = r.register(|| Box::new(EdgeSwipeRecognizer::default()));
        let _ = r.register(|| Box::new(TwoFingerTapRecognizer::default()));
        r
    }
}

impl RecognizerRegistry {
    /// No kinds.
    pub fn empty() -> Self {
        Self {
            slots: core::array::from_fn(|_| None),
        }
    }

    /// Registers the kind `factory` creates, preallocating its objects.
    pub fn register(
        &mut self,
        factory: RecognizerFactory,
    ) -> Result<RecognizerKindId, RegistryError> {
        let objects: [Box<dyn GestureRecognizer>; CUSTOM_INSTANCES_PER_KIND] =
            core::array::from_fn(|_| factory());
        let id = objects[0].kind_id();
        if self.contains(id) {
            return Err(RegistryError::Duplicate(id));
        }
        let slot = self
            .slots
            .iter_mut()
            .find(|s| s.is_none())
            .ok_or(RegistryError::Full)?;
        *slot = Some(KindSlot {
            id,
            objects,
            used: 0,
        });
        Ok(id)
    }

    /// Whether kind `id` is registered.
    pub fn contains(&self, id: RecognizerKindId) -> bool {
        self.slots.iter().flatten().any(|s| s.id == id)
    }

    pub(crate) fn acquire(&mut self, id: RecognizerKindId) -> Option<CustomRef> {
        let (kind, slot) = self
            .slots
            .iter_mut()
            .enumerate()
            .find_map(|(i, s)| s.as_mut().filter(|s| s.id == id).map(|s| (i, s)))?;
        let object = (0..CUSTOM_INSTANCES_PER_KIND).find(|&o| slot.used & (1 << o) == 0)?;
        slot.used |= 1 << object;
        slot.objects[object].reset();
        Some(CustomRef {
            kind: kind as u8,
            object: object as u8,
        })
    }

    pub(crate) fn release(&mut self, r: CustomRef) {
        if let Some(slot) = self.slots[r.kind as usize].as_mut() {
            slot.objects[r.object as usize].reset();
            slot.used &= !(1 << r.object);
        }
    }

    pub(crate) fn get_mut(&mut self, r: CustomRef) -> Option<&mut dyn GestureRecognizer> {
        Some(self.slots[r.kind as usize].as_mut()?.objects[r.object as usize].as_mut())
    }

    pub(crate) fn get(&self, r: CustomRef) -> Option<&dyn GestureRecognizer> {
        Some(self.slots[r.kind as usize].as_ref()?.objects[r.object as usize].as_ref())
    }
}
