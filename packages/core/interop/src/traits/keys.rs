//! Built-in zero-allocation [`TraitKey`] implementations backed by [`BuiltinTraits`].

use super::builtin::{BuiltinTraitSlot, BuiltinTraits, TraitKey};
use super::types::{
    browser_alignment_changed, f32_changed, BrowserViewportAlignment, CanHover, ColorScheme,
    ContainerSize, DeviceFormFactor, DeviceTier, DisplayCornerRadii, DisplayCutout,
    HasHardwareKeyboard, HighContrast, HostToolkit, KeyboardInsets, Locale, PlatformOs,
    PointerKind, Printing, ReducedMotion, SafeAreaInsets, ScaleFactor, SizeClass, TextScale,
    UiDensity, VerticalSizeClass, ViewportOrientation,
};

macro_rules! impl_builtin_trait_key {
    ($key:ty, $val:ty, $slot:ident, $field:ident, $default:expr) => {
        impl TraitKey for $key {
            type Value = $val;

            #[inline]
            fn default_value() -> Self::Value {
                $default
            }

            const BUILTIN_SLOT: Option<BuiltinTraitSlot> = Some(BuiltinTraitSlot::$slot);

            #[inline]
            fn read_builtin(builtins: &BuiltinTraits) -> Option<Self::Value> {
                Some(builtins.$field)
            }

            #[inline]
            fn write_builtin(builtins: &mut BuiltinTraits, value: &Self::Value) -> Option<bool> {
                let changed = builtins.$field != *value;
                builtins.$field = *value;
                Some(changed)
            }
        }
    };
}

macro_rules! impl_builtin_f32_trait_key {
    ($key:ty, $slot:ident, $field:ident, $default:expr) => {
        impl TraitKey for $key {
            type Value = f32;

            #[inline]
            fn default_value() -> f32 {
                $default
            }

            const BUILTIN_SLOT: Option<BuiltinTraitSlot> = Some(BuiltinTraitSlot::$slot);

            #[inline]
            fn read_builtin(builtins: &BuiltinTraits) -> Option<f32> {
                Some(builtins.$field)
            }

            #[inline]
            fn write_builtin(builtins: &mut BuiltinTraits, value: &f32) -> Option<bool> {
                let changed = f32_changed(builtins.$field, *value);
                builtins.$field = *value;
                Some(changed)
            }
        }
    };
}

impl_builtin_trait_key!(PlatformOs, PlatformOs, PlatformOs, platform_os, PlatformOs::Unknown);
impl_builtin_trait_key!(
    DeviceFormFactor,
    DeviceFormFactor,
    DeviceFormFactor,
    device_form_factor,
    DeviceFormFactor::Desktop
);
impl_builtin_trait_key!(HostToolkit, HostToolkit, HostToolkit, host_toolkit, HostToolkit::Headless);
impl_builtin_trait_key!(SizeClass, SizeClass, SizeClass, size_class, SizeClass::Compact);
impl_builtin_trait_key!(
    VerticalSizeClass,
    SizeClass,
    VerticalSizeClass,
    vertical_size_class,
    SizeClass::Compact
);
impl_builtin_trait_key!(
    ViewportOrientation,
    ViewportOrientation,
    Orientation,
    orientation,
    ViewportOrientation::Portrait
);
impl_builtin_trait_key!(PointerKind, PointerKind, PointerKind, pointer_kind, PointerKind::Fine);
impl_builtin_trait_key!(CanHover, bool, CanHover, can_hover, false);
impl_builtin_trait_key!(
    HasHardwareKeyboard,
    bool,
    HasHardwareKeyboard,
    has_hardware_keyboard,
    false
);
impl_builtin_trait_key!(ColorScheme, ColorScheme, ColorScheme, color_scheme, ColorScheme::Light);
impl_builtin_trait_key!(ReducedMotion, bool, ReducedMotion, reduced_motion, false);
impl_builtin_trait_key!(HighContrast, bool, HighContrast, high_contrast, false);
impl_builtin_trait_key!(UiDensity, UiDensity, UiDensity, ui_density, UiDensity::Comfortable);
impl_builtin_trait_key!(Locale, Locale, Locale, locale, Locale::EN_US);
impl_builtin_trait_key!(DeviceTier, DeviceTier, DeviceTier, device_tier, DeviceTier::Standard);

// True for a moment on one host: not worth a slot in every environment.
impl TraitKey for Printing {
    type Value = bool;

    #[inline]
    fn default_value() -> bool {
        false
    }
}

impl_builtin_f32_trait_key!(ScaleFactor, ScaleFactor, scale_factor, 1.0);

impl TraitKey for TextScale {
    type Value = f32;

    #[inline]
    fn default_value() -> f32 {
        TextScale::DEFAULT
    }

    const BUILTIN_SLOT: Option<BuiltinTraitSlot> = Some(BuiltinTraitSlot::TextScale);

    #[inline]
    fn read_builtin(builtins: &BuiltinTraits) -> Option<f32> {
        Some(builtins.text_scale)
    }

    #[inline]
    fn write_builtin(builtins: &mut BuiltinTraits, value: &f32) -> Option<bool> {
        let sanitized = TextScale::sanitize(*value);
        let changed = f32_changed(builtins.text_scale, sanitized);
        builtins.text_scale = sanitized;
        Some(changed)
    }
}

impl TraitKey for ContainerSize {
    type Value = ContainerSize;

    #[inline]
    fn default_value() -> ContainerSize {
        ContainerSize::ZERO
    }

    const BUILTIN_SLOT: Option<BuiltinTraitSlot> = Some(BuiltinTraitSlot::ContainerSize);

    #[inline]
    fn read_builtin(builtins: &BuiltinTraits) -> Option<ContainerSize> {
        Some(builtins.container_size)
    }

    #[inline]
    fn write_builtin(builtins: &mut BuiltinTraits, value: &ContainerSize) -> Option<bool> {
        let changed = f32_changed(builtins.container_size.width, value.width)
            || f32_changed(builtins.container_size.height, value.height)
            || builtins.container_size.class != value.class;
        builtins.container_size = *value;
        Some(changed)
    }
}

impl TraitKey for SafeAreaInsets {
    type Value = SafeAreaInsets;

    #[inline]
    fn default_value() -> SafeAreaInsets {
        SafeAreaInsets::ZERO
    }

    const BUILTIN_SLOT: Option<BuiltinTraitSlot> = Some(BuiltinTraitSlot::SafeAreaInsets);

    #[inline]
    fn read_builtin(builtins: &BuiltinTraits) -> Option<SafeAreaInsets> {
        Some(builtins.safe_area)
    }

    #[inline]
    fn write_builtin(builtins: &mut BuiltinTraits, value: &SafeAreaInsets) -> Option<bool> {
        let changed = f32_changed(builtins.safe_area.top, value.top)
            || f32_changed(builtins.safe_area.right, value.right)
            || f32_changed(builtins.safe_area.bottom, value.bottom)
            || f32_changed(builtins.safe_area.left, value.left);
        builtins.safe_area = *value;
        Some(changed)
    }
}

impl TraitKey for KeyboardInsets {
    type Value = KeyboardInsets;

    #[inline]
    fn default_value() -> KeyboardInsets {
        KeyboardInsets::HIDDEN
    }

    const BUILTIN_SLOT: Option<BuiltinTraitSlot> = Some(BuiltinTraitSlot::KeyboardInsets);

    #[inline]
    fn read_builtin(builtins: &BuiltinTraits) -> Option<KeyboardInsets> {
        Some(builtins.keyboard_insets)
    }

    #[inline]
    fn write_builtin(builtins: &mut BuiltinTraits, value: &KeyboardInsets) -> Option<bool> {
        let changed = f32_changed(builtins.keyboard_insets.height, value.height)
            || builtins.keyboard_insets.animation_duration_ms != value.animation_duration_ms
            || builtins.keyboard_insets.flags != value.flags;
        builtins.keyboard_insets = *value;
        Some(changed)
    }
}

impl TraitKey for DisplayCutout {
    type Value = DisplayCutout;

    #[inline]
    fn default_value() -> DisplayCutout {
        DisplayCutout::NONE
    }

    const BUILTIN_SLOT: Option<BuiltinTraitSlot> = Some(BuiltinTraitSlot::DisplayCutout);

    #[inline]
    fn read_builtin(builtins: &BuiltinTraits) -> Option<DisplayCutout> {
        Some(builtins.display_cutout)
    }

    #[inline]
    fn write_builtin(builtins: &mut BuiltinTraits, value: &DisplayCutout) -> Option<bool> {
        let next = value.sanitized();
        let changed = builtins.display_cutout != next;
        builtins.display_cutout = next;
        Some(changed)
    }
}

impl TraitKey for DisplayCornerRadii {
    type Value = DisplayCornerRadii;

    #[inline]
    fn default_value() -> DisplayCornerRadii {
        DisplayCornerRadii::ZERO
    }

    const BUILTIN_SLOT: Option<BuiltinTraitSlot> = Some(BuiltinTraitSlot::DisplayCornerRadii);

    #[inline]
    fn read_builtin(builtins: &BuiltinTraits) -> Option<DisplayCornerRadii> {
        Some(builtins.display_corners)
    }

    #[inline]
    fn write_builtin(builtins: &mut BuiltinTraits, value: &DisplayCornerRadii) -> Option<bool> {
        let next = value.sanitized();
        let changed = f32_changed(builtins.display_corners.top_left, next.top_left)
            || f32_changed(builtins.display_corners.top_right, next.top_right)
            || f32_changed(builtins.display_corners.bottom_right, next.bottom_right)
            || f32_changed(builtins.display_corners.bottom_left, next.bottom_left)
            || builtins.display_corners.continuous != next.continuous;
        builtins.display_corners = next;
        Some(changed)
    }
}

impl TraitKey for BrowserViewportAlignment {
    type Value = BrowserViewportAlignment;

    #[inline]
    fn default_value() -> BrowserViewportAlignment {
        BrowserViewportAlignment::NONE
    }

    const BUILTIN_SLOT: Option<BuiltinTraitSlot> =
        Some(BuiltinTraitSlot::BrowserViewportAlignment);

    #[inline]
    fn read_builtin(builtins: &BuiltinTraits) -> Option<BrowserViewportAlignment> {
        Some(builtins.browser_viewport_alignment)
    }

    #[inline]
    fn write_builtin(
        builtins: &mut BuiltinTraits,
        value: &BrowserViewportAlignment,
    ) -> Option<bool> {
        let next = value.sanitized();
        let changed = browser_alignment_changed(&builtins.browser_viewport_alignment, &next);
        builtins.browser_viewport_alignment = next;
        Some(changed)
    }
}
