//! Input dispatch disposition ABI constants ([`super::NvRuntimeApi::dispatch_events_ex`]).

nativeview_abi_macros::abi_consts! {
    pub(super) const INPUT_CONSTS;

    /// `NvRuntimeApi::dispatch_events_ex` disposition: neither interceptors, app `KeyDown`
    /// handlers, static `#0 CloseRequestAction`, nor dynamic default actions consumed the batch
    /// or requested `preventDefault()`. Passive non-`KeyDown` dispatches (e.g. `Press`/`Focus`
    /// handled only by the app) also report `PASS_THROUGH`.
    pub const NV_INPUT_DISPOSITION_PASS_THROUGH: u32 = 0;
    /// `NvRuntimeApi::dispatch_events_ex` disposition: consumed without `preventDefault()` by an
    /// interceptor, an app `KeyDown` listener (`stop_propagation()` without
    /// `prevent_default()`), static `#0 CloseRequestAction`, or a dynamic default action.
    pub const NV_INPUT_DISPOSITION_CONSUMED: u32 = 1;
    /// `NvRuntimeApi::dispatch_events_ex` disposition: an app `KeyDown` listener called
    /// `prevent_default()`, or any hook returned `ConsumedPreventDefault` or set
    /// `prevent_default` (including pass-through interceptors such as shortcut matchers);
    /// native hosts should suppress OS default handling (system beep, history/back navigation).
    pub const NV_INPUT_DISPOSITION_CONSUMED_PREVENT_DEFAULT: u32 = 2;
    /// Bits of the `dispatch_events_ex` disposition word holding the `NV_INPUT_DISPOSITION_*`
    /// value; the `NV_POINTER_OUTCOME_*` bits above it describe the batch's raw pointer samples.
    #[nativeview_abi(hex)]
    pub const NV_INPUT_DISPOSITION_MASK: u32 = 0xFF;
    /// A raw pointer sample of the batch reached an NV node (hit or capture target): the host
    /// must not hand the gesture to its own toolkit. For a scrub sample (`NV_EVENT_FLAG_SCRUB`):
    /// its target is highlighted, or on release activated.
    #[nativeview_abi(hex)]
    pub const NV_POINTER_OUTCOME_TARGETED: u32 = 1 << 8;
    /// A raw pointer of the batch is captured by an NV node (implicit touch / pen or explicit).
    #[nativeview_abi(hex)]
    pub const NV_POINTER_OUTCOME_CAPTURED: u32 = 1 << 9;
    /// An NV node claimed the pointer stream (declarative or app-requested capture, W3C
    /// `touch-action: none`): native hosts disallow parent interception
    /// (`requestDisallowInterceptTouchEvent`, Compose `consume()`, GTK `CLAIMED`).
    #[nativeview_abi(hex)]
    pub const NV_POINTER_OUTCOME_CLAIMED: u32 = 1 << 10;
    /// A primary press landed outside the topmost modal: nothing below it saw the pointer.
    #[nativeview_abi(hex)]
    pub const NV_POINTER_OUTCOME_MODAL_BARRIER: u32 = 1 << 11;
    /// The `PointerTable` was full: the contact was refused and cancelled.
    #[nativeview_abi(hex)]
    pub const NV_POINTER_OUTCOME_REFUSED: u32 = 1 << 12;
    /// The core gesture arena took a raw pointer over (a touch scroll drag or a long-press
    /// context menu): the app saw `pointercancel` and the contact now drives the core gesture.
    /// Native hosts keep the stream (disallow parent interception) until it ends.
    #[nativeview_abi(hex)]
    pub const NV_POINTER_OUTCOME_CONSUMED: u32 = 1 << 13;
    /// A primary `PointerUp` synthesized an `InteractionEvent::Press` onto the press target.
    #[nativeview_abi(hex)]
    pub const NV_POINTER_OUTCOME_PRESSED: u32 = 1 << 14;
    /// A scrub sample entered a target: the host performs its OS selection haptic.
    #[nativeview_abi(hex)]
    pub const NV_POINTER_OUTCOME_HAPTIC_SELECTION: u32 = 1 << 15;
    /// A scrub release activated a target: the host performs its OS light impact haptic.
    #[nativeview_abi(hex)]
    pub const NV_POINTER_OUTCOME_HAPTIC_IMPACT: u32 = 1 << 16;
}

crate::define_bitflags! {
    /// What the core pointer-resolution stage did with a batch's raw samples
    /// (`NV_POINTER_OUTCOME_*`, bits 8.. of the `dispatch_events_ex` disposition word).
    #[derive(Default)]
    pub struct PointerOutcomeFlags(u32) {
        /// A raw pointer sample targeted an NV node ([`NV_POINTER_OUTCOME_TARGETED`]).
        const TARGETED = NV_POINTER_OUTCOME_TARGETED;
        /// A raw pointer is currently captured by an NV node ([`NV_POINTER_OUTCOME_CAPTURED`]).
        const CAPTURED = NV_POINTER_OUTCOME_CAPTURED;
        /// An NV node claimed the pointer stream ([`NV_POINTER_OUTCOME_CLAIMED`]).
        const CLAIMED = NV_POINTER_OUTCOME_CLAIMED;
        /// A primary press hit outside the topmost modal barrier ([`NV_POINTER_OUTCOME_MODAL_BARRIER`]).
        const MODAL_BARRIER = NV_POINTER_OUTCOME_MODAL_BARRIER;
        /// Contact was refused because the active pointer table was full ([`NV_POINTER_OUTCOME_REFUSED`]).
        const REFUSED = NV_POINTER_OUTCOME_REFUSED;
        /// Core gesture arena took over the pointer stream ([`NV_POINTER_OUTCOME_CONSUMED`]).
        const CONSUMED = NV_POINTER_OUTCOME_CONSUMED;
        /// Primary `PointerUp` synthesized an `InteractionEvent::Press` ([`NV_POINTER_OUTCOME_PRESSED`]).
        const PRESSED = NV_POINTER_OUTCOME_PRESSED;
        /// A scrub entered a target ([`NV_POINTER_OUTCOME_HAPTIC_SELECTION`]).
        const HAPTIC_SELECTION = NV_POINTER_OUTCOME_HAPTIC_SELECTION;
        /// A scrub release activated a target ([`NV_POINTER_OUTCOME_HAPTIC_IMPACT`]).
        const HAPTIC_IMPACT = NV_POINTER_OUTCOME_HAPTIC_IMPACT;
    }
}

impl PointerOutcomeFlags {
    /// The NV scene keeps this pointer stream (claimed by a node or consumed by a core gesture):
    /// native hosts stop their own interception.
    pub const KEEP_STREAM: Self = Self::CLAIMED.union(Self::CONSUMED);
}

/// Typed input dispatch disposition matching `NV_INPUT_DISPOSITION_*`.
#[repr(u32)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, crate::ReprEnum)]
pub enum NvInputDisposition {
    /// Event was not consumed; host may run OS default behavior.
    #[default]
    PassThrough = 0,
    /// Event was consumed without requesting `preventDefault()`.
    Consumed = 1,
    /// Event was consumed and requested `preventDefault()` to suppress OS default actions.
    ConsumedPreventDefault = 2,
}

const _: () = {
    assert!(NvInputDisposition::PassThrough as u32 == NV_INPUT_DISPOSITION_PASS_THROUGH);
    assert!(NvInputDisposition::Consumed as u32 == NV_INPUT_DISPOSITION_CONSUMED);
    assert!(
        NvInputDisposition::ConsumedPreventDefault as u32
            == NV_INPUT_DISPOSITION_CONSUMED_PREVENT_DEFAULT
    );
};
