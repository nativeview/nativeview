//! Pure winit pointer encoding helpers (cursor icons, button codes / masks, modifier flags)
//! shared by [`crate::pointer`].

use nativeview_abi::{
    EventFlags, InteractionEvent, NvPointerExt, NvPointerSample, NV_POINTER_MAX_COALESCED,
};
use nativeview_backend_skia::CursorKind;
use winit::event::MouseButton;
use winit::keyboard::ModifiersState;
use winit::window::CursorIcon;

/// winit's touch phases, as the core pointer stage sees them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TouchPhase {
    /// Touch contact began on the surface.
    Started,
    /// Touch contact moved across the surface.
    Moved,
    /// Touch contact lifted normally.
    Ended,
    /// Touch contact was cancelled by the OS or gesture takeover.
    Cancelled,
}

#[inline]
pub(crate) fn mouse_move_coalesced_ext(
    kind: InteractionEvent,
    coalesced: &[NvPointerSample],
) -> (Option<NvPointerExt>, &[NvPointerSample]) {
    if kind != InteractionEvent::PointerMove || coalesced.is_empty() {
        return (None, &[]);
    }
    let max = NV_POINTER_MAX_COALESCED as usize;
    let capped = if coalesced.len() > max { &coalesced[coalesced.len() - max..] } else { coalesced };
    (Some(NvPointerExt { coalesced_count: capped.len() as u32, ..NvPointerExt::default() }), capped)
}

/// Translates an NV [`CursorKind`] into the corresponding native desktop `winit::window::CursorIcon`.
#[inline]
pub fn cursor_kind_to_winit(kind: CursorKind) -> CursorIcon {
    match kind {
        CursorKind::Auto | CursorKind::Default => CursorIcon::Default,
        CursorKind::Pointer => CursorIcon::Pointer,
        CursorKind::Text => CursorIcon::Text,
        CursorKind::Grab => CursorIcon::Grab,
        CursorKind::Grabbing => CursorIcon::Grabbing,
        CursorKind::NotAllowed => CursorIcon::NotAllowed,
        CursorKind::ColResize => CursorIcon::ColResize,
        CursorKind::RowResize => CursorIcon::RowResize,
        CursorKind::Move => CursorIcon::Move,
        CursorKind::Crosshair => CursorIcon::Crosshair,
        CursorKind::Progress => CursorIcon::Progress,
        CursorKind::Wait => CursorIcon::Wait,
        CursorKind::Copy => CursorIcon::Copy,
        CursorKind::Alias => CursorIcon::Alias,
    }
}

#[inline]
pub(crate) fn pointer_btn_code(button: MouseButton) -> u8 {
    match button {
        MouseButton::Left => 0,
        MouseButton::Middle => 1,
        MouseButton::Right => 2,
        MouseButton::Back => 3,
        MouseButton::Forward => 4,
        MouseButton::Other(n) => n.min(u16::from(u8::MAX)) as u8,
    }
}

#[inline]
pub(crate) fn pointer_btn_mask(button: u8) -> u16 {
    match button {
        0 => 1 << 0,
        1 => 1 << 2,
        2 => 1 << 1,
        3 => 1 << 3,
        4 => 1 << 4,
        _ => 0,
    }
}

#[inline]
pub(crate) fn pointer_flags(mods: ModifiersState, button: u8, extra: EventFlags) -> EventFlags {
    (EventFlags::from_modifiers(
        mods.super_key(),
        mods.control_key(),
        mods.shift_key(),
        mods.alt_key(),
        false,
    ) | extra)
        .with_pointer_button(button)
}
