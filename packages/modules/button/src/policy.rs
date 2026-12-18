//! Single-source cross-host default button geometry and variant color palette (`BUTTON_POLICY`).
//!
//! Colors are packed engine `Rgba` words (`r | g << 8 | b << 16 | a << 24`), stored in `u64`
//! tables so every target language (`C`, `Swift`, `Java`, `Kotlin`, `Dart`, `TypeScript`) holds
//! every color word losslessly via `nv codegen abi` (`[INV:host-policy-single-source]`).

use nativeview_abi::policy::{PolicyConsumer, PolicyHome, PolicyLang};
use nativeview_store::Rgba;

use crate::{ButtonSize, ButtonVariant};

nativeview_abi::nv_policy! {
    /// Default geometry (indexed by `ButtonSize`: Sm, Md, Lg) and variant RGBA colors (indexed by
    /// `ButtonVariant`: Primary, Secondary, Ghost, Destructive, Outline) for `nv.button`.
    pub policy BUTTON_POLICY = "button" in PolicyHome::Module("button"), consumers [
        PolicyConsumer {
            lang: PolicyLang::C,
            path: "packages/modules/button/cxx/include/nv/button/",
        },
        PolicyConsumer {
            lang: PolicyLang::Swift,
            path: "packages/modules/button/apple/Sources/NativeViewButtonApple/",
        },
        PolicyConsumer {
            lang: PolicyLang::Java,
            path: "packages/modules/button/android/src/main/java/",
        },
        PolicyConsumer {
            lang: PolicyLang::Dart,
            path: "packages/modules/button/dart/lib/",
        },
    ];
    /// Default control heights in logical px (`[Sm, Md, Lg]`).
    pub const BUTTON_HEIGHT_PX: [u16; 3] = [30, 38, 46];
    /// Default horizontal padding in logical px (`[Sm, Md, Lg]`).
    pub const BUTTON_HPAD_PX: [u16; 3] = [10, 16, 20];
    /// Default vertical padding in logical px (`[Sm, Md, Lg]`).
    pub const BUTTON_VPAD_PX: [u16; 3] = [6, 8, 12];
    /// Default label font sizes in logical px (`[Sm, Md, Lg]`).
    pub const BUTTON_FONT_SIZE_PX: [u16; 3] = [13, 14, 16];
    /// Default corner radius in logical px.
    pub const BUTTON_RADIUS_PX: u16 = 8;
    /// Default stroke width for bordered variants (`Secondary`, `Outline`) in logical px.
    pub const BUTTON_BORDER_PX: u16 = 1;
    /// Default background fill RGBA words (`[Primary, Secondary, Ghost, Destructive, Outline, Glass]`).
    pub const BUTTON_VARIANT_FILL_RGBA: [u64; 6] = [
        0xFFEB_6325, // Primary: #2563EB
        0xFFF0_E8E2, // Secondary: #E2E8F0
        0x0000_0000, // Ghost: transparent
        0xFF26_26DC, // Destructive: #DC2626
        0x0000_0000, // Outline: transparent
        0x48FF_FFFF, // Glass: rgba(255, 255, 255, 72)
    ];
    /// Default foreground label RGBA words (`[Primary, Secondary, Ghost, Destructive, Outline, Glass]`).
    pub const BUTTON_VARIANT_FG_RGBA: [u64; 6] = [
        0xFFFF_FFFF, // Primary: #FFFFFF
        0xFF2A_170F, // Secondary: #0F172A
        0xFF2A_170F, // Ghost: #0F172A
        0xFFFF_FFFF, // Destructive: #FFFFFF
        0xFF2A_170F, // Outline: #0F172A
        0xFF2A_170F, // Glass: #0F172A
    ];
    /// Default border stroke RGBA words (`[Primary, Secondary, Ghost, Destructive, Outline, Glass]`).
    pub const BUTTON_VARIANT_BORDER_RGBA: [u64; 6] = [
        0x0000_0000, // Primary: none
        0xFFE1_D5CB, // Secondary: #CBD5E1
        0x0000_0000, // Ghost: none
        0x0000_0000, // Destructive: none
        0xFFE1_D5CB, // Outline: #CBD5E1
        0x82FF_FFFF, // Glass: rgba(255, 255, 255, 130)
    ];
    /// Dark-scheme background fill RGBA words (`[Primary, Secondary, Ghost, Destructive, Outline, Glass]`).
    pub const BUTTON_VARIANT_FILL_DARK_RGBA: [u64; 6] = [
        0xFFEB_6325, // Primary: #2563EB
        0xFF42_3127, // Secondary: #273142
        0x0000_0000, // Ghost: transparent
        0xFF26_26DC, // Destructive: #DC2626
        0x0000_0000, // Outline: transparent
        0x2AFF_FFFF, // Glass: rgba(255, 255, 255, 42)
    ];
    /// Dark-scheme foreground label RGBA words (`[Primary, Secondary, Ghost, Destructive, Outline, Glass]`).
    pub const BUTTON_VARIANT_FG_DARK_RGBA: [u64; 6] = [
        0xFFFF_FFFF, // Primary: #FFFFFF
        0xFFF9_F5F1, // Secondary: #F1F5F9
        0xFFF9_F5F1, // Ghost: #F1F5F9
        0xFFFF_FFFF, // Destructive: #FFFFFF
        0xFFF9_F5F1, // Outline: #F1F5F9
        0xFFF9_F5F1, // Glass: #F1F5F9
    ];
    /// Dark-scheme border stroke RGBA words (`[Primary, Secondary, Ghost, Destructive, Outline, Glass]`).
    pub const BUTTON_VARIANT_BORDER_DARK_RGBA: [u64; 6] = [
        0x0000_0000, // Primary: none
        0xFF58_443A, // Secondary: #3A4458
        0x0000_0000, // Ghost: none
        0x0000_0000, // Destructive: none
        0xFF69_5547, // Outline: #475569
        0x54FF_FFFF, // Glass: rgba(255, 255, 255, 84)
    ];
}

const _: () = {
    assert!(BUTTON_VARIANT_FILL_RGBA[0] == Rgba::rgb(0x25, 0x63, 0xEB).to_word() as u64);
    assert!(BUTTON_VARIANT_FILL_RGBA[1] == Rgba::rgb(0xE2, 0xE8, 0xF0).to_word() as u64);
    assert!(BUTTON_VARIANT_FILL_RGBA[2] == Rgba::TRANSPARENT.to_word() as u64);
    assert!(BUTTON_VARIANT_FILL_RGBA[3] == Rgba::rgb(0xDC, 0x26, 0x26).to_word() as u64);
    assert!(BUTTON_VARIANT_FILL_RGBA[4] == Rgba::TRANSPARENT.to_word() as u64);
    assert!(BUTTON_VARIANT_FILL_RGBA[5] == Rgba::new(255, 255, 255, 72).to_word() as u64);

    assert!(BUTTON_VARIANT_FG_RGBA[0] == Rgba::WHITE.to_word() as u64);
    assert!(BUTTON_VARIANT_FG_RGBA[1] == Rgba::rgb(0x0F, 0x17, 0x2A).to_word() as u64);
    assert!(BUTTON_VARIANT_FG_RGBA[2] == Rgba::rgb(0x0F, 0x17, 0x2A).to_word() as u64);
    assert!(BUTTON_VARIANT_FG_RGBA[3] == Rgba::WHITE.to_word() as u64);
    assert!(BUTTON_VARIANT_FG_RGBA[4] == Rgba::rgb(0x0F, 0x17, 0x2A).to_word() as u64);

    assert!(BUTTON_VARIANT_BORDER_RGBA[0] == Rgba::TRANSPARENT.to_word() as u64);
    assert!(BUTTON_VARIANT_BORDER_RGBA[1] == Rgba::rgb(0xCB, 0xD5, 0xE1).to_word() as u64);
    assert!(BUTTON_VARIANT_BORDER_RGBA[2] == Rgba::TRANSPARENT.to_word() as u64);
    assert!(BUTTON_VARIANT_BORDER_RGBA[3] == Rgba::TRANSPARENT.to_word() as u64);
    assert!(BUTTON_VARIANT_BORDER_RGBA[4] == Rgba::rgb(0xCB, 0xD5, 0xE1).to_word() as u64);

    assert!(BUTTON_VARIANT_FILL_DARK_RGBA[1] == Rgba::rgb(0x27, 0x31, 0x42).to_word() as u64);
    assert!(BUTTON_VARIANT_FG_DARK_RGBA[1] == Rgba::rgb(0xF1, 0xF5, 0xF9).to_word() as u64);
    assert!(BUTTON_VARIANT_BORDER_DARK_RGBA[1] == Rgba::rgb(0x3A, 0x44, 0x58).to_word() as u64);
    assert!(BUTTON_VARIANT_BORDER_DARK_RGBA[4] == Rgba::rgb(0x47, 0x55, 0x69).to_word() as u64);
    assert!(BUTTON_VARIANT_BORDER_DARK_RGBA[5] == Rgba::new(255, 255, 255, 84).to_word() as u64);
};

/// Default logical height in px for `size`.
#[inline]
pub const fn button_height(size: ButtonSize) -> f32 {
    BUTTON_HEIGHT_PX[size as usize] as f32
}

/// Default logical horizontal padding in px for `size`.
#[inline]
pub const fn button_padding_x(size: ButtonSize) -> f32 {
    BUTTON_HPAD_PX[size as usize] as f32
}

/// Default logical vertical padding in px for `size`.
#[inline]
pub const fn button_padding_y(size: ButtonSize) -> f32 {
    BUTTON_VPAD_PX[size as usize] as f32
}

/// Default logical font size in px for `size`.
#[inline]
pub const fn button_font_size(size: ButtonSize) -> f32 {
    BUTTON_FONT_SIZE_PX[size as usize] as f32
}

/// Default logical corner radius in px.
#[inline]
pub const fn button_corner_radius() -> f32 {
    BUTTON_RADIUS_PX as f32
}

/// Default logical border width in px for bordered variants.
#[inline]
pub const fn button_border_width() -> f32 {
    BUTTON_BORDER_PX as f32
}

/// Default fill color for `variant` in the light (`dark = false`) or dark color scheme.
#[inline]
pub const fn button_variant_fill(variant: ButtonVariant, dark: bool) -> Rgba {
    let table = if dark { BUTTON_VARIANT_FILL_DARK_RGBA } else { BUTTON_VARIANT_FILL_RGBA };
    Rgba(table[variant as usize] as u32)
}

/// Default foreground label color for `variant` in the light or dark color scheme.
#[inline]
pub const fn button_variant_fg(variant: ButtonVariant, dark: bool) -> Rgba {
    let table = if dark { BUTTON_VARIANT_FG_DARK_RGBA } else { BUTTON_VARIANT_FG_RGBA };
    Rgba(table[variant as usize] as u32)
}

/// Default border color for `variant` in the light or dark color scheme (`Rgba::TRANSPARENT` for
/// borderless variants).
#[inline]
pub const fn button_variant_border(variant: ButtonVariant, dark: bool) -> Rgba {
    let table = if dark { BUTTON_VARIANT_BORDER_DARK_RGBA } else { BUTTON_VARIANT_BORDER_RGBA };
    Rgba(table[variant as usize] as u32)
}
