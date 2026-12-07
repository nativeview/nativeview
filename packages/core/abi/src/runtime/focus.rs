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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, nativeview_abi_macros::ReprEnum)]
pub enum FocusMove {
    /// Next tabbable element in forward focus order (`Tab`).
    Next = 0,
    /// Previous tabbable element in reverse focus order (`Shift+Tab`).
    Prev = 1,
    /// Spatial navigation upward.
    Up = 2,
    /// Spatial navigation downward.
    Down = 3,
    /// Spatial navigation leftward.
    Left = 4,
    /// Spatial navigation rightward.
    Right = 5,
    /// First focusable element in the active scope (`Home`).
    First = 6,
    /// Last focusable element in the active scope (`End`).
    Last = 7,
}

const _: () = {
    assert!(FocusMove::Next as u8 == NV_FOCUS_DIR_NEXT);
    assert!(FocusMove::Prev as u8 == NV_FOCUS_DIR_PREV);
    assert!(FocusMove::Up as u8 == NV_FOCUS_DIR_UP);
    assert!(FocusMove::Down as u8 == NV_FOCUS_DIR_DOWN);
    assert!(FocusMove::Left as u8 == NV_FOCUS_DIR_LEFT);
    assert!(FocusMove::Right as u8 == NV_FOCUS_DIR_RIGHT);
    assert!(FocusMove::First as u8 == NV_FOCUS_DIR_FIRST);
    assert!(FocusMove::Last as u8 == NV_FOCUS_DIR_LAST);
};

