//! Cross-platform soft keyboard insets (`KeyboardInsets`), double-padding-free avoidance
//! geometry (`effective_bottom_inset`), and Web `window.visualViewport` occlusion calculation.

/// Minimum vertical visual-viewport occlusion (in logical CSS px) treated as a virtual keyboard
/// rather than browser chrome or subpixel rounding jitter.
pub const VISUAL_VIEWPORT_KEYBOARD_THRESHOLD_PX: f32 = 80.0;

use core::mem::{align_of, offset_of, size_of};
use core::ops::{BitAnd, BitAndAssign, BitOr, BitOrAssign};

use nativeview_abi::{
    NV_KEYBOARD_INSET_FLAG_INTERACTIVE_DISMISS, NV_KEYBOARD_INSET_FLAG_OS_ADJUSTS_RESIZE,
    NV_KEYBOARD_INSET_FLAG_VISIBLE,
};

/// Packed `u16` state bitflags for [`KeyboardInsets`], eliminating unvalidated FFI `bool` UB.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, nativeview_codec::NvCodec)]
pub struct KeyboardInsetFlags(pub u16);

impl KeyboardInsetFlags {
    /// Empty bitmask with no keyboard flags set.
    pub const NONE: Self = Self(0);
    /// Soft keyboard is currently visible or interactively presenting.
    pub const VISIBLE: Self = Self(NV_KEYBOARD_INSET_FLAG_VISIBLE as u16);
    /// Host supports interactive drag-to-dismiss tracking (e.g. iOS scroll dismiss).
    pub const INTERACTIVE_DISMISS: Self = Self(NV_KEYBOARD_INSET_FLAG_INTERACTIVE_DISMISS as u16);
    /// OS has already resized the surface window above the keyboard (e.g. Android `adjustResize`).
    pub const OS_ADJUSTS_RESIZE: Self = Self(NV_KEYBOARD_INSET_FLAG_OS_ADJUSTS_RESIZE as u16);
    /// Mask of every defined flag bit.
    pub const ALL: Self = Self(
        Self::VISIBLE.0 | Self::INTERACTIVE_DISMISS.0 | Self::OS_ADJUSTS_RESIZE.0,
    );

    /// Returns the raw `u16` bitmask.
    #[inline(always)]
    pub const fn bits(self) -> u16 {
        self.0
    }

    /// Constructs flags from raw bits, truncating unknown bits.
    #[inline(always)]
    pub const fn from_bits_truncate(bits: u16) -> Self {
        Self(bits & Self::ALL.0)
    }

    /// Returns `true` when every flag in `other` is set in `self`.
    #[inline(always)]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    /// Returns the bitwise union (`self | other`).
    #[inline(always)]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

impl BitOr for KeyboardInsetFlags {
    type Output = Self;
    #[inline(always)]
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

impl BitOrAssign for KeyboardInsetFlags {
    #[inline(always)]
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

impl BitAnd for KeyboardInsetFlags {
    type Output = Self;
    #[inline(always)]
    fn bitand(self, rhs: Self) -> Self {
        Self(self.0 & rhs.0)
    }
}

impl BitAndAssign for KeyboardInsetFlags {
    #[inline(always)]
    fn bitand_assign(&mut self, rhs: Self) {
        self.0 &= rhs.0;
    }
}

/// Platform keyboard presentation/dismissal animation duration in milliseconds.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, nativeview_codec::NvCodec)]
pub struct AnimationDurationMs(pub u16);

impl PartialEq<u16> for AnimationDurationMs {
    #[inline]
    fn eq(&self, other: &u16) -> bool {
        self.0 == *other
    }
}

impl From<AnimationDurationMs> for u32 {
    #[inline]
    fn from(v: AnimationDurationMs) -> u32 {
        u32::from(v.0)
    }
}

/// Soft/virtual keyboard occlusion geometry propagated from mobile and web hosts.
///
/// Compact 8-byte `#[repr(C)]` layout (`f32 + u16 + u16`, zero padding, zero raw FFI `bool` UB)
/// shared across `nativeview-abi`, `nativeview-interop::traits::TraitEnvironment`, `nativeview-backend-web`, and `nativeview-ui`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default, nativeview_codec::NvCodec)]
pub struct KeyboardInsets {
    /// Occluded vertical height at the bottom of the viewport in logical points/dp (`>= 0.0`).
    pub height: f32,
    /// Platform keyboard presentation/dismissal animation duration in milliseconds.
    pub animation_duration_ms: AnimationDurationMs,
    /// Packed host-reported state flags (`VISIBLE`, `INTERACTIVE_DISMISS`, `OS_ADJUSTS_RESIZE`).
    pub flags: KeyboardInsetFlags,
}

const _: () = {
    assert!(size_of::<KeyboardInsets>() == 8);
    assert!(align_of::<KeyboardInsets>() == 4);
    assert!(offset_of!(KeyboardInsets, height) == 0);
    assert!(offset_of!(KeyboardInsets, animation_duration_ms) == 4);
    assert!(offset_of!(KeyboardInsets, flags) == 6);
    assert!(KeyboardInsetFlags::VISIBLE.bits() as u32 == NV_KEYBOARD_INSET_FLAG_VISIBLE);
    assert!(
        KeyboardInsetFlags::INTERACTIVE_DISMISS.bits() as u32
            == NV_KEYBOARD_INSET_FLAG_INTERACTIVE_DISMISS
    );
    assert!(
        KeyboardInsetFlags::OS_ADJUSTS_RESIZE.bits() as u32
            == NV_KEYBOARD_INSET_FLAG_OS_ADJUSTS_RESIZE
    );
};

impl KeyboardInsets {
    /// Hidden / dismissed keyboard with zero occlusion.
    pub const HIDDEN: Self = Self {
        height: 0.0,
        animation_duration_ms: AnimationDurationMs(0),
        flags: KeyboardInsetFlags::NONE,
    };

    /// Constructs a [`KeyboardInsets`] value, clamping negative or non-finite heights to `0.0`,
    /// clearing [`KeyboardInsetFlags::VISIBLE`] whenever the sanitized height is `0.0` (RN #59559),
    /// and truncating unknown reserved flag bits.
    #[inline]
    pub const fn new(height: f32, animation_duration_ms: u16, flags: KeyboardInsetFlags) -> Self {
        let sanitized = if height.is_finite() && height > 0.0 {
            height
        } else {
            0.0
        };
        let mut bits = flags.bits();
        if sanitized <= 0.0 {
            bits &= !KeyboardInsetFlags::VISIBLE.bits();
        }
        Self {
            height: sanitized,
            animation_duration_ms: AnimationDurationMs(animation_duration_ms),
            flags: KeyboardInsetFlags::from_bits_truncate(bits),
        }
    }

    /// Whether the on-screen keyboard is currently visible or interactively presenting.
    #[inline(always)]
    pub const fn visible(self) -> bool {
        self.flags.contains(KeyboardInsetFlags::VISIBLE)
    }

    /// Whether the host supports interactive drag-to-dismiss tracking.
    #[inline(always)]
    pub const fn interactive_dismiss(self) -> bool {
        self.flags.contains(KeyboardInsetFlags::INTERACTIVE_DISMISS)
    }

    /// Whether the host window is already resized above the keyboard by the OS (`adjustResize`).
    #[inline(always)]
    pub const fn os_adjusts_resize(self) -> bool {
        self.flags.contains(KeyboardInsetFlags::OS_ADJUSTS_RESIZE)
    }

    /// Encodes `self` into the canonical 8-byte little-endian `SERVICE_WINDOW` wire payload.
    #[inline]
    pub const fn to_le_bytes(self) -> [u8; 8] {
        let h = self.height.to_le_bytes();
        let dur = self.animation_duration_ms.0.to_le_bytes();
        let fl = self.flags.bits().to_le_bytes();
        [h[0], h[1], h[2], h[3], dur[0], dur[1], fl[0], fl[1]]
    }

    /// Decodes a canonical 8-byte little-endian `SERVICE_WINDOW` wire payload with sanitization.
    #[inline]
    pub fn from_le_bytes(bytes: [u8; 8]) -> Self {
        let mut reader = nativeview_codec::ByteReader::new(&bytes);
        let Ok(raw) = <Self as nativeview_codec::NvDecode>::decode(&mut reader) else {
            return Self::HIDDEN;
        };
        Self::new(raw.height, raw.animation_duration_ms.0, raw.flags)
    }

    /// Computes the effective bottom inset combining `safe_area_bottom` and `self`; see
    /// [`effective_bottom_inset`].
    #[inline]
    pub fn effective_bottom_inset(self, safe_area_bottom: f32) -> f32 {
        effective_bottom_inset(safe_area_bottom, self)
    }
}

/// Computes the effective bottom inset (in logical points/dp) for sticky bottom UI (such as chat
/// composers and bottom action bars), reading `keyboard.os_adjusts_resize()` automatically to
/// solve both classic mobile keyboard bugs without manual platform props:
///
/// 1. **Zero double-padding** when `keyboard.os_adjusts_resize() == true` (e.g. Android
///    `adjustResize`): when the keyboard is visible, the OS has already resized the window above
///    the keyboard and covered the bottom navigation bar, so the effective bottom inset is `0.0`;
///    when hidden, the normal `safe_area_bottom` applies.
/// 2. **No home-indicator + keyboard double sum** when `keyboard.os_adjusts_resize() == false`
///    (iOS, Android edge-to-edge `adjustNothing`, Web `visualViewport` overlay): uses
///    `safe_area_bottom.max(keyboard.height)` when the keyboard is visible so interactive drag
///    dismiss smoothly settles onto the home indicator without dipping underneath or double-adding.
#[inline]
pub fn effective_bottom_inset(safe_area_bottom: f32, keyboard: KeyboardInsets) -> f32 {
    let safe = if safe_area_bottom.is_finite() {
        safe_area_bottom.max(0.0)
    } else {
        0.0
    };
    if !keyboard.visible() {
        return safe;
    }
    if keyboard.os_adjusts_resize() {
        return 0.0;
    }
    let kb_height = if keyboard.height.is_finite() {
        keyboard.height.max(0.0)
    } else {
        0.0
    };
    safe.max(kb_height)
}

/// Derives [`KeyboardInsets`] from browser `window.innerHeight` and `window.visualViewport`
/// (`height`, `offsetTop`, `scale`) geometry.
///
/// Ignores pinch-zoomed viewports (`visual_scale > 1.05`) and minor chrome/rounding deltas below
/// [`VISUAL_VIEWPORT_KEYBOARD_THRESHOLD_PX`].
#[inline]
pub fn keyboard_insets_from_visual_viewport(
    layout_height: f32,
    visual_height: f32,
    visual_offset_top: f32,
    visual_scale: f32,
) -> KeyboardInsets {
    if !layout_height.is_finite()
        || !visual_height.is_finite()
        || layout_height <= 0.0
        || visual_height <= 0.0
    {
        return KeyboardInsets::HIDDEN;
    }
    if visual_scale.is_finite() && visual_scale > 1.05 {
        return KeyboardInsets::HIDDEN;
    }
    let offset = if visual_offset_top.is_finite() {
        visual_offset_top.max(0.0)
    } else {
        0.0
    };
    let occluded = (layout_height - (visual_height + offset)).max(0.0);
    if occluded >= VISUAL_VIEWPORT_KEYBOARD_THRESHOLD_PX {
        KeyboardInsets::new(occluded, 0, KeyboardInsetFlags::VISIBLE)
    } else {
        KeyboardInsets::HIDDEN
    }
}

/// Derives [`KeyboardInsets`] for a browser that resizes the layout viewport when the soft keyboard
/// opens (`interactive-widget=resizes-content`): the keyboard covers `baseline_height -
/// layout_height`, where `baseline_height` is the tallest layout height seen at the current width.
///
/// The surface already sits above the keyboard, so a visible result carries
/// [`KeyboardInsetFlags::OS_ADJUSTS_RESIZE`]. Shrinks below
/// [`VISUAL_VIEWPORT_KEYBOARD_THRESHOLD_PX`] (browser toolbars) report hidden.
#[inline]
pub fn keyboard_insets_from_layout_resize(baseline_height: f32, layout_height: f32) -> KeyboardInsets {
    if !baseline_height.is_finite() || !layout_height.is_finite() || layout_height <= 0.0 {
        return KeyboardInsets::HIDDEN;
    }
    let shrink = baseline_height - layout_height;
    if shrink >= VISUAL_VIEWPORT_KEYBOARD_THRESHOLD_PX {
        KeyboardInsets::new(
            shrink,
            0,
            KeyboardInsetFlags::VISIBLE | KeyboardInsetFlags::OS_ADJUSTS_RESIZE,
        )
    } else {
        KeyboardInsets::HIDDEN
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effective_bottom_inset_prevents_double_padding_and_home_indicator_sum() {
        // Keyboard closed -> respects bottom safe area regardless of resize mode.
        assert_eq!(effective_bottom_inset(34.0, KeyboardInsets::HIDDEN), 34.0);
        let closed_resize = KeyboardInsets::new(0.0, 0, KeyboardInsetFlags::OS_ADJUSTS_RESIZE);
        assert_eq!(effective_bottom_inset(24.0, closed_resize), 24.0);

        // Stale non-zero height while visible == false is ignored.
        let stale_closed =
            KeyboardInsets::new(310.0, 250, KeyboardInsetFlags::INTERACTIVE_DISMISS);
        assert_eq!(effective_bottom_inset(34.0, stale_closed), 34.0);
        let stale_closed_resize = KeyboardInsets::new(
            310.0,
            250,
            KeyboardInsetFlags::INTERACTIVE_DISMISS | KeyboardInsetFlags::OS_ADJUSTS_RESIZE,
        );
        assert_eq!(effective_bottom_inset(24.0, stale_closed_resize), 24.0);

        // iOS / edge-to-edge overlay: max(safe_area_bottom, keyboard.height), NEVER sum!
        let ios_open = KeyboardInsets::new(
            336.0,
            250,
            KeyboardInsetFlags::VISIBLE | KeyboardInsetFlags::INTERACTIVE_DISMISS,
        );
        assert_eq!(effective_bottom_inset(34.0, ios_open), 336.0);
        assert_eq!(ios_open.effective_bottom_inset(34.0), 336.0);

        // iOS interactive drag-dismiss below home-indicator height smoothly floors at safe area.
        let ios_dragging = KeyboardInsets::new(
            18.0,
            0,
            KeyboardInsetFlags::VISIBLE | KeyboardInsetFlags::INTERACTIVE_DISMISS,
        );
        assert_eq!(effective_bottom_inset(34.0, ios_dragging), 34.0);

        // Android adjustResize: zero double-padding when keyboard is open.
        let android_open = KeyboardInsets::new(
            300.0,
            200,
            KeyboardInsetFlags::VISIBLE | KeyboardInsetFlags::OS_ADJUSTS_RESIZE,
        );
        assert!(android_open.os_adjusts_resize());
        assert_eq!(effective_bottom_inset(24.0, android_open), 0.0);

        // Non-finite, negative & zero-height show notifications normalize to hidden (`!visible()`, RN #59559).
        let zero_show = KeyboardInsets::new(
            0.0,
            250,
            KeyboardInsetFlags::VISIBLE | KeyboardInsetFlags::INTERACTIVE_DISMISS,
        );
        assert_eq!(zero_show.height, 0.0);
        assert!(!zero_show.visible());
        assert!(zero_show.interactive_dismiss());
        assert_eq!(effective_bottom_inset(34.0, zero_show), 34.0);

        let mut raw_empty_show = [0u8; 8];
        raw_empty_show[4..6].copy_from_slice(&250u16.to_le_bytes());
        raw_empty_show[6..8].copy_from_slice(&KeyboardInsetFlags::VISIBLE.bits().to_le_bytes());
        let decoded_empty = KeyboardInsets::from_le_bytes(raw_empty_show);
        assert_eq!(decoded_empty.height, 0.0);
        assert!(!decoded_empty.visible());

        assert_eq!(
            effective_bottom_inset(
                f32::NAN,
                KeyboardInsets::new(-10.0, 0, KeyboardInsetFlags::VISIBLE),
            ),
            0.0
        );
        assert_eq!(
            effective_bottom_inset(
                -5.0,
                KeyboardInsets::new(f32::INFINITY, 0, KeyboardInsetFlags::VISIBLE),
            ),
            0.0
        );

        // Canonical 8-byte LE wire roundtrip truncates unknown reserved bits.
        let wire = ios_open.to_le_bytes();
        assert_eq!(KeyboardInsets::from_le_bytes(wire), ios_open);
        let mut polluted = wire;
        polluted[7] = 0xFF;
        assert_eq!(KeyboardInsets::from_le_bytes(polluted), ios_open);
    }

    #[test]
    fn visual_viewport_derivation_handles_keyboard_chrome_and_pinch_zoom() {
        // Mobile Safari keyboard opens: layout=844, visual=508 -> occluded=336px.
        let kb = keyboard_insets_from_visual_viewport(844.0, 508.0, 0.0, 1.0);
        assert!(kb.visible());
        assert!(!kb.os_adjusts_resize());
        assert_eq!(kb.height, 336.0);

        // Account for visualViewport.offsetTop when scrolled.
        let kb_scrolled = keyboard_insets_from_visual_viewport(844.0, 508.0, 20.0, 1.0);
        assert!(kb_scrolled.visible());
        assert_eq!(kb_scrolled.height, 316.0);

        // Small URL-bar delta (< 80px) does not falsely report a keyboard.
        assert_eq!(
            keyboard_insets_from_visual_viewport(844.0, 790.0, 0.0, 1.0),
            KeyboardInsets::HIDDEN
        );

        // Pinch-zoom shrinks visualViewport.height without opening a keyboard.
        assert_eq!(
            keyboard_insets_from_visual_viewport(844.0, 422.0, 0.0, 2.0),
            KeyboardInsets::HIDDEN
        );
    }

    #[test]
    fn layout_resize_derivation_reports_os_adjusted_keyboard() {
        // Chrome Android `resizes-content`: 852 -> 516 layout height = 336px keyboard.
        let kb = keyboard_insets_from_layout_resize(852.0, 516.0);
        assert!(kb.visible() && kb.os_adjusts_resize());
        assert_eq!(kb.height, 336.0);
        // The surface already shrank, so sticky bottom UI adds nothing.
        assert_eq!(effective_bottom_inset(34.0, kb), 0.0);

        // Exactly the threshold counts; toolbar-sized shrinks do not.
        assert!(keyboard_insets_from_layout_resize(852.0, 852.0 - VISUAL_VIEWPORT_KEYBOARD_THRESHOLD_PX).visible());
        assert_eq!(keyboard_insets_from_layout_resize(852.0, 796.0), KeyboardInsets::HIDDEN);
        // Growth past the baseline, zero, negative and non-finite inputs are hidden.
        for (base, layout) in [
            (852.0, 900.0),
            (852.0, 0.0),
            (852.0, -10.0),
            (f32::NAN, 500.0),
            (852.0, f32::NAN),
            (f32::INFINITY, 500.0),
            (852.0, f32::INFINITY),
        ] {
            assert_eq!(keyboard_insets_from_layout_resize(base, layout), KeyboardInsets::HIDDEN, "{base} {layout}");
        }
    }
}
