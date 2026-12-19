//! Single-source cross-host particle emitter policy constants (`PARTICLES_POLICY`).
//!
//! `nv codegen abi` renders these integer constants into every host leaf (`C`, `Swift`, `Java`,
//! `Dart`) so all platforms share identical flag masks, pool bounds, and scaled defaults
//! (`[INV:host-policy-single-source]`).

use nativeview_abi::policy::{PolicyConsumer, PolicyHome, PolicyLang};

nativeview_abi::nv_policy! {
    /// Cross-host flags, pool capacity bounds, and scaled defaults for `nv.particles`.
    pub policy PARTICLES_POLICY = "particles" in PolicyHome::Module("particles"), consumers [
        PolicyConsumer {
            lang: PolicyLang::C,
            path: "packages/modules/particles/cxx/include/nv/particles/",
        },
        PolicyConsumer {
            lang: PolicyLang::Swift,
            path: "packages/modules/particles/apple/Sources/NativeViewParticlesApple/",
        },
        PolicyConsumer {
            lang: PolicyLang::Java,
            path: "packages/modules/particles/android/src/main/java/",
        },
        PolicyConsumer {
            lang: PolicyLang::Dart,
            path: "packages/modules/particles/dart/lib/",
        },
    ];
    /// Flag bit enabling gentle stationary sparkle fade for reduced motion.
    pub const PARTICLES_FLAG_REDUCED_MOTION: u32 = 1 << 0;
    /// Flag bit pausing simulation advancement while preserving active particles.
    pub const PARTICLES_FLAG_PAUSED: u32 = 1 << 1;
    /// Flag bit clipping rendered particles to the emitter node's bounds.
    pub const PARTICLES_FLAG_CLIP_TO_BOUNDS: u32 = 1 << 2;
    /// Hard maximum number of simultaneous live particles per emitter pool.
    pub const PARTICLES_MAX_POOL_CAPACITY: usize = 512;
    /// Maximum number of inline RGBA palette colors per emitter row.
    pub const PARTICLES_MAX_PALETTE_COLORS: usize = 6;
    /// Default particle count emitted per one-shot burst.
    pub const PARTICLES_DEFAULT_COUNT: u32 = 64;
    /// Default base particle lifetime in milliseconds.
    pub const PARTICLES_DEFAULT_LIFETIME_MS: u32 = 1600;
    /// Default continuous stream emission rate in particles per second.
    pub const PARTICLES_DEFAULT_BIRTH_RATE: u32 = 24;
    /// Default initial launch speed in logical pixels per second.
    pub const PARTICLES_DEFAULT_VELOCITY_PX: u32 = 340;
    /// Default emission cone full spread in degrees.
    pub const PARTICLES_DEFAULT_SPREAD_DEG: u32 = 70;
    /// Default downward gravity acceleration in logical pixels per second squared.
    pub const PARTICLES_DEFAULT_GRAVITY_PX: u32 = 420;
    /// Default exponential velocity damping factor × 100 (`1.20 / s`).
    pub const PARTICLES_DEFAULT_DRAG_PCT: u32 = 120;
    /// Default angular spin and 3D confetti tumble speed in degrees per second.
    pub const PARTICLES_DEFAULT_SPIN_DEG: u32 = 240;
    /// Default base particle scale multiplier × 100 (`1.00`).
    pub const PARTICLES_DEFAULT_SCALE_PCT: u32 = 100;
    /// Canonical base particle radius/extent in logical pixels at `scale = 1.0`.
    pub const PARTICLES_BASE_SIZE_PX: u32 = 10;
    /// Maximum per-frame simulation time step in milliseconds for numerical stability.
    pub const PARTICLES_MAX_DT_MS: u32 = 50;
    /// Maximum particle count per burst under reduced-motion sparkle mode.
    pub const PARTICLES_REDUCED_MOTION_MAX_COUNT: u32 = 24;
}

// Keep `PolicyConsumer` and `PolicyLang` referenced until host leaf consumers are added in
// subsequent slices.
#[allow(dead_code)]
const _: Option<(PolicyConsumer, PolicyLang)> = None;
