//! Single-source cross-host Lottie policy & flat binary format constants.
//!
//! `nv codegen abi` renders each policy family only for the host languages that consume it so
//! every consumer reads every generated symbol (`[INV:host-policy-single-source]`).

use nativeview_abi::policy::{PolicyConsumer, PolicyHome, PolicyLang};

/// Maximum bytes accepted when parsing a Lottie JSON document (`4 MiB`; Rust parser only).
pub const LOTTIE_MAX_JSON_BYTES: usize = 4 * 1024 * 1024;
/// Default fallback frame rate when omitted in JSON (`60` fps; Rust parser only).
pub const LOTTIE_DEFAULT_FPS: u32 = 60;
/// Maximum total expanded layer visits per frame (including precomps and matte chains).
pub const LOTTIE_MAX_EXPANDED_LAYERS: usize = 16_384;

nativeview_abi::nv_policy! {
    /// Cross-host flags for `nv.lottie` rows (all host languages).
    pub policy LOTTIE_POLICY = "lottie" in PolicyHome::Module("lottie"), consumers [
        PolicyConsumer {
            lang: PolicyLang::C,
            path: "packages/modules/lottie/cxx/include/nv/lottie/",
        },
        PolicyConsumer {
            lang: PolicyLang::Swift,
            path: "packages/modules/lottie/apple/Sources/NativeViewLottieApple/",
        },
        PolicyConsumer {
            lang: PolicyLang::Java,
            path: "packages/modules/lottie/android/src/main/java/",
        },
        PolicyConsumer {
            lang: PolicyLang::Dart,
            path: "packages/modules/lottie/dart/lib/",
        },
        PolicyConsumer {
            lang: PolicyLang::TypeScript,
            path: "packages/modules/lottie/js/",
        },
    ];
    /// Flag bit on `Lottie::lottie_flags` forcing static `reduced_motion_frame` poster rendering.
    pub const LOTTIE_FLAG_REDUCED_MOTION: u32 = 1 << 0;
    /// Flag bit on `Lottie::lottie_flags` mirroring geometry horizontally under RTL layout.
    pub const LOTTIE_FLAG_MIRROR_DIRECTIONAL: u32 = 1 << 1;
    /// Flag bit on `Lottie::lottie_flags` binding `"color.primary"` to resolved `Typography::color`
    /// when `tint` is unset and `"color.primary"` is not overridden in `slots`.
    pub const LOTTIE_FLAG_INHERIT_TEXT_COLOR: u32 = 1 << 2;
}

nativeview_abi::nv_policy! {
    /// Flat `nv.res.lottie` (`NVLT` v2) & `nv.res.lottie_slots` (`NVLS` v1) binary format layout
    /// and evaluator bounds shared across C++, Android Java, Dart, and TypeScript (Apple evaluates
    /// through C++ `NativeViewLottieAppleCore`).
    pub policy LOTTIE_FORMAT_POLICY = "lottie-format" in PolicyHome::Module("lottie"), consumers [
        PolicyConsumer {
            lang: PolicyLang::C,
            path: "packages/modules/lottie/cxx/include/nv/lottie/",
        },
        PolicyConsumer {
            lang: PolicyLang::Java,
            path: "packages/modules/lottie/android/src/main/java/",
        },
        PolicyConsumer {
            lang: PolicyLang::Dart,
            path: "packages/modules/lottie/dart/lib/",
        },
        PolicyConsumer {
            lang: PolicyLang::TypeScript,
            path: "packages/modules/lottie/js/",
        },
    ];
    /// Magic word (`"NVLT"` in big-endian ASCII) at header word 0 of `nv.res.lottie`.
    pub const LOTTIE_ASSET_MAGIC: u32 = 0x4E56_4C54;
    /// Current binary format version at header word 1 of `nv.res.lottie`.
    pub const LOTTIE_ASSET_VERSION: u32 = 2;
    /// Header word count (`20` u32 words).
    pub const LOTTIE_HEADER_WORDS: usize = 20;
    /// Stride in u32 words per composition record `[first_layer, layer_count]`.
    pub const LOTTIE_COMP_WORDS: usize = 2;
    /// Stride in u32 words per layer record.
    pub const LOTTIE_LAYER_WORDS: usize = 18;
    /// Stride in u32 words per flat shape record.
    pub const LOTTIE_SHAPE_WORDS: usize = 12;
    /// Stride in u32 words per numeric animation track record `[dims, first, kf_count, slot_index]`.
    pub const LOTTIE_TRACK_WORDS: usize = 4;
    /// Stride in u32 words per numeric keyframe record.
    pub const LOTTIE_KEYFRAME_WORDS: usize = 8;
    /// Stride in u32 words per bezier path keyframe record.
    pub const LOTTIE_PATH_KF_WORDS: usize = 8;
    /// Stride in u32 words per named marker record `[key_lo, key_hi, time_bits, duration_bits]`.
    pub const LOTTIE_MARKER_WORDS: usize = 4;
    /// Stride in u32 words per Lottie 2.0 slot record `[key_lo, key_hi, kind, default_track]`.
    pub const LOTTIE_SLOT_WORDS: usize = 4;
    /// Stride in u32 words per gradient record `[stop_count, first_off, kf_count, flags]`.
    pub const LOTTIE_GRADIENT_WORDS: usize = 4;
    /// Stride in u32 words per stroke dash record `[dash_kind, track_index]`.
    pub const LOTTIE_DASH_WORDS: usize = 2;
    /// Sentinel value indicating no parent layer or unused track/slot/matte index.
    pub const LOTTIE_NONE_INDEX: u32 = 0x7FFF_FFFF;
    /// Slot kind: 1D scalar value.
    pub const LOTTIE_SLOT_SCALAR: u32 = 0;
    /// Slot kind: 2D vector value.
    pub const LOTTIE_SLOT_VEC2: u32 = 1;
    /// Slot kind: normalized RGBA color value `[r, g, b, a]` in `0.0..=1.0`.
    pub const LOTTIE_SLOT_COLOR: u32 = 2;
    /// Slot kind: 4D vector value.
    pub const LOTTIE_SLOT_VEC4: u32 = 3;
    /// Dash entry kind: painted dash segment (`"n": "d"`).
    pub const LOTTIE_DASH_LENGTH: u32 = 0;
    /// Dash entry kind: unpainted gap segment (`"n": "g"`).
    pub const LOTTIE_DASH_GAP: u32 = 1;
    /// Gradient kind: linear gradient (`"t": 1`).
    pub const LOTTIE_GRADIENT_LINEAR: u32 = 1;
    /// Gradient kind: radial gradient (`"t": 2`).
    pub const LOTTIE_GRADIENT_RADIAL: u32 = 2;
    /// Layer kind: Null (transform container only).
    pub const LOTTIE_LAYER_NULL: u32 = 0;
    /// Layer kind: Solid color rectangle (`solid_w x solid_h`).
    pub const LOTTIE_LAYER_SOLID: u32 = 1;
    /// Layer kind: Vector shape layer.
    pub const LOTTIE_LAYER_SHAPE: u32 = 2;
    /// Layer kind: Precomposition reference (`comp_index`).
    pub const LOTTIE_LAYER_PRECOMP: u32 = 3;
    /// Layer flag bit 0: hidden (`hd == true`).
    pub const LOTTIE_LAYER_FLAG_HIDDEN: u32 = 1 << 0;
    /// Layer flag bit 1: track matte source (`td == 1`, not painted standalone).
    pub const LOTTIE_LAYER_FLAG_MATTE_SOURCE: u32 = 1 << 1;
    /// Track matte mode: none.
    pub const LOTTIE_MATTE_NONE: u32 = 0;
    /// Track matte mode: alpha matte (`tt == 1`, `DstIn`).
    pub const LOTTIE_MATTE_ALPHA: u32 = 1;
    /// Track matte mode: alpha inverted matte (`tt == 2`, `DstOut`).
    pub const LOTTIE_MATTE_ALPHA_INVERTED: u32 = 2;
    /// Track matte mode: luma matte (`tt == 3`).
    pub const LOTTIE_MATTE_LUMA: u32 = 3;
    /// Track matte mode: luma inverted matte (`tt == 4`).
    pub const LOTTIE_MATTE_LUMA_INVERTED: u32 = 4;
    /// Shape kind: Group start (`aux0 = child_count`, `t0..t4` = transform).
    pub const LOTTIE_SHAPE_GROUP_START: u32 = 0;
    /// Shape kind: Bezier path (`aux0 = first_path_kf`, `aux1 = path_kf_count`).
    pub const LOTTIE_SHAPE_PATH: u32 = 1;
    /// Shape kind: Rounded rectangle (`t0 = pos`, `t1 = size`, `t2 = radius`).
    pub const LOTTIE_SHAPE_RECT: u32 = 2;
    /// Shape kind: Ellipse (`t0 = pos`, `t1 = size`).
    pub const LOTTIE_SHAPE_ELLIPSE: u32 = 3;
    /// Shape kind: Polystar (`t0..t6`, `aux2 = 1 star | 2 polygon`).
    pub const LOTTIE_SHAPE_POLYSTAR: u32 = 4;
    /// Shape kind: Solid fill (`t0 = color`, `t1 = opacity`, `aux2 = fill_rule`).
    pub const LOTTIE_SHAPE_FILL: u32 = 5;
    /// Shape kind: Solid stroke (`t0 = color`, `t1 = opacity`, `t2 = width`, `t3 = dash_offset`,
    /// `aux0 = first_dash`, `aux1 = dash_count`, `aux2 = style`).
    pub const LOTTIE_SHAPE_STROKE: u32 = 6;
    /// Shape kind: Trim paths (`t0 = start`, `t1 = end`, `t2 = offset`, `aux2 = mode`).
    pub const LOTTIE_SHAPE_TRIM: u32 = 7;
    /// Shape kind: Group end sentinel matching `LOTTIE_SHAPE_GROUP_START`.
    pub const LOTTIE_SHAPE_GROUP_END: u32 = 8;
    /// Shape kind: Gradient fill (`t0 = start`, `t1 = end`, `t2 = opacity`, `t3 = hl_len`,
    /// `t4 = hl_angle`, `aux0 = gradient_index`, `aux1 = grad_type`, `aux2 = fill_rule`).
    pub const LOTTIE_SHAPE_GRADIENT_FILL: u32 = 9;
    /// Shape kind: Gradient stroke (`t0 = start`, `t1 = end`, `t2 = opacity`, `t3 = width`,
    /// `t4 = dash_offset`, `t5 = hl_len`, `t6 = hl_angle`, `aux0 = gradient_index`,
    /// `aux1 = first_dash`, `aux2 = style`, `flags` bit 1 = radial, bits `8..16` = `dash_count`).
    pub const LOTTIE_SHAPE_GRADIENT_STROKE: u32 = 10;
    /// Maximum precomposition nesting depth during validation and evaluation.
    pub const LOTTIE_MAX_PRECOMP_DEPTH: usize = 8;
    /// Maximum shape group nesting depth during validation and evaluation.
    pub const LOTTIE_MAX_GROUP_DEPTH: usize = 32;
    /// Maximum parent-chain depth resolved for layer transforms.
    pub const LOTTIE_MAX_PARENT_DEPTH: usize = 32;
    /// Maximum layers permitted in a single validated `LottieAsset`.
    pub const LOTTIE_MAX_LAYERS: usize = 1024;
    /// Maximum flat shape records permitted in a single validated `LottieAsset`.
    pub const LOTTIE_MAX_SHAPES: usize = 8192;
    /// Maximum named markers permitted in a single validated `LottieAsset`.
    pub const LOTTIE_MAX_MARKERS: usize = 256;
    /// Maximum property slots permitted in a single validated `LottieAsset`.
    pub const LOTTIE_MAX_SLOTS: usize = 256;
    /// Maximum gradients permitted in a single validated `LottieAsset`.
    pub const LOTTIE_MAX_GRADIENTS: usize = 512;
    /// Maximum color/alpha stops permitted in a single gradient.
    pub const LOTTIE_MAX_GRADIENT_STOPS: usize = 32;
    /// Maximum stroke dash items permitted across a single validated `LottieAsset`.
    pub const LOTTIE_MAX_DASHES: usize = 2048;
    /// Maximum stroke dash items permitted on a single stroke shape.
    pub const LOTTIE_MAX_DASH_ITEMS: usize = 16;
    /// Maximum nested track matte depth during validation and evaluation.
    pub const LOTTIE_MAX_MATTE_DEPTH: usize = 8;
    /// Maximum per-frame playback delta in milliseconds (clamped for stability after stalls).
    pub const LOTTIE_MAX_DT_MS: u32 = 100;
    /// Magic word (`"NVLS"` in big-endian ASCII) at header word 0 of `nv.res.lottie_slots`.
    pub const LOTTIE_SLOTS_MAGIC: u32 = 0x4E56_4C53;
    /// Current binary format version at header word 1 of `nv.res.lottie_slots`.
    pub const LOTTIE_SLOTS_VERSION: u32 = 1;
    /// Header word count (`4` u32 words) of `nv.res.lottie_slots`.
    pub const LOTTIE_SLOTS_HEADER_WORDS: usize = 4;
    /// Entry word count (`7` u32 words) per slot override `[key_lo, key_hi, kind, v0..v3]`.
    pub const LOTTIE_SLOTS_ENTRY_WORDS: usize = 7;
    /// Maximum slot overrides permitted in a single `LottieSlotOverrides` resource.
    pub const LOTTIE_MAX_SLOT_OVERRIDES: usize = 64;
}
