//! Focus-traversal direction and flag ABI constants ([`super::NvRuntimeApi::focus_traverse`]).

nativeview_abi_macros::abi_consts! {
    pub(super) const FOCUS_CONSTS;

    /// `NvRuntimeApi::focus_traverse` direction: next tabbable element in focus order.
    pub const NV_FOCUS_DIR_NEXT: u8 = 0;
    /// `NvRuntimeApi::focus_traverse` direction: previous tabbable element in focus order.
    pub const NV_FOCUS_DIR_PREV: u8 = 1;
    /// `NvRuntimeApi::focus_traverse` direction: geometric up (spatial policies).
    pub const NV_FOCUS_DIR_UP: u8 = 2;
    /// `NvRuntimeApi::focus_traverse` direction: geometric down (spatial policies).
    pub const NV_FOCUS_DIR_DOWN: u8 = 3;
    /// `NvRuntimeApi::focus_traverse` direction: geometric left (spatial policies).
    pub const NV_FOCUS_DIR_LEFT: u8 = 4;
    /// `NvRuntimeApi::focus_traverse` direction: geometric right (spatial policies).
    pub const NV_FOCUS_DIR_RIGHT: u8 = 5;
    /// `NvRuntimeApi::focus_traverse` direction: first tabbable element in active scope.
    pub const NV_FOCUS_DIR_FIRST: u8 = 6;
    /// `NvRuntimeApi::focus_traverse` direction: last tabbable element in active scope.
    pub const NV_FOCUS_DIR_LAST: u8 = 7;

    /// `NvRuntimeApi::focus_traverse` input flags: default behavior (wrap, no scroll-into-view).
    pub const NV_FOCUS_TRAVERSE_NONE: u32 = 0;
    /// `NvRuntimeApi::focus_traverse` input flag: do not wrap at start/end outside modals.
    /// Ignored when a modal is active so modals always trap focus.
    pub const NV_FOCUS_TRAVERSE_NO_WRAP: u32 = 1 << 0;
    /// `NvRuntimeApi::focus_traverse` input flag: scroll the resolved target into view and set
    /// `NV_FOCUS_TRAVERSE_OUT_SCROLLED` when any scroll container moved.
    pub const NV_FOCUS_TRAVERSE_SCROLL_INTO_VIEW: u32 = 1 << 1;
    /// Every defined `NvRuntimeApi::focus_traverse` input flag bit; readers reject any other bit.
    pub const NV_FOCUS_TRAVERSE_MASK: u32 = 0x3;

    /// `NvRuntimeApi::focus_traverse` output flag: active modal owns focus even when
    /// `out_target == NodeId::NULL`.
    pub const NV_FOCUS_TRAVERSE_OUT_TRAPPED: u32 = 1 << 0;
    /// `NvRuntimeApi::focus_traverse` output flag: one or more scroll containers adjusted.
    pub const NV_FOCUS_TRAVERSE_OUT_SCROLLED: u32 = 1 << 1;
    /// `NvRuntimeApi::focus_traverse` output flag: wrapped across start/end boundary.
    pub const NV_FOCUS_TRAVERSE_OUT_WRAPPED: u32 = 1 << 2;
}

/// Typed focus-traversal movement direction matching `NV_FOCUS_DIR_*`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FocusMove {
    Next = NV_FOCUS_DIR_NEXT,
    Prev = NV_FOCUS_DIR_PREV,
    Up = NV_FOCUS_DIR_UP,
    Down = NV_FOCUS_DIR_DOWN,
    Left = NV_FOCUS_DIR_LEFT,
    Right = NV_FOCUS_DIR_RIGHT,
    First = NV_FOCUS_DIR_FIRST,
    Last = NV_FOCUS_DIR_LAST,
}

impl FocusMove {
    /// Converts a raw `NV_FOCUS_DIR_*` byte into a typed [`FocusMove`].
    #[inline]
    pub const fn from_raw(raw: u8) -> Option<Self> {
        match raw {
            NV_FOCUS_DIR_NEXT => Some(Self::Next),
            NV_FOCUS_DIR_PREV => Some(Self::Prev),
            NV_FOCUS_DIR_UP => Some(Self::Up),
            NV_FOCUS_DIR_DOWN => Some(Self::Down),
            NV_FOCUS_DIR_LEFT => Some(Self::Left),
            NV_FOCUS_DIR_RIGHT => Some(Self::Right),
            NV_FOCUS_DIR_FIRST => Some(Self::First),
            NV_FOCUS_DIR_LAST => Some(Self::Last),
            _ => None,
        }
    }

    /// Returns the raw `NV_FOCUS_DIR_*` byte representation.
    #[inline]
    pub const fn as_u8(self) -> u8 {
        self as u8
    }
}
