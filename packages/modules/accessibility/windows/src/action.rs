//! C-ABI action payload types and translation from [`nativeview_accessibility::ResolvedA11yAction`].

use nativeview_abi::schema::{AbiFileDescriptor, AbiRecordDescriptor, NvEnumSchema, NvStructSchema};
use nativeview_abi::NvAbi;
use nativeview_accessibility::{A11yAction, ResolvedA11yAction};

/// C-ABI action kind discriminant rendered into
/// `include/nv/accessibility/windows/nv_a11y_win_action_abi.generated.h`.
#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, NvAbi)]
#[nativeview_abi(c_prefix = "NV_A11Y_WIN_ACTION_")]
pub enum NvA11yWinActionKind {
    Click = 1,
    Focus = 2,
    Blur = 3,
    SetValue = 4,
    SetNumericValue = 5,
    ReplaceSelectedText = 6,
    SetTextSelection = 7,
    ScrollIntoView = 8,
    ScrollBy = 9,
    SetScrollOffset = 10,
    Increment = 11,
    Decrement = 12,
    Expand = 13,
    Collapse = 14,
    ShowContextMenu = 15,
}

/// C-ABI action payload rendered into
/// `include/nv/accessibility/windows/nv_a11y_win_action_abi.generated.h`.
#[repr(C)]
#[derive(Debug, Clone, Copy, NvAbi)]
#[nativeview_abi(size_64 = 56)]
pub struct NvA11yWinAction {
    #[nativeview_abi(offset = 0)]
    pub node_id: u32,
    #[nativeview_abi(offset = 4)]
    pub kind: u32,
    #[nativeview_abi(offset = 8)]
    pub x: f32,
    #[nativeview_abi(offset = 12)]
    pub y: f32,
    #[nativeview_abi(offset = 16)]
    pub numeric_value: f64,
    #[nativeview_abi(offset = 24)]
    pub anchor_char: usize,
    #[nativeview_abi(offset64 = 32)]
    pub focus_char: usize,
    #[nativeview_abi(offset64 = 40)]
    pub text_ptr: *const u8,
    #[nativeview_abi(offset64 = 48)]
    pub text_len: usize,
}

/// Single-source `#[derive(NvAbi)]` descriptor rendered by `cargo xtask codegen abi` into
/// `packages/modules/accessibility/windows/include/nv/accessibility/windows/nv_a11y_win_action_abi.generated.h`.
pub const WIN_A11Y_ABI_DESC: AbiFileDescriptor = AbiFileDescriptor {
    namespace: Some("NvA11yWinActionAbi"),
    consts: &[],
    aliases: &[],
    callbacks: &[],
    enums: &[<NvA11yWinActionKind as NvEnumSchema>::SCHEMA],
    records: &[AbiRecordDescriptor::Struct(<NvA11yWinAction as NvStructSchema>::SCHEMA)],
    vtables: &[],
};

impl NvA11yWinAction {
    #[inline]
    const fn blank(node_id: u32, kind: NvA11yWinActionKind) -> Self {
        Self {
            node_id,
            kind: kind as u32,
            x: 0.0,
            y: 0.0,
            numeric_value: 0.0,
            anchor_char: 0,
            focus_char: 0,
            text_ptr: core::ptr::null(),
            text_len: 0,
        }
    }
}

/// Borrows `resolved` into a transient [`NvA11yWinAction`] and passes it to `f` without copying
/// text buffers.
pub fn with_ffi_action<R>(
    resolved: &ResolvedA11yAction,
    f: impl FnOnce(&NvA11yWinAction) -> R,
) -> R {
    let id = resolved.target.raw();
    let payload = match &resolved.action {
        A11yAction::Click => NvA11yWinAction::blank(id, NvA11yWinActionKind::Click),
        A11yAction::Focus => NvA11yWinAction::blank(id, NvA11yWinActionKind::Focus),
        A11yAction::Blur => NvA11yWinAction::blank(id, NvA11yWinActionKind::Blur),
        A11yAction::SetValue(s) => NvA11yWinAction {
            text_ptr: if s.is_empty() {
                core::ptr::null()
            } else {
                s.as_ptr()
            },
            text_len: s.len(),
            ..NvA11yWinAction::blank(id, NvA11yWinActionKind::SetValue)
        },
        A11yAction::SetNumericValue(v) => NvA11yWinAction {
            numeric_value: *v,
            ..NvA11yWinAction::blank(id, NvA11yWinActionKind::SetNumericValue)
        },
        A11yAction::ReplaceSelectedText(s) => NvA11yWinAction {
            text_ptr: if s.is_empty() {
                core::ptr::null()
            } else {
                s.as_ptr()
            },
            text_len: s.len(),
            ..NvA11yWinAction::blank(id, NvA11yWinActionKind::ReplaceSelectedText)
        },
        A11yAction::SetTextSelection {
            anchor_char,
            focus_char,
        } => NvA11yWinAction {
            anchor_char: *anchor_char,
            focus_char: *focus_char,
            ..NvA11yWinAction::blank(id, NvA11yWinActionKind::SetTextSelection)
        },
        A11yAction::ScrollIntoView => {
            NvA11yWinAction::blank(id, NvA11yWinActionKind::ScrollIntoView)
        }
        A11yAction::ScrollBy { dx, dy } => NvA11yWinAction {
            x: *dx,
            y: *dy,
            ..NvA11yWinAction::blank(id, NvA11yWinActionKind::ScrollBy)
        },
        A11yAction::SetScrollOffset { x, y } => NvA11yWinAction {
            x: *x,
            y: *y,
            ..NvA11yWinAction::blank(id, NvA11yWinActionKind::SetScrollOffset)
        },
        A11yAction::Increment => NvA11yWinAction::blank(id, NvA11yWinActionKind::Increment),
        A11yAction::Decrement => NvA11yWinAction::blank(id, NvA11yWinActionKind::Decrement),
        A11yAction::Expand => NvA11yWinAction::blank(id, NvA11yWinActionKind::Expand),
        A11yAction::Collapse => NvA11yWinAction::blank(id, NvA11yWinActionKind::Collapse),
        A11yAction::ShowContextMenu => {
            NvA11yWinAction::blank(id, NvA11yWinActionKind::ShowContextMenu)
        }
    };
    f(&payload)
}
