//! Declarative `nv.haptic` sparse 1-word node table and typed trigger/style vocabulary.
//!
//! All four triggers (`PressActivate`, `PressDown`, `LongPress`, `Snap`) pack as one `u8` each
//! (`0 = unset`, `1..=12 = HapticStyle`) into a single 4-byte `u32` word, so:
//! - Nodes without haptics pay **0 bytes** (`storage = "sparse"`).
//! - Nodes declaring haptics pay **4 bytes** total even when combining multiple triggers (e.g.
//!   press-in + activation + long-press + future scroll-snap without a schema change).

use nativeview_abi::NvModStatus;
use nativeview_store::{NodeId, NodeStore, NvTable};

use crate::{HapticStyle, HapticsBackend, ImpactStyle, InteractionHaptic, NotificationHaptic};

/// Declarative haptic feedback style attached to pressables and interactive controls.
///
/// # Examples
///
/// ```rust
/// use nativeview_haptics::{HapticStyle, ImpactStyle, PressHaptic};
///
/// let style = PressHaptic::Impact(ImpactStyle::Rigid);
/// assert_eq!(style.to_style(), HapticStyle::ImpactRigid);
/// assert_eq!(PressHaptic::from_u8(style.to_u8()), Some(style));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PressHaptic {
    /// Crisp lightweight selection tick (pickers, tabs, segmented controls).
    Selection,
    /// Physical impact tap with the specified [`ImpactStyle`] intensity.
    Impact(ImpactStyle),
    /// Semantic notification pattern ([`NotificationHaptic::Success`], `Warning`, or `Error`).
    Notification(NotificationHaptic),
    /// Ascending snap-on feedback for toggles transitioning to `true`.
    ToggleOn,
    /// Descending settle-off feedback for toggles transitioning to `false`.
    ToggleOff,
    /// Distinct confirmation pulse for long-press / context-menu recognition.
    LongPress,
}

/// Single-source bijection between ergonomic [`PressHaptic`] and C-ABI [`HapticStyle`] (`1..=12`).
const PRESS_HAPTIC_TABLE: [(PressHaptic, HapticStyle); 12] = [
    (PressHaptic::Selection, HapticStyle::Selection),
    (PressHaptic::Impact(ImpactStyle::Light), HapticStyle::ImpactLight),
    (PressHaptic::Impact(ImpactStyle::Medium), HapticStyle::ImpactMedium),
    (PressHaptic::Impact(ImpactStyle::Heavy), HapticStyle::ImpactHeavy),
    (PressHaptic::Impact(ImpactStyle::Soft), HapticStyle::ImpactSoft),
    (PressHaptic::Impact(ImpactStyle::Rigid), HapticStyle::ImpactRigid),
    (PressHaptic::Notification(NotificationHaptic::Success), HapticStyle::NotificationSuccess),
    (PressHaptic::Notification(NotificationHaptic::Warning), HapticStyle::NotificationWarning),
    (PressHaptic::Notification(NotificationHaptic::Error), HapticStyle::NotificationError),
    (PressHaptic::ToggleOn, HapticStyle::ToggleOn),
    (PressHaptic::ToggleOff, HapticStyle::ToggleOff),
    (PressHaptic::LongPress, HapticStyle::LongPress),
];

const _: () = {
    let mut i = 0;
    while i < PRESS_HAPTIC_TABLE.len() {
        assert!(PRESS_HAPTIC_TABLE[i].1 as usize == i + 1);
        i += 1;
    }
};

impl PressHaptic {
    /// Converts this ergonomic enum into the flat C-ABI [`HapticStyle`] discriminant.
    #[inline]
    pub const fn to_style(self) -> HapticStyle {
        match self {
            Self::Selection => HapticStyle::Selection,
            Self::Impact(ImpactStyle::Light) => HapticStyle::ImpactLight,
            Self::Impact(ImpactStyle::Medium) => HapticStyle::ImpactMedium,
            Self::Impact(ImpactStyle::Heavy) => HapticStyle::ImpactHeavy,
            Self::Impact(ImpactStyle::Soft) => HapticStyle::ImpactSoft,
            Self::Impact(ImpactStyle::Rigid) => HapticStyle::ImpactRigid,
            Self::Notification(NotificationHaptic::Success) => HapticStyle::NotificationSuccess,
            Self::Notification(NotificationHaptic::Warning) => HapticStyle::NotificationWarning,
            Self::Notification(NotificationHaptic::Error) => HapticStyle::NotificationError,
            Self::ToggleOn => HapticStyle::ToggleOn,
            Self::ToggleOff => HapticStyle::ToggleOff,
            Self::LongPress => HapticStyle::LongPress,
        }
    }

    /// Converts a flat C-ABI [`HapticStyle`] back into [`PressHaptic`].
    #[inline]
    pub const fn from_style(style: HapticStyle) -> Self {
        PRESS_HAPTIC_TABLE[(style as usize) - 1].0
    }

    /// Packs this style into a non-zero `u8` byte (`1..=12`).
    #[inline]
    pub const fn to_u8(self) -> u8 {
        self.to_style() as u8
    }

    /// Decodes a packed `u8` byte (`0` or out-of-range returns `None`).
    #[inline]
    pub const fn from_u8(raw: u8) -> Option<Self> {
        let idx = raw as usize;
        if idx >= 1 && idx <= PRESS_HAPTIC_TABLE.len() {
            Some(PRESS_HAPTIC_TABLE[idx - 1].0)
        } else {
            None
        }
    }

    /// Default [`HapticTrigger`] for `.haptic(style)`: `LongPress` routes to
    /// [`HapticTrigger::LongPress`] (`ContextMenu`), all other styles route to
    /// [`HapticTrigger::PressActivate`] (`Press`).
    #[inline]
    pub const fn default_trigger(self) -> HapticTrigger {
        match self {
            Self::LongPress => HapticTrigger::LongPress,
            _ => HapticTrigger::PressActivate,
        }
    }

    /// Plays this style on `backend` via the canonical single-sourced `HapticsSpec` host op.
    #[inline]
    pub fn play_on<B: HapticsBackend + ?Sized>(self, backend: &B) -> Result<(), NvModStatus> {
        match self {
            Self::Selection => backend.selection(),
            Self::Impact(s) => backend.impact(s),
            Self::Notification(k) => backend.notification(k),
            Self::ToggleOn => backend.interaction(InteractionHaptic::ToggleOn),
            Self::ToggleOff => backend.interaction(InteractionHaptic::ToggleOff),
            Self::LongPress => backend.interaction(InteractionHaptic::LongPress),
        }
    }
}

/// Press lifecycle phase for `.haptic_on(phase, style)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PressPhase {
    /// Fires when the press activates (`InteractionEvent::Press`; cross-platform default, works on
    /// iOS web via the trusted-tap switch overlay).
    #[default]
    Activate,
    /// Opt-in press-in phase (`InteractionEvent::PointerDown`) on native platforms and
    /// Android/Chromium web. Degrades to none on iOS web (switches only tick on trusted `click`).
    Down,
}

impl PressPhase {
    /// Maps this press lifecycle phase to its corresponding [`HapticTrigger`] slot.
    #[inline]
    pub const fn to_trigger(self) -> HapticTrigger {
        match self {
            Self::Activate => HapticTrigger::PressActivate,
            Self::Down => HapticTrigger::PressDown,
        }
    }
}

/// Interaction trigger slot packed into [`Haptic::packed`], matching the CSS Animation Triggers
/// event-trigger model (`press`, `press-down`, `long-press`, `snap`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HapticTrigger {
    /// Activation press (`InteractionEvent::Press`), packed in bits `0..8`.
    PressActivate = 0,
    /// Opt-in press-in (`InteractionEvent::PointerDown`), packed in bits `8..16`.
    PressDown = 1,
    /// Long-press recognition (`InteractionEvent::ContextMenu`), packed in bits `16..24`.
    LongPress = 2,
    /// Scroll-snap change (`scrollsnapchanging`; schema reserved now, firing in BACKLOG), bits `24..32`.
    Snap = 3,
}

impl HapticTrigger {
    /// Returns the bit offset (`0`, `8`, `16`, or `24`) of this trigger's byte lane inside [`Haptic::packed`].
    #[inline]
    pub const fn bit_shift(self) -> u32 {
        (self as u32) * 8
    }
}

/// Packs `style` into `trigger`'s byte lane of `packed` without disturbing other trigger lanes.
#[inline]
pub const fn pack_haptic_trigger(
    packed: u32,
    trigger: HapticTrigger,
    style: Option<PressHaptic>,
) -> u32 {
    let shift = trigger.bit_shift();
    let cleared = packed & !(0xFFu32 << shift);
    let byte = match style {
        Some(s) => s.to_u8() as u32,
        None => 0u32,
    };
    cleared | (byte << shift)
}

/// Unpacks `trigger`'s byte lane from `packed`.
#[inline]
pub const fn unpack_haptic_trigger(packed: u32, trigger: HapticTrigger) -> Option<PressHaptic> {
    let byte = ((packed >> trigger.bit_shift()) & 0xFF) as u8;
    PressHaptic::from_u8(byte)
}

/// Sparse 1-word declarative haptic table (`nv.haptic`).
///
/// `packed` stores four independent `u8` trigger lanes:
/// - bits `0..8`: [`HapticTrigger::PressActivate`]
/// - bits `8..16`: [`HapticTrigger::PressDown`]
/// - bits `16..24`: [`HapticTrigger::LongPress`]
/// - bits `24..32`: [`HapticTrigger::Snap`]
#[derive(NvTable)]
#[nv_table(name = "nv.haptic", storage = "sparse", flags = "publish", priority = 50)]
pub struct Haptic {
    /// Bit-packed 4-lane word storing one optional [`PressHaptic`] byte per [`HapticTrigger`].
    #[effect(paint)]
    pub packed: u32,
}

impl HapticValue {
    /// Constructs a [`HapticValue`] with a single `(trigger, style)` lane populated.
    #[inline]
    pub const fn single(trigger: HapticTrigger, style: PressHaptic) -> Self {
        Self {
            packed: pack_haptic_trigger(0, trigger, Some(style)),
        }
    }

    /// Returns a copy with `trigger` set to `style`.
    #[inline]
    pub const fn with_trigger(self, trigger: HapticTrigger, style: Option<PressHaptic>) -> Self {
        Self {
            packed: pack_haptic_trigger(self.packed, trigger, style),
        }
    }

    /// Reads the [`PressHaptic`] configured for `trigger`, if any.
    #[inline]
    pub const fn trigger(self, trigger: HapticTrigger) -> Option<PressHaptic> {
        unpack_haptic_trigger(self.packed, trigger)
    }
}

/// Reads the configured [`PressHaptic`] for `(node, trigger)` from `store` in O(1) with 0 allocs.
#[inline]
pub fn node_haptic_for(
    store: &NodeStore,
    node: NodeId,
    trigger: HapticTrigger,
) -> Option<PressHaptic> {
    let row = store.try_row::<Haptic>(node)?;
    unpack_haptic_trigger(row.packed(), trigger)
}

/// Reads the raw packed trigger word of `node` (`0` if `nv.haptic` is absent).
#[inline]
pub fn node_haptic_packed(store: &NodeStore, node: NodeId) -> u32 {
    store.try_row::<Haptic>(node).map_or(0, |r| r.packed())
}
