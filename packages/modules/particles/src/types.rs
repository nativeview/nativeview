//! Core particle vocabulary, palettes, flag helpers, and parameter sanitization shared across
//! `nativeview-particles` and every platform leaf.

use nativeview_abi::ColorRgba;
use nativeview_store::{Rgba, WordEnum};

use crate::policy::{
    PARTICLES_DEFAULT_BIRTH_RATE, PARTICLES_DEFAULT_COUNT, PARTICLES_DEFAULT_DRAG_PCT,
    PARTICLES_DEFAULT_GRAVITY_PX, PARTICLES_DEFAULT_LIFETIME_MS, PARTICLES_DEFAULT_SCALE_PCT,
    PARTICLES_DEFAULT_SPIN_DEG, PARTICLES_DEFAULT_SPREAD_DEG, PARTICLES_DEFAULT_VELOCITY_PX,
    PARTICLES_FLAG_CLIP_TO_BOUNDS, PARTICLES_FLAG_PAUSED, PARTICLES_FLAG_REDUCED_MOTION,
    PARTICLES_MAX_PALETTE_COLORS, PARTICLES_MAX_POOL_CAPACITY,
};

/// Visual glyph/shape of each emitted particle.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum ParticleShape {
    /// Rectangular confetti ribbon with 3D tumble foreshortening (`cos(tumble_phase)`).
    #[default]
    Confetti = 0,
    /// Filled disc (dots, bubbles, coin cores).
    Circle = 1,
    /// Five-pointed star polygon.
    Star = 2,
    /// Four-pointed tapered sparkle diamond.
    Sparkle = 3,
    /// Hollow stroked ring / halo.
    Ring = 4,
}

/// Spatial region within the emitter node's bounds where new particles spawn.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum EmitterShape {
    /// Single point at `(origin_x * width, origin_y * height)`.
    #[default]
    Point = 0,
    /// Horizontal line spanning 80% of the emitter width centered at `(origin_x, origin_y)`.
    Line = 1,
    /// Uniform area across the emitter bounds.
    Rect = 2,
    /// Circular disc centered at `(origin_x, origin_y)` with radius `0.35 * min(w, h)`.
    Circle = 3,
}

/// Emission lifecycle mode.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum EmissionMode {
    /// One-shot burst triggered whenever `burst_seq` monotonically increments (`burst_seq > 0`).
    #[default]
    Burst = 0,
    /// Continuous emission at `birth_rate` particles per second.
    Stream = 1,
}

/// Bitflag on `Particles::particle_flags`: uses gentle stationary sparkle fades instead of
/// high-velocity ballistic motion.
pub const PARTICLE_FLAG_REDUCED_MOTION: u8 = PARTICLES_FLAG_REDUCED_MOTION as u8;

/// Bitflag on `Particles::particle_flags`: pauses simulation time progression.
pub const PARTICLE_FLAG_PAUSED: u8 = PARTICLES_FLAG_PAUSED as u8;

/// Bitflag on `Particles::particle_flags`: clips particles to the emitter node's bounds.
pub const PARTICLE_FLAG_CLIP_TO_BOUNDS: u8 = PARTICLES_FLAG_CLIP_TO_BOUNDS as u8;

/// Default confetti palette (6 vivid, high-contrast celebration colors).
pub const CONFETTI_PALETTE: [Rgba; PARTICLES_MAX_PALETTE_COLORS] = [
    Rgba::new(244, 63, 94, 255),  // Rose
    Rgba::new(251, 191, 36, 255), // Amber
    Rgba::new(16, 185, 129, 255), // Emerald
    Rgba::new(56, 189, 248, 255), // Sky
    Rgba::new(168, 85, 247, 255), // Violet
    Rgba::new(249, 115, 22, 255), // Orange
];

/// Default sparkle palette (luminous gold, white, cyan, and soft lilac).
pub const SPARKLE_PALETTE: [Rgba; PARTICLES_MAX_PALETTE_COLORS] = [
    Rgba::new(254, 240, 138, 255), // Warm gold
    Rgba::new(255, 255, 255, 255), // Pure white
    Rgba::new(125, 211, 252, 255), // Ice sky
    Rgba::new(233, 213, 255, 255), // Soft lilac
    Rgba::new(253, 186, 116, 255), // Peach glow
    Rgba::new(167, 243, 208, 255), // Mint shimmer
];

/// Default coin burst palette (metallic gold & warm amber tones).
pub const COIN_PALETTE: [Rgba; PARTICLES_MAX_PALETTE_COLORS] = [
    Rgba::new(250, 204, 21, 255),  // Bright gold
    Rgba::new(245, 158, 11, 255),  // Deep amber
    Rgba::new(254, 240, 138, 255), // Specular glint
    Rgba::new(217, 119, 6, 255),   // Burnished bronze
    Rgba::new(252, 211, 77, 255),  // Coin rim
    Rgba::new(255, 247, 205, 255), // Highlight sheen
];

/// Fixed-capacity inline palette of 1..=6 RGBA colors (zero heap allocations).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParticlePalette {
    /// Packed palette slots (`colors[0..len]` are active).
    pub colors: [Rgba; PARTICLES_MAX_PALETTE_COLORS],
    /// Number of active entries in `1..=PARTICLES_MAX_PALETTE_COLORS`.
    pub len: u8,
}

impl Default for ParticlePalette {
    #[inline]
    fn default() -> Self {
        Self::confetti()
    }
}

impl ParticlePalette {
    /// Creates a palette from an inline array and active length (clamped to `1..=6`).
    #[inline]
    pub const fn new(colors: [Rgba; PARTICLES_MAX_PALETTE_COLORS], len: u8) -> Self {
        let clamped = if len == 0 {
            1
        } else if (len as usize) > PARTICLES_MAX_PALETTE_COLORS {
            PARTICLES_MAX_PALETTE_COLORS as u8
        } else {
            len
        };
        Self {
            colors,
            len: clamped,
        }
    }

    /// Creates a palette from a slice of colors (up to 6; empty falls back to [`CONFETTI_PALETTE`]).
    #[inline]
    pub fn from_slice(slice: &[ColorRgba]) -> Self {
        if slice.is_empty() {
            return Self::confetti();
        }
        let mut colors = CONFETTI_PALETTE;
        let count = slice.len().min(PARTICLES_MAX_PALETTE_COLORS);
        let mut i = 0;
        while i < count {
            colors[i] = Rgba::from(slice[i]);
            i += 1;
        }
        Self {
            colors,
            len: count as u8,
        }
    }

    /// Standard confetti 6-color celebration palette.
    #[inline]
    pub const fn confetti() -> Self {
        Self::new(CONFETTI_PALETTE, PARTICLES_MAX_PALETTE_COLORS as u8)
    }

    /// Luminous sparkle palette.
    #[inline]
    pub const fn sparkles() -> Self {
        Self::new(SPARKLE_PALETTE, PARTICLES_MAX_PALETTE_COLORS as u8)
    }

    /// Metallic gold coin burst palette.
    #[inline]
    pub const fn coins() -> Self {
        Self::new(COIN_PALETTE, PARTICLES_MAX_PALETTE_COLORS as u8)
    }

    /// Active colors slice (`1..=6`).
    #[inline]
    pub fn as_slice(&self) -> &[Rgba] {
        let len = (self.len as usize).clamp(1, PARTICLES_MAX_PALETTE_COLORS);
        &self.colors[..len]
    }

    /// Picks a color by wrapping `index` across the active palette length.
    #[inline]
    pub const fn pick(&self, index: usize) -> Rgba {
        let len = if self.len == 0 {
            1
        } else if (self.len as usize) > PARTICLES_MAX_PALETTE_COLORS {
            PARTICLES_MAX_PALETTE_COLORS
        } else {
            self.len as usize
        };
        self.colors[index % len]
    }
}

/// Sanitized, finite emitter configuration decoded from a [`crate::Particles`] row or [`crate::ParticleSpec`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParticleConfig {
    /// Particle visual shape.
    pub shape: ParticleShape,
    /// Spatial spawn region.
    pub emitter_shape: EmitterShape,
    /// Burst vs continuous stream emission mode.
    pub mode: EmissionMode,
    /// Bitflags (`PARTICLE_FLAG_*`).
    pub flags: u8,
    /// Monotonic burst sequence counter (`> 0` triggers a one-shot burst when incremented).
    pub burst_seq: u32,
    /// Number of particles per burst (`1..=512`).
    pub count: u16,
    /// Continuous emission rate in particles/sec (`0.0..=512.0`).
    pub birth_rate: f32,
    /// Base particle lifetime in seconds (`0.1..=15.0`).
    pub lifetime_s: f32,
    /// Initial launch speed in logical px/s (`0.0..=2400.0`).
    pub velocity: f32,
    /// Full emission cone spread in radians (`0.0..=TAU`).
    pub spread_rad: f32,
    /// Center emission direction in radians (`-PI/2` = upward).
    pub direction_rad: f32,
    /// Downward gravity acceleration in logical px/s² (`-2000.0..=4000.0`).
    pub gravity: f32,
    /// Exponential velocity damping factor in `1/s` (`0.0..=12.0`).
    pub drag: f32,
    /// Angular spin + 3D tumble rate in rad/s.
    pub spin_speed_rad: f32,
    /// Particle size multiplier (`0.2..=6.0`).
    pub scale: f32,
    /// Normalized emitter X anchor (`0.0..=1.0`).
    pub origin_x: f32,
    /// Normalized emitter Y anchor (`0.0..=1.0`).
    pub origin_y: f32,
    /// Inline color palette (`1..=6` colors).
    pub palette: ParticlePalette,
}

impl Default for ParticleConfig {
    #[inline]
    fn default() -> Self {
        Self::sanitize(
            ParticleShape::Confetti,
            EmitterShape::Point,
            EmissionMode::Burst,
            0,
            0,
            PARTICLES_DEFAULT_COUNT as u16,
            PARTICLES_DEFAULT_BIRTH_RATE as f32,
            PARTICLES_DEFAULT_LIFETIME_MS,
            PARTICLES_DEFAULT_VELOCITY_PX as f32,
            PARTICLES_DEFAULT_SPREAD_DEG as f32,
            -90.0,
            PARTICLES_DEFAULT_GRAVITY_PX as f32,
            PARTICLES_DEFAULT_DRAG_PCT as f32 / 100.0,
            PARTICLES_DEFAULT_SPIN_DEG as f32,
            PARTICLES_DEFAULT_SCALE_PCT as f32 / 100.0,
            0.5,
            0.5,
            ParticlePalette::confetti(),
        )
    }
}

impl ParticleConfig {
    /// Sanitizes raw row/spec values into finite, bounded simulation parameters.
    #[allow(clippy::too_many_arguments)]
    #[inline]
    pub const fn sanitize(
        shape: ParticleShape,
        emitter_shape: EmitterShape,
        mode: EmissionMode,
        flags: u8,
        burst_seq: u32,
        count: u16,
        birth_rate: f32,
        lifetime_ms: u32,
        velocity: f32,
        spread_deg: f32,
        direction_deg: f32,
        gravity: f32,
        drag: f32,
        spin_speed_deg: f32,
        scale: f32,
        origin_x: f32,
        origin_y: f32,
        palette: ParticlePalette,
    ) -> Self {
        let count = if count == 0 {
            1
        } else if (count as usize) > PARTICLES_MAX_POOL_CAPACITY {
            PARTICLES_MAX_POOL_CAPACITY as u16
        } else {
            count
        };
        let birth_rate = clamp_finite(birth_rate, 0.0, 512.0, PARTICLES_DEFAULT_BIRTH_RATE as f32);
        let life_ms = if lifetime_ms < 100 {
            100
        } else if lifetime_ms > 15_000 {
            15_000
        } else {
            lifetime_ms
        };
        let velocity = clamp_finite(velocity, 0.0, 2400.0, PARTICLES_DEFAULT_VELOCITY_PX as f32);
        let spread_deg = clamp_finite(spread_deg, 0.0, 360.0, PARTICLES_DEFAULT_SPREAD_DEG as f32);
        let direction_deg = if direction_deg.is_finite() {
            direction_deg
        } else {
            -90.0
        };
        let gravity = clamp_finite(
            gravity,
            -2000.0,
            4000.0,
            PARTICLES_DEFAULT_GRAVITY_PX as f32,
        );
        let drag = clamp_finite(drag, 0.0, 12.0, PARTICLES_DEFAULT_DRAG_PCT as f32 / 100.0);
        let spin_deg = clamp_finite(
            spin_speed_deg,
            0.0,
            2160.0,
            PARTICLES_DEFAULT_SPIN_DEG as f32,
        );
        let scale = clamp_finite(scale, 0.2, 6.0, PARTICLES_DEFAULT_SCALE_PCT as f32 / 100.0);
        let origin_x = clamp_finite(origin_x, 0.0, 1.0, 0.5);
        let origin_y = clamp_finite(origin_y, 0.0, 1.0, 0.5);
        let deg_to_rad = core::f32::consts::PI / 180.0;
        Self {
            shape,
            emitter_shape,
            mode,
            flags,
            burst_seq,
            count,
            birth_rate,
            lifetime_s: life_ms as f32 * 0.001,
            velocity,
            spread_rad: spread_deg * deg_to_rad,
            direction_rad: direction_deg * deg_to_rad,
            gravity,
            drag,
            spin_speed_rad: spin_deg * deg_to_rad,
            scale,
            origin_x,
            origin_y,
            palette,
        }
    }

    /// Returns `true` when reduced motion is enabled in the row flags.
    #[inline]
    pub const fn reduced_motion(&self) -> bool {
        (self.flags & PARTICLE_FLAG_REDUCED_MOTION) != 0
    }

    /// Returns `true` when simulation stepping is paused.
    #[inline]
    pub const fn paused(&self) -> bool {
        (self.flags & PARTICLE_FLAG_PAUSED) != 0
    }

    /// Returns `true` when particles should clip to the emitter node bounds.
    #[inline]
    pub const fn clip_to_bounds(&self) -> bool {
        (self.flags & PARTICLE_FLAG_CLIP_TO_BOUNDS) != 0
    }
}

#[inline]
const fn clamp_finite(v: f32, lo: f32, hi: f32, fallback: f32) -> f32 {
    if !v.is_finite() {
        fallback
    } else if v < lo {
        lo
    } else if v > hi {
        hi
    } else {
        v
    }
}
