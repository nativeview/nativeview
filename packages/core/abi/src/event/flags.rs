//! [`EventFlags`] bit constants and modifier/framing accessors.

use crate::id::EventFlags;

use super::{NvEvent, NV_EVENT_SIZE};

nativeview_abi_macros::abi_consts! {
    pub(crate) const EVENT_FLAG_ABI_CONSTS (impl EventFlags, prefix = "NV_EVENT_FLAG_");

    /// Meta / Command modifier flag (bit 0).
    #[nativeview_abi(hex)]
    pub const MOD_META: Self = Self(1 << 0);
    /// Control modifier flag (bit 1).
    #[nativeview_abi(hex)]
    pub const MOD_CTRL: Self = Self(1 << 1);
    /// Shift modifier flag (bit 2).
    #[nativeview_abi(hex)]
    pub const MOD_SHIFT: Self = Self(1 << 2);
    /// Alt / Option modifier flag (bit 3).
    #[nativeview_abi(hex)]
    pub const MOD_ALT: Self = Self(1 << 3);
    /// Key auto-repeat flag (bit 4).
    #[nativeview_abi(hex)]
    pub const MOD_REPEAT: Self = Self(1 << 4);
    /// Combined keyboard/pointer modifier bitmask (`bits 0..=4`).
    #[nativeview_abi(skip)]
    pub const MOD_MASK: Self = Self(0x1F);
    /// Bit shift for pointer button index (`bits 8..=10`).
    pub const BUTTON_SHIFT: u32 = 8;
    /// Bitmask for pointer button index (`bits 8..=10`).
    #[nativeview_abi(hex)]
    pub const BUTTON_MASK: Self = Self(0x07 << 8);
    /// Pointer capture active flag (bit 11).
    #[nativeview_abi(hex)]
    pub const CAPTURE: Self = Self(1 << 11);
    /// IME composition active flag (bit 12).
    #[nativeview_abi(hex)]
    pub const COMPOSING: Self = Self(1 << 12);
    /// Target-only (non-bubbling) dispatch flag (bit 13, e.g. DOM `close` / `toggle`).
    #[nativeview_abi(hex)]
    pub const NO_BUBBLE: Self = Self(1 << 13);
    /// Visible keyboard/text-entry focus modality flag (`:focus-visible`, bit 14).
    #[nativeview_abi(hex)]
    pub const FOCUS_VISIBLE: Self = Self(1 << 14);
    /// Key event originated while focus was inside an editable text control (bit 15).
    #[nativeview_abi(hex)]
    pub const IN_TEXT_INPUT: Self = Self(1 << 15);
    /// Ingress-validated flag: `NvEvent::bytes` slice is valid UTF-8 (bit 16).
    #[nativeview_abi(hex)]
    pub const UTF8_BYTES: Self = Self(1 << 16);
    /// Ingress-validated flag: `payload[1]` holds `0..=16` inline UTF-8 key length in `payload[2..6]` (bit 17).
    #[nativeview_abi(hex)]
    pub const INLINE_KEY_UTF8: Self = Self(1 << 17);
    /// Ingress-validated flag: `payload[0]` holds custom event name byte length prefixing `bytes` (bit 18).
    #[nativeview_abi(hex)]
    pub const CUSTOM_NAMED: Self = Self(1 << 18);
    /// Ingress-validated flag: `payload[1]` splits `bytes` into UTF-8 `[key, code]` for keys `> 16 B` (bit 19).
    #[nativeview_abi(hex)]
    pub const KEY_SPLIT_BYTES: Self = Self(1 << 19);
    /// Pointer event `payload[4..6]` carries target-local normalized `(norm_x, norm_y)` (bit 20).
    #[nativeview_abi(hex)]
    pub const TARGET_LOCAL_NORM: Self = Self(1 << 20);
    /// Untargeted host pointer sample (`node = NULL`) the core pointer-resolution stage hit-tests,
    /// tracks and turns into targeted events (bit 21).
    #[nativeview_abi(hex)]
    pub const RAW_POINTER: Self = Self(1 << 21);
    /// Ingress-validated flag: `bytes` holds one `NvPointerExt` record plus its coalesced
    /// `NvPointerSample`s (bit 22).
    #[nativeview_abi(hex)]
    pub const POINTER_EXT: Self = Self(1 << 22);
    /// Press-drag-release scrub sample of the contact that opened a menu or picker and still holds
    /// it (bit 23). `PointerDown` starts the scrub where the contact rests, `PointerMove`
    /// highlights the target, `PointerUp` activates it, `PointerCancel` ends the scrub. The host
    /// hit-tests: the target is the event's node, or `payload[4]` naming a host-owned row.
    #[nativeview_abi(hex)]
    pub const SCRUB: Self = Self(1 << 23);
    /// Keyboard focus currently resides on an interactive activation control (button, link,
    /// switch, checkbox, radio, tab, menuitem, option) whose own `Enter`/`Space` activation must
    /// not be stolen by page-wide shortcuts unless explicitly opted in (bit 24).
    #[nativeview_abi(hex)]
    pub const IN_INTERACTIVE_CONTROL: Self = Self(1 << 24);
    /// On a `ScrollEvent::Scroll`: nobody scrolled. The container is as near to a requested offset as its content allows,
    /// and goes on when that grows (`Scroll::requested_scroll_held_seq`, bit 25).
    #[nativeview_abi(hex)]
    pub const SCROLL_HELD: Self = Self(1 << 25);
    /// On a key event: an element beside every surface has the focus, for example a field of the
    /// page around it. [`Self::IN_TEXT_INPUT`] says if it is known to be a text field. A component
    /// of somebody else can hide what it has inside (bit 26).
    #[nativeview_abi(hex)]
    pub const OUTSIDE_SURFACE: Self = Self(1 << 26);
}

const _: () = {
    let existing = EventFlags::MOD_MASK.0
        | EventFlags::BUTTON_MASK.0
        | EventFlags::CAPTURE.0
        | EventFlags::COMPOSING.0
        | EventFlags::NO_BUBBLE.0
        | EventFlags::UTF8_BYTES.0
        | EventFlags::INLINE_KEY_UTF8.0
        | EventFlags::CUSTOM_NAMED.0
        | EventFlags::KEY_SPLIT_BYTES.0;
    let added = EventFlags::FOCUS_VISIBLE.0
        | EventFlags::IN_TEXT_INPUT.0
        | EventFlags::TARGET_LOCAL_NORM.0
        | EventFlags::RAW_POINTER.0
        | EventFlags::POINTER_EXT.0
        | EventFlags::SCRUB.0
        | EventFlags::IN_INTERACTIVE_CONTROL.0
        | EventFlags::SCROLL_HELD.0
        | EventFlags::OUTSIDE_SURFACE.0;
    assert!(
        (existing & added) == 0,
        "FOCUS_VISIBLE / IN_TEXT_INPUT / TARGET_LOCAL_NORM must not overlap existing EventFlags bits"
    );
    assert!((EventFlags::FOCUS_VISIBLE.0 & EventFlags::IN_TEXT_INPUT.0) == 0);
    assert!((EventFlags::FOCUS_VISIBLE.0 & EventFlags::TARGET_LOCAL_NORM.0) == 0);
    assert!((EventFlags::IN_TEXT_INPUT.0 & EventFlags::TARGET_LOCAL_NORM.0) == 0);
    assert!(core::mem::size_of::<NvEvent>() == NV_EVENT_SIZE);
};

impl EventFlags {
    const INTERNAL_FRAMING_MASK: u32 = Self::UTF8_BYTES.0
        | Self::INLINE_KEY_UTF8.0
        | Self::CUSTOM_NAMED.0
        | Self::KEY_SPLIT_BYTES.0;

    /// Packs keyboard modifier booleans and repeat flag into [`EventFlags`].
    #[inline(always)]
    pub const fn from_modifiers(
        meta: bool,
        ctrl: bool,
        shift: bool,
        alt: bool,
        repeat: bool,
    ) -> Self {
        Self(
            (if meta { Self::MOD_META.0 } else { 0 })
                | (if ctrl { Self::MOD_CTRL.0 } else { 0 })
                | (if shift { Self::MOD_SHIFT.0 } else { 0 })
                | (if alt { Self::MOD_ALT.0 } else { 0 })
                | (if repeat { Self::MOD_REPEAT.0 } else { 0 }),
        )
    }

    /// The modifier keys alone, without [`Self::MOD_REPEAT`] and everything else.
    #[inline(always)]
    pub const fn modifiers(self) -> Self {
        Self(self.0 & (Self::MOD_META.0 | Self::MOD_CTRL.0 | Self::MOD_SHIFT.0 | Self::MOD_ALT.0))
    }

    /// Returns a copy with pointer button index (`0..=7`) encoded in [`Self::BUTTON_MASK`].
    #[inline(always)]
    pub const fn with_pointer_button(self, button: u8) -> Self {
        Self((self.0 & !Self::BUTTON_MASK.0) | (((button as u32) & 0x07) << Self::BUTTON_SHIFT))
    }

    /// Extracts the 3-bit pointer button index (`0` = primary, `1` = auxiliary, `2` = secondary).
    #[inline(always)]
    pub const fn pointer_button(self) -> u8 {
        ((self.0 & Self::BUTTON_MASK.0) >> Self::BUTTON_SHIFT) as u8
    }

    /// Returns `true` when Meta / Command modifier is held.
    #[inline(always)]
    pub const fn meta(self) -> bool {
        self.contains(Self::MOD_META)
    }

    /// Returns `true` when Control modifier is held.
    #[inline(always)]
    pub const fn ctrl(self) -> bool {
        self.contains(Self::MOD_CTRL)
    }

    /// Returns `true` when Shift modifier is held.
    #[inline(always)]
    pub const fn shift(self) -> bool {
        self.contains(Self::MOD_SHIFT)
    }

    /// Returns `true` when Alt / Option modifier is held.
    #[inline(always)]
    pub const fn alt(self) -> bool {
        self.contains(Self::MOD_ALT)
    }

    /// Returns `true` when this key event is an OS auto-repeat.
    #[inline(always)]
    pub const fn repeat(self) -> bool {
        self.contains(Self::MOD_REPEAT)
    }

    /// Returns `true` when either Meta/Command or Control is held.
    #[inline(always)]
    pub const fn has_primary_modifier(self) -> bool {
        self.meta() || self.ctrl()
    }

    /// Returns `true` when pointer capture is active ([`Self::CAPTURE`]).
    #[inline(always)]
    pub const fn is_capture(self) -> bool {
        self.contains(Self::CAPTURE)
    }

    /// Returns `true` when an IME composition session is active ([`Self::COMPOSING`]).
    #[inline(always)]
    pub const fn is_composing(self) -> bool {
        self.contains(Self::COMPOSING)
    }

    /// Returns `true` when `:focus-visible` modality applies ([`Self::FOCUS_VISIBLE`]).
    #[inline(always)]
    pub const fn focus_visible(self) -> bool {
        self.contains(Self::FOCUS_VISIBLE)
    }

    /// Returns `true` when focus is inside an editable text input ([`Self::IN_TEXT_INPUT`]).
    #[inline(always)]
    pub const fn in_text_input(self) -> bool {
        self.contains(Self::IN_TEXT_INPUT)
    }

    /// Returns `true` when focus is on an interactive activation control ([`Self::IN_INTERACTIVE_CONTROL`]).
    #[inline(always)]
    pub const fn in_interactive_control(self) -> bool {
        self.contains(Self::IN_INTERACTIVE_CONTROL)
    }

    /// Returns `true` when an element beside every surface has the focus ([`Self::OUTSIDE_SURFACE`]).
    #[inline(always)]
    pub const fn outside_surface(self) -> bool {
        self.contains(Self::OUTSIDE_SURFACE)
    }

    /// Returns `true` when this event is a continuous scrub sample ([`Self::SCRUB`]).
    #[inline(always)]
    pub const fn is_scrub(self) -> bool {
        self.contains(Self::SCRUB)
    }

    /// Returns `true` when `payload[4..6]` carries normalized target-local coordinates.
    #[inline(always)]
    pub const fn has_target_local_norm(self) -> bool {
        self.contains(Self::TARGET_LOCAL_NORM)
    }

    /// `false` when the event targets its node only ([`Self::NO_BUBBLE`]); unset events bubble.
    #[inline(always)]
    pub const fn bubbles(self) -> bool {
        !self.contains(Self::NO_BUBBLE)
    }

    /// Sets or clears [`Self::NO_BUBBLE`].
    #[inline(always)]
    pub const fn with_bubbles(self, bubbles: bool) -> Self {
        if bubbles {
            Self(self.0 & !Self::NO_BUBBLE.0)
        } else {
            Self(self.0 | Self::NO_BUBBLE.0)
        }
    }

    /// Clears internal byte-framing flags (`UTF8_BYTES`, `INLINE_KEY_UTF8`, `CUSTOM_NAMED`, `KEY_SPLIT_BYTES`).
    #[inline(always)]
    pub const fn without_internal_framing(self) -> Self {
        Self(self.0 & !Self::INTERNAL_FRAMING_MASK)
    }

    /// Returns `true` iff `bytes` carries a plain UTF-8 text payload (and NOT inline key physical
    /// `code`, split key `[key, code]`, or `CUSTOM_NAMED` `[name, data]`).
    #[inline(always)]
    pub const fn has_utf8_text(self) -> bool {
        (self.0 & Self::INTERNAL_FRAMING_MASK) == Self::UTF8_BYTES.0
    }
}
