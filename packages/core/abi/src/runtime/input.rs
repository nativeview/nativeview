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
    /// Converts a raw `NV_INPUT_DISPOSITION_*` word into a typed [`NvInputDisposition`].
    #[inline]
    pub const fn from_raw(raw: u32) -> Option<Self> {
        match raw {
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
