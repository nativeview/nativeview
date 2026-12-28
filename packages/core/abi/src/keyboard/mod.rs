//! Cross-platform soft keyboard insets ([`KeyboardInsets`]), the app's keyboard presentation
//! choice ([`KeyboardMode`]), and double-padding-free avoidance geometry
//! ([`effective_bottom_inset`]).

use core::mem::size_of;
use core::ops::{BitAnd, BitAndAssign, BitOr, BitOrAssign};

use nativeview_abi_macros::{NvAbi, ReprEnum};

use crate::{
    NV_KEYBOARD_INSET_FLAG_INTERACTIVE_DISMISS, NV_KEYBOARD_INSET_FLAG_OS_ADJUSTS_RESIZE,
    NV_KEYBOARD_INSET_FLAG_VISIBLE,
};

/// Packed `u16` state bitflags for [`KeyboardInsets`], eliminating unvalidated FFI `bool` UB.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, nativeview_codec::NvCodec, NvAbi)]
#[nativeview_abi(name = "NvKeyboardInsetFlags")]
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, nativeview_codec::NvCodec, NvAbi)]
#[nativeview_abi(name = "NvAnimationDurationMs")]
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
/// Compact 8-byte value (`f32 + u16 + u16`, zero padding): the little-endian
/// `NV_EVENT_WINDOW_KEYBOARD_INSETS` payload, byte for byte. Hosts write what the OS reports;
/// [`KeyboardInsets::from_le_bytes`] is where every value is cleaned.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default, nativeview_codec::NvCodec, NvAbi)]
#[nativeview_abi(name = "NvKeyboardInsets", size = 8)]
pub struct KeyboardInsets {
    /// Occluded vertical height at the bottom of the viewport in logical points/dp (`>= 0.0`).
    #[nativeview_abi(offset = 0)]
    pub height: f32,
    /// Platform keyboard presentation/dismissal animation duration in milliseconds.
    #[nativeview_abi(offset = 4)]
    pub animation_duration_ms: AnimationDurationMs,
    /// Packed host-reported state flags (`VISIBLE`, `INTERACTIVE_DISMISS`, `OS_ADJUSTS_RESIZE`).
    #[nativeview_abi(offset = 6)]
    pub flags: KeyboardInsetFlags,
}

const _: () = assert!(size_of::<KeyboardInsets>() == crate::NV_WINDOW_KEYBOARD_INSETS_BYTES as usize);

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

    /// Whether `next` tells an app nothing new after `self`: the same height and flags with the same
    /// duration, or the zero-duration notification that follows an animation (`keyboardDidShow`
    /// after `keyboardWillShow`).
    #[inline]
    pub fn settles_into(self, next: Self) -> bool {
        self.height == next.height
            && self.flags == next.flags
            && (next.animation_duration_ms.0 == 0
                || next.animation_duration_ms == self.animation_duration_ms)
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

/// Minimum keyboard width as a share of the layout width for a docked keyboard. Split and
/// floating (iPad, foldables, Windows touch) keyboards are narrower and cover no full-width band.
pub const KEYBOARD_DOCK_MIN_WIDTH_RATIO: f32 =
    crate::host::NV_KEYBOARD_DOCK_MIN_WIDTH_PCT as f32 / 100.0;

/// Gap (logical px/dp) kept between a revealed focused field and the keyboard's top edge.
pub const KEYBOARD_REVEAL_MARGIN_PX: f32 = crate::host::NV_KEYBOARD_REVEAL_MARGIN_PX as f32;

/// Wire/manifest discriminant for [`KeyboardMode::Auto`].
pub const NV_KEYBOARD_MODE_AUTO: u8 = KeyboardMode::Auto as u8;
/// Wire/manifest discriminant for [`KeyboardMode::Overlay`].
pub const NV_KEYBOARD_MODE_OVERLAY: u8 = KeyboardMode::Overlay as u8;
/// Wire/manifest discriminant for [`KeyboardMode::Resize`].
pub const NV_KEYBOARD_MODE_RESIZE: u8 = KeyboardMode::Resize as u8;

/// Android `<meta-data android:name="...">` key carrying the app's configured [`KeyboardMode`].
pub const ANDROID_META_KEYBOARD_MODE: &str = "nv.keyboard_mode";
/// Apple `Info.plist` string key carrying the app's configured [`KeyboardMode`].
pub const APPLE_PLIST_KEY_KEYBOARD_MODE: &str = "NVKeyboardMode";

/// The layout-viewport y (logical px/dp) a focused field's bottom edge has to stay above while
/// `keyboard` shows: the keyboard's top edge minus [`KEYBOARD_REVEAL_MARGIN_PX`] for an overlaying
/// keyboard, the layout bottom minus the margin when the OS already resized the surface above it,
/// and `None` while no keyboard shows (nothing to reveal).
#[inline]
pub fn keyboard_reveal_limit(layout_height: f32, keyboard: KeyboardInsets) -> Option<f32> {
    if !keyboard.visible() || !layout_height.is_finite() || layout_height <= 0.0 {
        return None;
    }
    let covered = if keyboard.os_adjusts_resize() {
        0.0
    } else {
        keyboard.height
    };
    Some((layout_height - covered - KEYBOARD_REVEAL_MARGIN_PX).max(0.0))
}

/// How an app wants the soft keyboard to meet its surface.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, NvAbi, ReprEnum)]
#[nativeview_abi(name = "NvKeyboardMode", c_prefix = "NV_KEYBOARD_MODE_")]
pub enum KeyboardMode {
    /// The host picks: overlay where the platform reports the keyboard's exact geometry (iOS,
    /// Android API 30+ `WindowInsetsAnimation`, Chromium's VirtualKeyboard API), resize elsewhere.
    #[default]
    Auto = 0,
    /// The keyboard covers the bottom of the surface; [`KeyboardInsets`] report the covered height
    /// and `KeyboardAvoidingView` / [`effective_bottom_inset`] lift content above it.
    Overlay = 1,
    /// The platform shrinks the surface above the keyboard; visible [`KeyboardInsets`] carry
    /// [`KeyboardInsetFlags::OS_ADJUSTS_RESIZE`] so content is not lifted twice.
    Resize = 2,
}

impl KeyboardMode {
    /// The lowercase name (`auto`, `overlay`, `resize`).
    pub const fn name(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Overlay => "overlay",
            Self::Resize => "resize",
        }
    }

    /// The mode named `name` (see [`Self::name`]), ASCII case-insensitive.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.name().eq_ignore_ascii_case(name.trim()))
    }

    /// Canonical Android `android:windowSoftInputMode` attribute value for `AndroidManifest.xml`.
    #[inline]
    pub const fn android_soft_input_mode_attr(self) -> &'static str {
        match self {
            Self::Auto | Self::Overlay => "adjustNothing|stateHidden",
            Self::Resize => "adjustResize|stateHidden",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effective_bottom_inset_prevents_double_padding_and_home_indicator_sum() {
        assert_eq!(effective_bottom_inset(34.0, KeyboardInsets::HIDDEN), 34.0);
        let closed_resize = KeyboardInsets::new(0.0, 0, KeyboardInsetFlags::OS_ADJUSTS_RESIZE);
        assert_eq!(effective_bottom_inset(24.0, closed_resize), 24.0);

        let stale_closed =
            KeyboardInsets::new(310.0, 250, KeyboardInsetFlags::INTERACTIVE_DISMISS);
        assert_eq!(effective_bottom_inset(34.0, stale_closed), 34.0);
        let stale_closed_resize = KeyboardInsets::new(
            310.0,
            250,
            KeyboardInsetFlags::INTERACTIVE_DISMISS | KeyboardInsetFlags::OS_ADJUSTS_RESIZE,
        );
        assert_eq!(effective_bottom_inset(24.0, stale_closed_resize), 24.0);

        let ios_open = KeyboardInsets::new(
            336.0,
            250,
            KeyboardInsetFlags::VISIBLE | KeyboardInsetFlags::INTERACTIVE_DISMISS,
        );
        assert_eq!(effective_bottom_inset(34.0, ios_open), 336.0);
        assert_eq!(ios_open.effective_bottom_inset(34.0), 336.0);

        let ios_dragging = KeyboardInsets::new(
            18.0,
            0,
            KeyboardInsetFlags::VISIBLE | KeyboardInsetFlags::INTERACTIVE_DISMISS,
        );
        assert_eq!(effective_bottom_inset(34.0, ios_dragging), 34.0);

        let android_open = KeyboardInsets::new(
            300.0,
            200,
            KeyboardInsetFlags::VISIBLE | KeyboardInsetFlags::OS_ADJUSTS_RESIZE,
        );
        assert!(android_open.os_adjusts_resize());
        assert_eq!(effective_bottom_inset(24.0, android_open), 0.0);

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

        let wire = ios_open.to_le_bytes();
        assert_eq!(KeyboardInsets::from_le_bytes(wire), ios_open);
        let mut polluted = wire;
        polluted[7] = 0xFF;
        assert_eq!(KeyboardInsets::from_le_bytes(polluted), ios_open);
    }

    #[test]
    fn keyboard_mode_names_round_trip() {
        for mode in KeyboardMode::ALL {
            assert_eq!(KeyboardMode::from_name(mode.name()), Some(mode));
        }
        assert_eq!(KeyboardMode::from_name(" Overlay "), Some(KeyboardMode::Overlay));
        assert_eq!(KeyboardMode::from_name("RESIZE"), Some(KeyboardMode::Resize));
        assert_eq!(KeyboardMode::from_name("pan"), None);
        assert_eq!(KeyboardMode::default(), KeyboardMode::Auto);
        for mode in KeyboardMode::ALL {
            assert_eq!(KeyboardMode::try_from_u8(mode.as_u8()), Some(mode));
        }
        assert_eq!(KeyboardMode::try_from_u8(99), None);
        assert_eq!(KeyboardMode::Auto.android_soft_input_mode_attr(), "adjustNothing|stateHidden");
        assert_eq!(KeyboardMode::Overlay.android_soft_input_mode_attr(), "adjustNothing|stateHidden");
        assert_eq!(KeyboardMode::Resize.android_soft_input_mode_attr(), "adjustResize|stateHidden");

        let overlay = KeyboardInsets::new(300.0, 200, KeyboardInsetFlags::VISIBLE);
        assert_eq!(keyboard_reveal_limit(800.0, overlay), Some(800.0 - 300.0 - KEYBOARD_REVEAL_MARGIN_PX));
        let resized = KeyboardInsets::new(300.0, 200, KeyboardInsetFlags::VISIBLE | KeyboardInsetFlags::OS_ADJUSTS_RESIZE);
        assert_eq!(keyboard_reveal_limit(500.0, resized), Some(500.0 - KEYBOARD_REVEAL_MARGIN_PX));
        assert_eq!(keyboard_reveal_limit(800.0, KeyboardInsets::HIDDEN), None);
        assert_eq!(keyboard_reveal_limit(200.0, overlay), Some(0.0));
        assert_eq!(keyboard_reveal_limit(f32::NAN, overlay), None);
    }
}
