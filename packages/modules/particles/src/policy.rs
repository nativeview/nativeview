//! Single-source cross-host particle emitter policy constants (`PARTICLES_POLICY`).
//!
//! `nv codegen abi` renders these integer constants into every host leaf (`C`, `Swift`, `Java`,
//! `Dart`, `TypeScript`) so all platforms share identical flag masks, pool bounds, scaled defaults,
//! and preset palettes (`[INV:host-policy-single-source]`).

use nativeview_abi::policy::{PolicyConsumer, PolicyHome, PolicyLang};
use nativeview_store::Rgba;

nativeview_abi::nv_policy! {
    /// Cross-host flags, pool capacity bounds, scaled defaults, and preset palettes for `nv.particles`.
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
        PolicyConsumer {
            lang: PolicyLang::TypeScript,
            path: "packages/modules/particles/js/",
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
    /// Default confetti palette packed RGBA words (`r | g << 8 | b << 16 | a << 24`).
    pub const PARTICLES_CONFETTI_PALETTE_RGBA: [u64; 6] = [
        0xFF5E_3FF4, 0xFF24_BFFB, 0xFF81_B910, 0xFFF8_BD38, 0xFFF7_55A8, 0xFF16_73F9,
    ];
    /// Default sparkle palette packed RGBA words (`r | g << 8 | b << 16 | a << 24`).
    pub const PARTICLES_SPARKLE_PALETTE_RGBA: [u64; 6] = [
        0xFF8A_F0FE, 0xFFFF_FFFF, 0xFFFC_D37D, 0xFFFF_D5E9, 0xFF74_BAFD, 0xFFD0_F3A7,
    ];
    /// Default coin burst palette packed RGBA words (`r | g << 8 | b << 16 | a << 24`).
    pub const PARTICLES_COIN_PALETTE_RGBA: [u64; 6] = [
        0xFF15_CCFA, 0xFF0B_9EF5, 0xFF8A_F0FE, 0xFF06_77D9, 0xFF4D_D3FC, 0xFFCD_F7FF,
    ];
    /// Positive bias added to preset `gravity_px` entries so signed gravities fit in unsigned policy tables.
    pub const PARTICLES_PRESET_GRAVITY_BIAS_PX: u32 = 1000;
    /// Confetti preset tuple: `[count, birth_rate, lifetime_ms, velocity_px, spread_deg, gravity_biased, drag_pct, spin_deg, scale_pct, origin_y_pct]`.
    pub const PARTICLES_PRESET_CONFETTI: [u32; 10] = [72, 28, 1700, 380, 72, 1460, 135, 300, 105, 72];
    /// Sparkles preset tuple: `[count, birth_rate, lifetime_ms, velocity_px, spread_deg, gravity_biased, drag_pct, spin_deg, scale_pct, origin_y_pct]`.
    pub const PARTICLES_PRESET_SPARKLES: [u32; 10] = [48, 20, 1250, 110, 360, 975, 180, 140, 115, 50];
    /// Celebration burst preset tuple: `[count, birth_rate, lifetime_ms, velocity_px, spread_deg, gravity_biased, drag_pct, spin_deg, scale_pct, origin_y_pct]`.
    pub const PARTICLES_PRESET_CELEBRATION: [u32; 10] = [96, 36, 1600, 340, 360, 1300, 110, 260, 110, 48];
    /// Coin burst preset tuple: `[count, birth_rate, lifetime_ms, velocity_px, spread_deg, gravity_biased, drag_pct, spin_deg, scale_pct, origin_y_pct]`.
    pub const PARTICLES_PRESET_COIN: [u32; 10] = [40, 18, 1450, 420, 56, 1680, 65, 220, 115, 75];
}

const _: () = {
    assert!(PARTICLES_CONFETTI_PALETTE_RGBA[0] == Rgba::new(244, 63, 94, 255).to_word() as u64);
    assert!(PARTICLES_CONFETTI_PALETTE_RGBA[1] == Rgba::new(251, 191, 36, 255).to_word() as u64);
    assert!(PARTICLES_CONFETTI_PALETTE_RGBA[2] == Rgba::new(16, 185, 129, 255).to_word() as u64);
    assert!(PARTICLES_CONFETTI_PALETTE_RGBA[3] == Rgba::new(56, 189, 248, 255).to_word() as u64);
    assert!(PARTICLES_CONFETTI_PALETTE_RGBA[4] == Rgba::new(168, 85, 247, 255).to_word() as u64);
    assert!(PARTICLES_CONFETTI_PALETTE_RGBA[5] == Rgba::new(249, 115, 22, 255).to_word() as u64);
    assert!(PARTICLES_SPARKLE_PALETTE_RGBA[0] == Rgba::new(254, 240, 138, 255).to_word() as u64);
    assert!(PARTICLES_SPARKLE_PALETTE_RGBA[1] == Rgba::new(255, 255, 255, 255).to_word() as u64);
    assert!(PARTICLES_SPARKLE_PALETTE_RGBA[2] == Rgba::new(125, 211, 252, 255).to_word() as u64);
    assert!(PARTICLES_SPARKLE_PALETTE_RGBA[3] == Rgba::new(233, 213, 255, 255).to_word() as u64);
    assert!(PARTICLES_SPARKLE_PALETTE_RGBA[4] == Rgba::new(253, 186, 116, 255).to_word() as u64);
    assert!(PARTICLES_SPARKLE_PALETTE_RGBA[5] == Rgba::new(167, 243, 208, 255).to_word() as u64);
    assert!(PARTICLES_COIN_PALETTE_RGBA[0] == Rgba::new(250, 204, 21, 255).to_word() as u64);
    assert!(PARTICLES_COIN_PALETTE_RGBA[1] == Rgba::new(245, 158, 11, 255).to_word() as u64);
    assert!(PARTICLES_COIN_PALETTE_RGBA[2] == Rgba::new(254, 240, 138, 255).to_word() as u64);
    assert!(PARTICLES_COIN_PALETTE_RGBA[3] == Rgba::new(217, 119, 6, 255).to_word() as u64);
    assert!(PARTICLES_COIN_PALETTE_RGBA[4] == Rgba::new(252, 211, 77, 255).to_word() as u64);
    assert!(PARTICLES_COIN_PALETTE_RGBA[5] == Rgba::new(255, 247, 205, 255).to_word() as u64);
};

// Keep `PolicyConsumer` and `PolicyLang` referenced across all builds.
#[allow(dead_code)]
const _: Option<(PolicyConsumer, PolicyLang)> = None;
