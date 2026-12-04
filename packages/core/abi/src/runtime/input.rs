//! Input dispatch disposition ABI constants ([`super::NvRuntimeApi::dispatch_events_ex`]).

nativeview_abi_macros::abi_consts! {
    pub(super) const INPUT_CONSTS;

    /// `NvRuntimeApi::dispatch_events_ex` disposition: neither interceptors, app, nor default
    /// actions consumed the batch or requested `preventDefault()`.
    pub const NV_INPUT_DISPOSITION_PASS_THROUGH: u32 = 0;
    /// `NvRuntimeApi::dispatch_events_ex` disposition: handled by an interceptor, the app, or a
    /// default action; host default behavior may still run where applicable.
    pub const NV_INPUT_DISPOSITION_CONSUMED: u32 = 1;
    /// `NvRuntimeApi::dispatch_events_ex` disposition: handled and/or a hook requested
    /// `preventDefault()`; native hosts should suppress OS default handling (e.g. system beep,
    /// history/back navigation).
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
