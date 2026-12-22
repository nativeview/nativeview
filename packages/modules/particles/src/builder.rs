//! Fluent [`ParticleSpec`] builder and built-in presets for authoring [`Particles`] (`nv.particles`)
//! rows in a [`NodeStore`] transaction.

use nativeview_abi::ColorRgba;
use nativeview_store::{NodeId, Transaction};

use crate::{
    EmissionMode, EmitterShape, ParticleConfig, ParticlePalette, ParticleShape, Particles,
    PARTICLE_FLAG_CLIP_TO_BOUNDS, PARTICLE_FLAG_PAUSED, PARTICLE_FLAG_REDUCED_MOTION,
};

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
