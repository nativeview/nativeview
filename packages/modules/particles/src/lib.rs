//! Declarative particle emitter table (`nv.particles`), zero-allocation deterministic simulation
//! pool ([`ParticlePool`]), and ergonomic `view!` presets for Native View Engine.
//!
//! `nv.particles` maps to platform-native `CAEmitterLayer` + `CAEmitterCell` on Apple (iOS UIKit,
//! macOS AppKit, SwiftUI) and a deterministic zero-alloc fixed-capacity particle engine across
//! Skia, Web Canvas2D, Android Views & Jetpack Compose, Flutter, Windows Direct2D, GTK4, Qt 6,
//! and TUI.

#![warn(missing_docs)]

pub mod builder;
pub mod policy;
pub mod pool;
pub mod types;
#[cfg(feature = "view")]
mod view_ext;

pub use nativeview_engine::ext::frame::TickDemand;
use nativeview_store::{NodeId, NodeStore, NvTable, Rgba};

pub use builder::ParticleSpec;
pub use pool::{Particle, ParticlePool};

/// Per-node particle emitter runtime state shared across timed backends (Skia, TUI).
#[cfg(not(target_arch = "wasm32"))]
pub struct TimedNodeEmitter {
    /// Deterministic fixed-capacity particle pool seeded from the node ID.
    pub pool: ParticlePool,
    /// Last simulation tick timestamp (`None` before first tick).
    pub last_tick: Option<std::time::Instant>,
    /// Cached active flag from the most recent step.
    pub active_cache: bool,
}

#[cfg(not(target_arch = "wasm32"))]
impl TimedNodeEmitter {
    /// Creates a fresh emitter state seeded deterministically from `node`.
    #[inline]
    #[must_use]
    pub fn new(node: NodeId) -> Self {
        Self {
            pool: ParticlePool::with_salt(u64::from(node.raw())),
            last_tick: None,
            active_cache: false,
        }
    }
}
pub use types::{
    EmissionMode, EmitterShape, ParticleConfig, ParticlePalette, ParticleShape, COIN_PALETTE,
    CONFETTI_PALETTE, PARTICLE_FLAG_CLIP_TO_BOUNDS, PARTICLE_FLAG_PAUSED,
    PARTICLE_FLAG_REDUCED_MOTION, SPARKLE_PALETTE,
};
#[cfg(feature = "view")]
pub use view_ext::{particles_modifier, NodeParticlesExt, ParticleEmitter, ParticlesModifier};

use crate::policy::{
    PARTICLES_DEFAULT_BIRTH_RATE, PARTICLES_DEFAULT_COUNT, PARTICLES_DEFAULT_DRAG_PCT,
    PARTICLES_DEFAULT_GRAVITY_PX, PARTICLES_DEFAULT_LIFETIME_MS, PARTICLES_DEFAULT_SCALE_PCT,
    PARTICLES_DEFAULT_SPIN_DEG, PARTICLES_DEFAULT_SPREAD_DEG, PARTICLES_DEFAULT_VELOCITY_PX,
    PARTICLES_MAX_PALETTE_COLORS,
};

nativeview_store::word_newtype! {
    /// Zero-cost `#[repr(transparent)]` particle emitter bitflags (`PARTICLE_FLAG_*`).
    pub struct ParticleFlags(pub u8);
}

impl ParticleFlags {
    /// No flags set (`0`).
    pub const EMPTY: Self = Self(0);

    /// Returns the raw `u8` bitmask.
    #[must_use]
    #[inline(always)]
    pub const fn raw(self) -> u8 {
        self.0
    }

    /// Returns the raw `u8` bitmask.
    #[must_use]
    #[inline(always)]
    pub const fn get(self) -> u8 {
        self.0
    }

    /// Encodes the bitmask into its `NvTable` word representation.
    #[inline(always)]
    pub const fn to_word(self) -> u32 {
        self.0 as u32
    }
}

nativeview_store::word_newtype! {
    /// Zero-cost `#[repr(transparent)]` base particle lifetime in milliseconds.
    pub struct ParticleLifetimeMs(pub u32);
}

impl ParticleLifetimeMs {
    /// Returns the raw millisecond lifetime.
    #[must_use]
    #[inline(always)]
    pub const fn raw(self) -> u32 {
        self.0
    }

    /// Returns the raw millisecond lifetime.
    #[must_use]
    #[inline(always)]
    pub const fn get(self) -> u32 {
        self.0
    }

    /// Encodes the lifetime into its `NvTable` word representation.
    #[inline(always)]
    pub const fn to_word(self) -> u32 {
        self.0
    }
}

impl core::fmt::Display for ParticleLifetimeMs {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}", self.0)
    }
}

nativeview_store::word_newtype! {
    /// Zero-cost `#[repr(transparent)]` active inline color palette length (`1..=6`).
    pub struct ParticlePaletteLen(pub u8);
}

impl ParticlePaletteLen {
    /// Returns the raw palette length.
    #[must_use]
    #[inline(always)]
    pub const fn raw(self) -> u8 {
        self.0
    }

    /// Returns the raw palette length.
    #[must_use]
    #[inline(always)]
    pub const fn get(self) -> u8 {
        self.0
    }

    /// Encodes the palette length into its `NvTable` word representation.
    #[inline(always)]
    pub const fn to_word(self) -> u32 {
        self.0 as u32
    }
}

/// Declarative particle emitter table (`nv.particles`).
///
/// Attach to any overlay node (default `PointerEvents::None` via [`ParticleEmitter`]) to trigger
/// one-shot bursts by incrementing `burst_seq`, or continuous streams with [`EmissionMode::Stream`].
#[derive(NvTable)]
#[nv_table(name = "nv.particles", storage = "sparse", flags = "publish")]
pub struct Particles {
    /// Visual shape of emitted particles (`Confetti`, `Circle`, `Star`, `Sparkle`, `Ring`).
    #[effect(realize, paint)]
    #[default(ParticleShape::Confetti)]
    pub shape: ParticleShape,
    /// Spatial spawn region (`Point`, `Line`, `Rect`, `Circle`).
    #[effect(paint)]
    #[default(EmitterShape::Point)]
    pub emitter_shape: EmitterShape,
    /// Lifecycle mode (`Burst` via `burst_seq` increment, or continuous `Stream`).
    #[effect(paint)]
    #[default(EmissionMode::Burst)]
    pub mode: EmissionMode,
    /// Bitflags (`PARTICLE_FLAG_REDUCED_MOTION`, `PARTICLE_FLAG_PAUSED`, `PARTICLE_FLAG_CLIP_TO_BOUNDS`).
    #[effect(paint)]
    pub particle_flags: ParticleFlags,
    /// Monotonic one-shot burst trigger sequence (`0` = idle; increment to fire a new burst).
    #[effect(paint)]
    pub burst_seq: u32,
    /// Particle count emitted per burst (`1..=512`).
    #[effect(paint)]
    #[default(PARTICLES_DEFAULT_COUNT as u16)]
    pub count: u16,
    /// Continuous stream emission rate in particles per second.
    #[effect(paint)]
    #[default(PARTICLES_DEFAULT_BIRTH_RATE as f32)]
    pub birth_rate: f32,
    /// Base particle lifetime in milliseconds.
    #[effect(paint)]
    #[default(ParticleLifetimeMs(PARTICLES_DEFAULT_LIFETIME_MS))]
    pub lifetime_ms: ParticleLifetimeMs,
    /// Initial launch speed in logical pixels per second.
    #[effect(paint)]
    #[default(PARTICLES_DEFAULT_VELOCITY_PX as f32)]
    pub velocity: f32,
    /// Full emission cone spread angle in degrees (`0..=360`).
    #[effect(paint)]
    #[default(PARTICLES_DEFAULT_SPREAD_DEG as f32)]
    pub spread_deg: f32,
    /// Center emission angle in degrees (`-90` = upward, `90` = downward, `0` = right).
    #[effect(paint)]
    #[default(-90.0)]
    pub direction_deg: f32,
    /// Downward gravity acceleration in logical px/s².
    #[effect(paint)]
    #[default(PARTICLES_DEFAULT_GRAVITY_PX as f32)]
    pub gravity: f32,
    /// Exponential velocity damping factor in `1/s`.
    #[effect(paint)]
    #[default(PARTICLES_DEFAULT_DRAG_PCT as f32 / 100.0)]
    pub drag: f32,
    /// Angular spin and 3D confetti tumble speed in degrees per second.
    #[effect(paint)]
    #[default(PARTICLES_DEFAULT_SPIN_DEG as f32)]
    pub spin_speed: f32,
    /// Particle size multiplier (`1.0` = canonical base size).
    #[effect(paint)]
    #[default(PARTICLES_DEFAULT_SCALE_PCT as f32 / 100.0)]
    pub scale: f32,
    /// Normalized horizontal emitter origin (`0.0..=1.0`, `0.5` = center).
    #[effect(paint)]
    #[default(0.5)]
    pub origin_x: f32,
    /// Normalized vertical emitter origin (`0.0..=1.0`, `0.5` = center).
    #[effect(paint)]
    #[default(0.5)]
    pub origin_y: f32,
    /// Number of active inline palette colors (`1..=6`).
    #[effect(paint)]
    #[default(ParticlePaletteLen(PARTICLES_MAX_PALETTE_COLORS as u8))]
    pub palette_len: ParticlePaletteLen,
    /// Inline palette color slot 0.
    #[effect(paint)]
    #[default(CONFETTI_PALETTE[0])]
    pub color0: Rgba,
    /// Inline palette color slot 1.
    #[effect(paint)]
    #[default(CONFETTI_PALETTE[1])]
    pub color1: Rgba,
    /// Inline palette color slot 2.
    #[effect(paint)]
    #[default(CONFETTI_PALETTE[2])]
    pub color2: Rgba,
    /// Inline palette color slot 3.
    #[effect(paint)]
    #[default(CONFETTI_PALETTE[3])]
    pub color3: Rgba,
    /// Inline palette color slot 4.
    #[effect(paint)]
    #[default(CONFETTI_PALETTE[4])]
    pub color4: Rgba,
    /// Inline palette color slot 5.
    #[effect(paint)]
    #[default(CONFETTI_PALETTE[5])]
    pub color5: Rgba,
}

/// Reads and sanitizes a [`ParticleConfig`] directly from a [`NodeStore`] [`Particles`] row.
#[inline]
pub fn read_particle_config(store: &NodeStore, node: NodeId) -> Option<ParticleConfig> {
    let row = store.try_row::<Particles>(node)?;
    let palette = ParticlePalette::new(
        [
            row.color0(),
            row.color1(),
            row.color2(),
            row.color3(),
            row.color4(),
            row.color5(),
        ],
        row.palette_len().0,
    );
    Some(ParticleConfig::sanitize(
        row.shape(),
        row.emitter_shape(),
        row.mode(),
        row.particle_flags().0,
        row.burst_seq(),
        row.count(),
        row.birth_rate(),
        row.lifetime_ms().0,
        row.velocity(),
        row.spread_deg(),
        row.direction_deg(),
        row.gravity(),
        row.drag(),
        row.spin_speed(),
        row.scale(),
        row.origin_x(),
        row.origin_y(),
        palette,
    ))
}

#[cfg(doctest)]
#[allow(rustdoc::invalid_codeblock_attributes)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    mod index {}
    #[doc = include_str!("../docs/getting-started.mdx")]
    mod getting_started {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_store::ChangeSet;

    #[test]
    fn table_roundtrip_and_presets() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        ParticleSpec::confetti()
            .burst_seq(3)
            .reduced_motion(true)
            .apply_to(&mut tx, n);
        tx.commit_into(&mut ChangeSet::default());

        let cfg = read_particle_config(&store, n).expect("particles row");
        assert_eq!(cfg.shape, ParticleShape::Confetti);
        assert_eq!(cfg.emitter_shape, EmitterShape::Line);
        assert_eq!(cfg.mode, EmissionMode::Burst);
        assert_eq!(cfg.burst_seq, 3);
        assert!(cfg.reduced_motion());
        assert_eq!(cfg.palette.len, 6);
    }

    #[test]
    fn pool_deterministic_burst_and_idle_after_expiry() {
        let spec = ParticleSpec::confetti().count(80).lifetime_ms(600).burst_seq(1);
        let cfg = spec.to_config();

        let mut pool_a = ParticlePool::with_salt(42);
        let mut pool_b = ParticlePool::with_salt(42);
        assert_eq!(pool_a.tick_demand(), TickDemand::Idle);
        assert!(pool_a.sync_config(&cfg, 320.0, 240.0));
        assert!(pool_b.sync_config(&cfg, 320.0, 240.0));
        assert_eq!(pool_a.active_count(), 80);
        assert_eq!(pool_a.tick_demand(), TickDemand::NextFrame);

        // Exact determinism across identical seeds and steps.
        for _ in 0..10 {
            pool_a.step(&cfg, 1.0 / 60.0, 320.0, 240.0);
            pool_b.step(&cfg, 1.0 / 60.0, 320.0, 240.0);
        }
        assert_eq!(pool_a.particles(), pool_b.particles());

        // Step well past max lifetime (600ms * 1.28 = 768ms) -> returns to Idle (0 Hz).
        for _ in 0..120 {
            pool_a.step(&cfg, 1.0 / 60.0, 320.0, 240.0);
        }
        assert_eq!(pool_a.active_count(), 0);
        assert_eq!(pool_a.tick_demand(), TickDemand::Idle);
    }

    #[test]
    fn reduced_motion_spawns_stationary_sparkles() {
        let cfg = ParticleSpec::confetti()
            .count(120)
            .reduced_motion(true)
            .burst_seq(1)
            .to_config();
        let mut pool = ParticlePool::new();
        pool.sync_config(&cfg, 300.0, 200.0);
        assert!(pool.active_count() <= 24);
        let initial_xy: Vec<(f32, f32)> = pool.particles().iter().map(|p| (p.x, p.y)).collect();
        for p in pool.particles() {
            assert_eq!(p.shape, ParticleShape::Sparkle);
            assert_eq!(p.vx, 0.0);
            assert_eq!(p.vy, 0.0);
        }
        pool.step(&cfg, 0.016, 300.0, 200.0);
        for (p, (x0, y0)) in pool.particles().iter().zip(initial_xy.iter()) {
            assert_eq!(p.x, *x0);
            assert_eq!(p.y, *y0);
        }
    }

    #[test]
    fn stream_mode_keeps_active_until_disabled() {
        let mut cfg = ParticleSpec::sparkles().stream(30.0).lifetime_ms(400).to_config();
        let mut pool = ParticlePool::new();
        pool.sync_config(&cfg, 300.0, 200.0);
        assert_eq!(pool.tick_demand(), TickDemand::NextFrame);
        for _ in 0..20 {
            pool.step(&cfg, 0.016, 300.0, 200.0);
        }
        assert!(pool.active_count() > 0);
        // Stop streaming -> particles expire and pool returns to Idle.
        cfg.mode = EmissionMode::Burst;
        for _ in 0..60 {
            pool.step(&cfg, 0.016, 300.0, 200.0);
        }
        assert_eq!(pool.active_count(), 0);
        assert_eq!(pool.tick_demand(), TickDemand::Idle);
    }
}
