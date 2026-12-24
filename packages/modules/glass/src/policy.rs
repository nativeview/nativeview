//! Single-source cross-host Liquid Glass optical policy constants.
//!
//! `nv codegen abi` renders each policy family only for the host languages that consume it so
//! every consumer reads every generated symbol (`[INV:host-policy-single-source]`).

use nativeview_abi::policy::{PolicyConsumer, PolicyHome, PolicyLang};

/// Maximum nearby sibling glass shapes merged in a single smooth-union shader pass (Rust Skia).
pub const GLASS_MAX_MERGED_SIBLINGS: usize = 8;

nativeview_abi::nv_policy! {
    /// Cross-host flags and merge-group spacing bounds for `nv.glass` (all 4 host languages).
    pub policy GLASS_POLICY = "glass" in PolicyHome::Module("glass"), consumers [
        PolicyConsumer {
            lang: PolicyLang::C,
            path: "packages/modules/glass/cxx/include/nv/glass/",
        },
        PolicyConsumer {
            lang: PolicyLang::Swift,
            path: "packages/modules/glass/apple/Sources/NativeViewGlassApple/",
        },
        PolicyConsumer {
            lang: PolicyLang::Java,
            path: "packages/modules/glass/android/src/main/java/",
        },
        PolicyConsumer {
            lang: PolicyLang::Dart,
            path: "packages/modules/glass/dart/lib/",
        },
        PolicyConsumer {
            lang: PolicyLang::TypeScript,
            path: "packages/modules/glass/js/",
        },
    ];
    /// Flag bit enabling interactive optical shimmer and press response.
    pub const GLASS_FLAG_INTERACTIVE: u32 = 1 << 0;
    /// Flag bit forcing G2 continuous superellipse corner curvature.
    pub const GLASS_FLAG_CONTINUOUS_CORNERS: u32 = 1 << 1;
    /// Default merge proximity spacing in logical pixels.
    pub const GLASS_DEFAULT_MERGE_SPACING_PX: u32 = 24;
    /// Maximum clamped merge proximity spacing in logical pixels.
    pub const GLASS_MAX_MERGE_SPACING_PX: u32 = 128;
}

nativeview_abi::nv_policy! {
    /// Scaled optical defaults (`× 100`) and displacement cap for shader-backed `nv.glass` hosts
    /// (C++, Android Java, Dart; Apple delegates optics to native `UIGlassEffect` / `NSGlassEffectView`).
    pub policy GLASS_OPTICS_POLICY = "glass-optics" in PolicyHome::Module("glass"), consumers [
        PolicyConsumer {
            lang: PolicyLang::C,
            path: "packages/modules/glass/cxx/include/nv/glass/",
        },
        PolicyConsumer {
            lang: PolicyLang::Java,
            path: "packages/modules/glass/android/src/main/java/",
        },
        PolicyConsumer {
            lang: PolicyLang::Dart,
            path: "packages/modules/glass/dart/lib/",
        },
        PolicyConsumer {
            lang: PolicyLang::TypeScript,
            path: "packages/modules/glass/js/",
        },
    ];
    /// Maximum lens UV displacement at `refraction = 1.0` in logical pixels (`24 px`).
    pub const GLASS_MAX_DISPLACEMENT_PX: u32 = 24;
    /// Default Gaussian blur sigma (logical px) for `GlassVariant::Regular`.
    pub const GLASS_REGULAR_BLUR_PX: u32 = 12;
    /// Default Gaussian blur sigma (logical px) for `GlassVariant::Clear`.
    pub const GLASS_CLEAR_BLUR_PX: u32 = 4;
    /// Default Gaussian blur sigma (logical px) for `GlassVariant::Tinted`.
    pub const GLASS_TINTED_BLUR_PX: u32 = 16;
    /// Default saturation multiplier × 100 for `GlassVariant::Regular` (`1.45`).
    pub const GLASS_REGULAR_SATURATION_PCT: u32 = 145;
    /// Default saturation multiplier × 100 for `GlassVariant::Clear` (`1.25`).
    pub const GLASS_CLEAR_SATURATION_PCT: u32 = 125;
    /// Default saturation multiplier × 100 for `GlassVariant::Tinted` (`1.60`).
    pub const GLASS_TINTED_SATURATION_PCT: u32 = 160;
    /// Default refraction strength × 100 for `GlassVariant::Regular` (`0.70`).
    pub const GLASS_REGULAR_REFRACTION_PCT: u32 = 70;
    /// Default refraction strength × 100 for `GlassVariant::Clear` (`0.85`).
    pub const GLASS_CLEAR_REFRACTION_PCT: u32 = 85;
    /// Default refraction strength × 100 for `GlassVariant::Tinted` (`0.55`).
    pub const GLASS_TINTED_REFRACTION_PCT: u32 = 55;
    /// Default specular rim intensity × 100 for `GlassVariant::Regular` (`0.85`).
    pub const GLASS_REGULAR_SPECULAR_PCT: u32 = 85;
    /// Default specular rim intensity × 100 for `GlassVariant::Clear` (`0.90`).
    pub const GLASS_CLEAR_SPECULAR_PCT: u32 = 90;
    /// Default specular rim intensity × 100 for `GlassVariant::Tinted` (`0.75`).
    pub const GLASS_TINTED_SPECULAR_PCT: u32 = 75;
}

nativeview_abi::nv_policy! {
    /// SDF lens bevel geometry constant shared with the C++ displacement bitmap generator.
    pub policy GLASS_LENS_POLICY = "glass-lens" in PolicyHome::Module("glass"), consumers [
        PolicyConsumer {
            lang: PolicyLang::C,
            path: "packages/modules/glass/cxx/include/nv/glass/",
        },
    ];
    /// Optical lens bevel thickness in logical pixels (`18 px`).
    pub const GLASS_LENS_BEVEL_HEIGHT_PX: u32 = 18;
}

nativeview_abi::nv_policy! {
    /// Direct2D displacement normal map side length shared with the Windows `nv.glass` leaf.
    pub policy GLASS_DISPLACEMENT_POLICY = "glass-displacement" in PolicyHome::Module("glass"), consumers [
        PolicyConsumer {
            lang: PolicyLang::C,
            path: "packages/modules/glass/windows/",
        },
    ];
    /// Displacement normal map side length in pixels (`64 px`) for Web SVG / Direct2D maps.
    pub const GLASS_DISPLACEMENT_MAP_DIM: u32 = 64;
}
