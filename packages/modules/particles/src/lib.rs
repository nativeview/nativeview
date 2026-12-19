//! Declarative particle emitter table (`nv.particles`), zero-allocation deterministic simulation
//! pool ([`ParticlePool`]), and ergonomic `view!` presets for Native View Engine.
//!
//! `nv.particles` maps to platform-native `CAEmitterLayer` + `CAEmitterCell` on Apple (iOS UIKit,
//! macOS AppKit, SwiftUI) and a deterministic zero-alloc fixed-capacity particle engine across
//! Skia, Web Canvas2D, Android Views & Jetpack Compose, Flutter, Windows Direct2D, GTK4, Qt 6,
//! and TUI.

#![warn(missing_docs)]

pub mod policy;
pub mod pool;
pub mod types;
#[cfg(feature = "view")]
mod view_ext;

use nativeview_abi::ColorRgba;
pub use nativeview_engine::ext::frame::TickDemand;
use nativeview_store::{NodeId, NodeStore, NvTable, Rgba, Transaction};

pub use pool::{Particle, ParticlePool};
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
    pub particle_flags: u8,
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
    #[default(PARTICLES_DEFAULT_LIFETIME_MS)]
    pub lifetime_ms: u32,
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
    #[default(PARTICLES_MAX_PALETTE_COLORS as u8)]
    pub palette_len: u8,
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
        row.palette_len(),
    );
    Some(ParticleConfig::sanitize(
        row.shape(),
        row.emitter_shape(),
        row.mode(),
        row.particle_flags(),
        row.burst_seq(),
        row.count(),
        row.birth_rate(),
        row.lifetime_ms(),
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

/// Fluent builder for authoring a [`Particles`] emitter (`nv.particles`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParticleSpec {
    /// Particle visual shape.
    pub shape: ParticleShape,
    /// Spatial spawn region.
    pub emitter_shape: EmitterShape,
    /// Burst or continuous stream mode.
    pub mode: EmissionMode,
    /// Bitflags (`PARTICLE_FLAG_*`).
    pub flags: u8,
    /// Monotonic burst trigger counter (`> 0` fires a burst when incremented).
    pub burst_seq: u32,
    /// Particles per burst (`1..=512`).
    pub count: u16,
    /// Continuous stream rate in particles per second.
    pub birth_rate: f32,
    /// Base particle lifetime in milliseconds.
    pub lifetime_ms: u32,
    /// Initial launch speed in logical px/s.
    pub velocity: f32,
    /// Emission cone spread angle in degrees.
    pub spread_deg: f32,
    /// Emission center angle in degrees (`-90` = upward).
    pub direction_deg: f32,
    /// Downward gravity acceleration in logical px/s².
    pub gravity: f32,
    /// Exponential velocity damping in `1/s`.
    pub drag: f32,
    /// Spin and 3D tumble rate in degrees per second.
    pub spin_speed: f32,
    /// Particle size multiplier.
    pub scale: f32,
    /// Normalized emitter X origin (`0.0..=1.0`).
    pub origin_x: f32,
    /// Normalized emitter Y origin (`0.0..=1.0`).
    pub origin_y: f32,
    /// Inline color palette (`1..=6` RGBA colors).
    pub palette: ParticlePalette,
}

impl Default for ParticleSpec {
    #[inline]
    fn default() -> Self {
        Self::confetti()
    }
}

impl ParticleSpec {
    /// Classic confetti cannon: colorful tumbling ribbons shooting upward with gravity and air drag.
    #[inline]
    pub const fn confetti() -> Self {
        Self {
            shape: ParticleShape::Confetti,
            emitter_shape: EmitterShape::Line,
            mode: EmissionMode::Burst,
            flags: 0,
            burst_seq: 0,
            count: 72,
            birth_rate: 28.0,
            lifetime_ms: 1700,
            velocity: 380.0,
            spread_deg: 72.0,
            direction_deg: -90.0,
            gravity: 460.0,
            drag: 1.35,
            spin_speed: 300.0,
            scale: 1.05,
            origin_x: 0.5,
            origin_y: 0.72,
            palette: ParticlePalette::confetti(),
        }
    }

    /// Twinkling 4-point sparkles gently drifting across a circular region.
    #[inline]
    pub const fn sparkles() -> Self {
        Self {
            shape: ParticleShape::Sparkle,
            emitter_shape: EmitterShape::Circle,
            mode: EmissionMode::Burst,
            flags: 0,
            burst_seq: 0,
            count: 48,
            birth_rate: 20.0,
            lifetime_ms: 1250,
            velocity: 110.0,
            spread_deg: 360.0,
            direction_deg: -90.0,
            gravity: -25.0,
            drag: 1.8,
            spin_speed: 140.0,
            scale: 1.15,
            origin_x: 0.5,
            origin_y: 0.5,
            palette: ParticlePalette::sparkles(),
        }
    }

    /// Full 360-degree radial celebration burst with confetti and high energy.
    #[inline]
    pub const fn celebration_burst() -> Self {
        Self {
            shape: ParticleShape::Star,
            emitter_shape: EmitterShape::Point,
            mode: EmissionMode::Burst,
            flags: 0,
            burst_seq: 0,
            count: 96,
            birth_rate: 36.0,
            lifetime_ms: 1600,
            velocity: 340.0,
            spread_deg: 360.0,
            direction_deg: -90.0,
            gravity: 300.0,
            drag: 1.1,
            spin_speed: 260.0,
            scale: 1.1,
            origin_x: 0.5,
            origin_y: 0.48,
            palette: ParticlePalette::confetti(),
        }
    }

    /// Golden coin fountain burst shooting upward and arcing down under heavier gravity.
    #[inline]
    pub const fn coin_burst() -> Self {
        Self {
            shape: ParticleShape::Circle,
            emitter_shape: EmitterShape::Point,
            mode: EmissionMode::Burst,
            flags: 0,
            burst_seq: 0,
            count: 40,
            birth_rate: 18.0,
            lifetime_ms: 1450,
            velocity: 420.0,
            spread_deg: 56.0,
            direction_deg: -90.0,
            gravity: 680.0,
            drag: 0.65,
            spin_speed: 220.0,
            scale: 1.15,
            origin_x: 0.5,
            origin_y: 0.75,
            palette: ParticlePalette::coins(),
        }
    }

    /// Sets the particle shape.
    #[inline]
    #[must_use]
    pub const fn shape(mut self, shape: ParticleShape) -> Self {
        self.shape = shape;
        self
    }

    /// Sets the spatial spawn region.
    #[inline]
    #[must_use]
    pub const fn emitter_shape(mut self, emitter_shape: EmitterShape) -> Self {
        self.emitter_shape = emitter_shape;
        self
    }

    /// Switches between [`EmissionMode::Burst`] and continuous [`EmissionMode::Stream`].
    #[inline]
    #[must_use]
    pub const fn mode(mut self, mode: EmissionMode) -> Self {
        self.mode = mode;
        self
    }

    /// Enables continuous streaming at `birth_rate` particles per second.
    #[inline]
    #[must_use]
    pub const fn stream(mut self, birth_rate: f32) -> Self {
        self.mode = EmissionMode::Stream;
        self.birth_rate = birth_rate;
        self
    }

    /// Sets the monotonic burst sequence counter (`> 0` fires a new burst whenever incremented).
    #[inline]
    #[must_use]
    pub const fn burst_seq(mut self, seq: u32) -> Self {
        self.burst_seq = seq;
        self
    }

    /// Sets the particle count per burst (`1..=512`).
    #[inline]
    #[must_use]
    pub const fn count(mut self, count: u16) -> Self {
        self.count = count;
        self
    }

    /// Sets continuous emission rate in particles per second.
    #[inline]
    #[must_use]
    pub const fn birth_rate(mut self, rate: f32) -> Self {
        self.birth_rate = rate;
        self
    }

    /// Sets base particle lifetime in milliseconds.
    #[inline]
    #[must_use]
    pub const fn lifetime_ms(mut self, ms: u32) -> Self {
        self.lifetime_ms = ms;
        self
    }

    /// Sets initial launch velocity in logical px/s.
    #[inline]
    #[must_use]
    pub const fn velocity(mut self, velocity: f32) -> Self {
        self.velocity = velocity;
        self
    }

    /// Sets full cone spread in degrees.
    #[inline]
    #[must_use]
    pub const fn spread_deg(mut self, spread_deg: f32) -> Self {
        self.spread_deg = spread_deg;
        self
    }

    /// Sets center emission direction in degrees (`-90` = upward).
    #[inline]
    #[must_use]
    pub const fn direction_deg(mut self, direction_deg: f32) -> Self {
        self.direction_deg = direction_deg;
        self
    }

    /// Sets downward gravity acceleration in logical px/s².
    #[inline]
    #[must_use]
    pub const fn gravity(mut self, gravity: f32) -> Self {
        self.gravity = gravity;
        self
    }

    /// Sets exponential air drag in `1/s`.
    #[inline]
    #[must_use]
    pub const fn drag(mut self, drag: f32) -> Self {
        self.drag = drag;
        self
    }

    /// Sets angular spin and 3D tumble speed in degrees/sec.
    #[inline]
    #[must_use]
    pub const fn spin_speed(mut self, spin_speed: f32) -> Self {
        self.spin_speed = spin_speed;
        self
    }

    /// Sets base particle scale multiplier.
    #[inline]
    #[must_use]
    pub const fn scale(mut self, scale: f32) -> Self {
        self.scale = scale;
        self
    }

    /// Sets normalized emitter origin `(origin_x, origin_y)` in `0.0..=1.0`.
    #[inline]
    #[must_use]
    pub const fn origin(mut self, x: f32, y: f32) -> Self {
        self.origin_x = x;
        self.origin_y = y;
        self
    }

    /// Sets the particle color palette from a slice (up to 6 colors).
    #[inline]
    #[must_use]
    pub fn colors(mut self, colors: &[ColorRgba]) -> Self {
        self.palette = ParticlePalette::from_slice(colors);
        self
    }

    /// Sets an inline [`ParticlePalette`].
    #[inline]
    #[must_use]
    pub const fn palette(mut self, palette: ParticlePalette) -> Self {
        self.palette = palette;
        self
    }

    /// Enables or disables reduced-motion gentle stationary sparkle mode.
    #[inline]
    #[must_use]
    pub const fn reduced_motion(mut self, enabled: bool) -> Self {
        if enabled {
            self.flags |= PARTICLE_FLAG_REDUCED_MOTION;
        } else {
            self.flags &= !PARTICLE_FLAG_REDUCED_MOTION;
        }
        self
    }

    /// Pauses or resumes particle stepping.
    #[inline]
    #[must_use]
    pub const fn paused(mut self, enabled: bool) -> Self {
        if enabled {
            self.flags |= PARTICLE_FLAG_PAUSED;
        } else {
            self.flags &= !PARTICLE_FLAG_PAUSED;
        }
        self
    }

    /// Clips rendered particles to the emitter node's bounds.
    #[inline]
    #[must_use]
    pub const fn clip_to_bounds(mut self, enabled: bool) -> Self {
        if enabled {
            self.flags |= PARTICLE_FLAG_CLIP_TO_BOUNDS;
        } else {
            self.flags &= !PARTICLE_FLAG_CLIP_TO_BOUNDS;
        }
        self
    }

    /// Converts this spec into a sanitized [`ParticleConfig`].
    #[inline]
    pub const fn to_config(self) -> ParticleConfig {
        ParticleConfig::sanitize(
            self.shape,
            self.emitter_shape,
            self.mode,
            self.flags,
            self.burst_seq,
            self.count,
            self.birth_rate,
            self.lifetime_ms,
            self.velocity,
            self.spread_deg,
            self.direction_deg,
            self.gravity,
            self.drag,
            self.spin_speed,
            self.scale,
            self.origin_x,
            self.origin_y,
            self.palette,
        )
    }

    /// Writes this spec onto `node` inside `tx`.
    #[inline]
    pub fn apply_to(self, tx: &mut Transaction<'_>, node: NodeId) {
        let p = self.palette;
        tx.edit::<Particles>(node)
            .shape(self.shape)
            .emitter_shape(self.emitter_shape)
            .mode(self.mode)
            .particle_flags(self.flags)
            .burst_seq(self.burst_seq)
            .count(self.count)
            .birth_rate(self.birth_rate)
            .lifetime_ms(self.lifetime_ms)
            .velocity(self.velocity)
            .spread_deg(self.spread_deg)
            .direction_deg(self.direction_deg)
            .gravity(self.gravity)
            .drag(self.drag)
            .spin_speed(self.spin_speed)
            .scale(self.scale)
            .origin_x(self.origin_x)
            .origin_y(self.origin_y)
            .palette_len(p.len)
            .color0(p.colors[0])
            .color1(p.colors[1])
            .color2(p.colors[2])
            .color3(p.colors[3])
            .color4(p.colors[4])
            .color5(p.colors[5]);
    }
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
