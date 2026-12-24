//! Single-source cross-host Lottie policy & flat binary format constants.
//!
//! `nv codegen abi` renders each policy family only for the host languages that consume it so
//! every consumer reads every generated symbol (`[INV:host-policy-single-source]`).

use nativeview_abi::policy::{PolicyConsumer, PolicyHome, PolicyLang};

/// Maximum bytes accepted when parsing a Lottie JSON document (`4 MiB`; Rust parser only).
pub const LOTTIE_MAX_JSON_BYTES: usize = 4 * 1024 * 1024;
/// Default fallback frame rate when omitted in JSON (`60` fps; Rust parser only).
pub const LOTTIE_DEFAULT_FPS: u32 = 60;

nativeview_abi::nv_policy! {
    /// Cross-host flags for `nv.lottie` rows (all 4 host languages).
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
}

nativeview_abi::nv_policy! {
    /// Flat `nv.res.lottie` binary format layout and evaluator bounds shared across C++, Android
    /// Java, Dart, and TypeScript (Apple evaluates through C++ `NativeViewLottieAppleCore`).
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
    pub const LOTTIE_ASSET_VERSION: u32 = 1;
    /// Header word count (`16` u32 words).
    pub const LOTTIE_HEADER_WORDS: usize = 16;
    /// Stride in u32 words per composition record `[first_layer, layer_count]`.
    pub const LOTTIE_COMP_WORDS: usize = 2;
    /// Stride in u32 words per layer record.
    pub const LOTTIE_LAYER_WORDS: usize = 18;
    /// Stride in u32 words per flat shape record.
    pub const LOTTIE_SHAPE_WORDS: usize = 12;
    /// Stride in u32 words per numeric animation track record.
    pub const LOTTIE_TRACK_WORDS: usize = 4;
    /// Stride in u32 words per numeric keyframe record.
    pub const LOTTIE_KEYFRAME_WORDS: usize = 8;
    /// Stride in u32 words per bezier path keyframe record.
    pub const LOTTIE_PATH_KF_WORDS: usize = 8;
    /// Sentinel value indicating no parent layer or unused track slot (fits signed 32-bit int).
    pub const LOTTIE_NONE_INDEX: u32 = 0x7FFF_FFFF;
    /// Layer kind: Null (transform container only).
    pub const LOTTIE_LAYER_NULL: u32 = 0;
    /// Layer kind: Solid color rectangle (`solid_w x solid_h`).
    pub const LOTTIE_LAYER_SOLID: u32 = 1;
    /// Layer kind: Vector shape layer.
    pub const LOTTIE_LAYER_SHAPE: u32 = 2;
    /// Layer kind: Precomposition reference (`comp_index`).
    pub const LOTTIE_LAYER_PRECOMP: u32 = 3;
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
    /// Shape kind: Solid stroke (`t0 = color`, `t1 = opacity`, `t2 = width`, `aux2 = style`).
    pub const LOTTIE_SHAPE_STROKE: u32 = 6;
    /// Shape kind: Trim paths (`t0 = start`, `t1 = end`, `t2 = offset`, `aux2 = mode`).
    pub const LOTTIE_SHAPE_TRIM: u32 = 7;
    /// Shape kind: Group end sentinel matching `LOTTIE_SHAPE_GROUP_START`.
    pub const LOTTIE_SHAPE_GROUP_END: u32 = 8;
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
    /// Maximum per-frame playback delta in milliseconds (clamped for stability after stalls).
    pub const LOTTIE_MAX_DT_MS: u32 = 100;
}
