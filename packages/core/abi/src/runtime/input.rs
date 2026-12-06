//! Input dispatch disposition ABI constants ([`super::NvRuntimeApi::dispatch_events_ex`]).

nativeview_abi_macros::abi_consts! {
    pub(super) const INPUT_CONSTS;

    /// `NvRuntimeApi::dispatch_events_ex` disposition: neither interceptors, app `KeyDown`
    /// handlers, static `#0 CloseRequestAction`, nor dynamic default actions consumed the batch
    /// or requested `preventDefault()`. Passive non-`KeyDown` dispatches (e.g. `Press`/`Focus`
    /// handled only by the app) also report `PASS_THROUGH`.
    pub const NV_INPUT_DISPOSITION_PASS_THROUGH: u32 = 0;
    /// `NvRuntimeApi::dispatch_events_ex` disposition: consumed without `preventDefault()` by an
    /// interceptor, an app `KeyDown` listener (`dirty && !unconsumed_key && !close_req`), static
    /// `#0 CloseRequestAction`, or a dynamic default action.
    pub const NV_INPUT_DISPOSITION_CONSUMED: u32 = 1;
    /// `NvRuntimeApi::dispatch_events_ex` disposition: any hook returned `ConsumedPreventDefault`
    /// or set `prevent_default` (including pass-through interceptors such as shortcut matchers);
    /// native hosts should suppress OS default handling (system beep, history/back navigation).
    pub const NV_INPUT_DISPOSITION_CONSUMED_PREVENT_DEFAULT: u32 = 2;
    /// Bits of the `dispatch_events_ex` disposition word holding the `NV_INPUT_DISPOSITION_*`
    /// value; the `NV_POINTER_OUTCOME_*` bits above it describe the batch's raw pointer samples.
    #[nativeview_abi(hex)]
    pub const NV_INPUT_DISPOSITION_MASK: u32 = 0xFF;
    /// A raw pointer sample of the batch reached an NV node (hit or capture target): the host
    /// must not hand the gesture to its own toolkit.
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
}

crate::define_bitflags! {
    /// What the core pointer-resolution stage did with a batch's raw samples
    /// (`NV_POINTER_OUTCOME_*`, bits 8.. of the `dispatch_events_ex` disposition word).
    #[derive(Default)]
    pub struct PointerOutcomeFlags(u32) {
        const TARGETED = NV_POINTER_OUTCOME_TARGETED;
        const CAPTURED = NV_POINTER_OUTCOME_CAPTURED;
        const CLAIMED = NV_POINTER_OUTCOME_CLAIMED;
        const MODAL_BARRIER = NV_POINTER_OUTCOME_MODAL_BARRIER;
        const REFUSED = NV_POINTER_OUTCOME_REFUSED;
        const CONSUMED = NV_POINTER_OUTCOME_CONSUMED;
    }
}

impl PointerOutcomeFlags {
    /// The NV scene keeps this pointer stream (claimed by a node or consumed by a core gesture):
    /// native hosts stop their own interception.
    pub const KEEP_STREAM: Self = Self::CLAIMED.union(Self::CONSUMED);
}

/// Typed input dispatch disposition matching `NV_INPUT_DISPOSITION_*`.
#[repr(u32)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum NvInputDisposition {
    #[default]
    PassThrough = NV_INPUT_DISPOSITION_PASS_THROUGH,
    Consumed = NV_INPUT_DISPOSITION_CONSUMED,
    ConsumedPreventDefault = NV_INPUT_DISPOSITION_CONSUMED_PREVENT_DEFAULT,
}

impl NvInputDisposition {
    /// Converts a `dispatch_events_ex` disposition word (`NV_POINTER_OUTCOME_*` bits ignored)
    /// into a typed [`NvInputDisposition`].
    #[inline]
    pub const fn from_raw(raw: u32) -> Option<Self> {
        match raw & NV_INPUT_DISPOSITION_MASK {
            NV_INPUT_DISPOSITION_PASS_THROUGH => Some(Self::PassThrough),
            NV_INPUT_DISPOSITION_CONSUMED => Some(Self::Consumed),
            NV_INPUT_DISPOSITION_CONSUMED_PREVENT_DEFAULT => Some(Self::ConsumedPreventDefault),
            _ => None,
        }
    }

    /// Returns the raw `NV_INPUT_DISPOSITION_*` word representation.
    #[inline]
    pub const fn as_u32(self) -> u32 {
        self as u32
    }
}
