//! Zero-allocation deterministic fixed-capacity particle simulation pool ([`ParticlePool`]).
//!
//! - Stores up to [`PARTICLES_MAX_POOL_CAPACITY`] (`512`) particles inline with **zero heap
//!   allocations** during burst spawning, streaming, stepping, and expiration.
//! - Deterministic SplitMix64 PRNG seeded from `burst_seq` (plus an optional node salt) so bursts
//!   produce repeatable, artifact-free motion across platforms and tests.
//! - Reports [`TickDemand::Idle`] whenever `active_count == 0` and the emitter is not actively
//!   streaming (0 Hz at rest).
//! - Honors `reduced_motion` by replacing high-velocity ballistic bursts with gentle stationary
//!   sparkle fades distributed across the emitter area.

use nativeview_engine::ext::frame::TickDemand;
use nativeview_store::Rgba;

use crate::policy::{
    PARTICLES_BASE_SIZE_PX, PARTICLES_MAX_DT_MS, PARTICLES_MAX_POOL_CAPACITY,
    PARTICLES_REDUCED_MOTION_MAX_COUNT,
};
use crate::types::{EmissionMode, EmitterShape, ParticleConfig, ParticleShape};

/// Single simulated particle inside [`ParticlePool`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Particle {
    /// Current horizontal position in emitter-local logical pixels.
    pub x: f32,
    /// Current vertical position in emitter-local logical pixels.
    pub y: f32,
    /// Current horizontal velocity in logical px/s.
    pub vx: f32,
    /// Current vertical velocity in logical px/s.
    pub vy: f32,
    /// Elapsed lifetime in seconds (`0.0..=max_age`).
    pub age: f32,
    /// Total lifetime in seconds (`> 0.0`).
    pub max_age: f32,
    /// Current 2D rotation angle in radians.
    pub rotation: f32,
    /// Angular rotation velocity in rad/s.
    pub angular_vel: f32,
    /// Current 3D confetti tumble phase in radians (`cos(tumble_phase)` foreshortens width).
    pub tumble_phase: f32,
    /// 3D tumble angular velocity in rad/s.
    pub tumble_vel: f32,
    /// Base particle size in logical pixels before life-curve scaling.
    pub size: f32,
    /// Per-particle shape (mirrors emitter shape or [`ParticleShape::Sparkle`] in reduced motion).
    pub shape: ParticleShape,
    /// Base RGBA color (alpha is modulated over lifetime via [`Particle::alpha`]).
    pub color: Rgba,
    /// Whether this particle uses gentle stationary reduced-motion fade curves.
    pub reduced_motion: bool,
}

impl Default for Particle {
    #[inline]
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            vx: 0.0,
            vy: 0.0,
            age: 0.0,
            max_age: 1.0,
            rotation: 0.0,
            angular_vel: 0.0,
            tumble_phase: 0.0,
            tumble_vel: 0.0,
            size: PARTICLES_BASE_SIZE_PX as f32,
            shape: ParticleShape::Confetti,
            color: Rgba::new(255, 255, 255, 255),
            reduced_motion: false,
        }
    }
}

impl Particle {
    /// Normalized lifetime progress in `0.0..=1.0`.
    #[inline]
    pub fn progress(&self) -> f32 {
        if self.max_age <= 0.0 {
            1.0
        } else {
            (self.age / self.max_age).clamp(0.0, 1.0)
        }
    }

    /// Current opacity multiplier in `0.0..=1.0` with smooth fade-in/fade-out.
    #[inline]
    pub fn alpha(&self) -> f32 {
        let t = self.progress();
        if self.reduced_motion {
            // Smooth sine bell fade-in and fade-out for gentle stationary sparkles.
            (t * core::f32::consts::PI).sin().clamp(0.0, 1.0) * 0.92
        } else {
            // Quick pop-in over the first 8%, hold steady, then quadratic fade over final 35%.
            let fade_in = (t / 0.08).min(1.0);
            let fade_out = if t > 0.65 {
                let u = ((t - 0.65) / 0.35).clamp(0.0, 1.0);
                let inv = 1.0 - u;
                inv * inv
            } else {
                1.0
            };
            (fade_in * fade_out).clamp(0.0, 1.0)
        }
    }

    /// Current scale multiplier over particle lifetime.
    #[inline]
    pub fn life_scale(&self) -> f32 {
        let t = self.progress();
        if self.reduced_motion {
            0.55 + 0.50 * (t * core::f32::consts::PI).sin().max(0.0)
        } else {
            let pop = (t / 0.10).min(1.0);
            let ease_pop = 0.5 + 0.5 * pop;
            let shrink = 1.0 - 0.25 * t * t;
            (ease_pop * shrink).max(0.1)
        }
    }

    /// Width foreshortening factor in `0.15..=1.0` for 3D confetti tumble (`|cos(tumble_phase)|`).
    #[inline]
    pub fn tumble_scale_x(&self) -> f32 {
        if self.reduced_motion || self.shape != ParticleShape::Confetti {
            1.0
        } else {
            self.tumble_phase.cos().abs().max(0.15)
        }
    }
}

/// Deterministic SplitMix64 PRNG (zero heap allocations, identical bit sequences across targets).
#[derive(Debug, Clone, Copy)]
struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    #[inline]
    const fn new(seed: u64) -> Self {
        Self {
            state: seed ^ 0x9E37_79B9_7F4A_7C15,
        }
    }

    #[inline]
    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform `f32` in `[0.0, 1.0)`.
    #[inline]
    fn next_f32(&mut self) -> f32 {
        let bits = (self.next_u64() >> 40) as u32;
        bits as f32 * (1.0 / 16_777_216.0)
    }

    /// Uniform `f32` in `[-1.0, 1.0]`.
    #[inline]
    fn next_signed(&mut self) -> f32 {
        self.next_f32() * 2.0 - 1.0
    }
}

/// Fixed-capacity (`512`) zero-allocation particle simulation pool for one emitter node.
#[derive(Clone)]
pub struct ParticlePool {
    particles: [Particle; PARTICLES_MAX_POOL_CAPACITY],
    active: usize,
    rng: SplitMix64,
    last_burst_seq: u32,
    stream_accumulator: f32,
    streaming: bool,
    paused: bool,
    salt: u64,
}

impl Default for ParticlePool {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl ParticlePool {
    /// Creates an empty, idle particle pool with zero heap allocations.
    #[inline]
    pub const fn new() -> Self {
        Self::with_salt(0)
    }

    /// Creates an empty, idle particle pool seeded with a per-node `salt` (e.g. `node.raw()`).
    #[inline]
    pub const fn with_salt(salt: u64) -> Self {
        Self {
            particles: [Particle {
                x: 0.0,
                y: 0.0,
                vx: 0.0,
                vy: 0.0,
                age: 0.0,
                max_age: 1.0,
                rotation: 0.0,
                angular_vel: 0.0,
                tumble_phase: 0.0,
                tumble_vel: 0.0,
                size: PARTICLES_BASE_SIZE_PX as f32,
                shape: ParticleShape::Confetti,
                color: Rgba::new(255, 255, 255, 255),
                reduced_motion: false,
            }; PARTICLES_MAX_POOL_CAPACITY],
            active: 0,
            rng: SplitMix64::new(salt),
            last_burst_seq: 0,
            stream_accumulator: 0.0,
            streaming: false,
            paused: false,
            salt,
        }
    }

    /// Maximum inline particle capacity (`512`).
    #[inline]
    pub const fn capacity(&self) -> usize {
        PARTICLES_MAX_POOL_CAPACITY
    }

    /// Number of currently live particles (`0..=512`).
    #[inline]
    pub const fn active_count(&self) -> usize {
        self.active
    }

    /// Read-only slice of live particles (`0..active_count()`).
    #[inline]
    pub fn particles(&self) -> &[Particle] {
        &self.particles[..self.active]
    }

    /// Last observed `burst_seq`.
    #[inline]
    pub const fn last_burst_seq(&self) -> u32 {
        self.last_burst_seq
    }

    /// Returns [`TickDemand::Idle`] when zero particles are active and streaming is inactive
    /// (or paused), ensuring 0 Hz CPU/GPU usage at rest.
    #[inline]
    pub const fn tick_demand(&self) -> TickDemand {
        if self.paused {
            TickDemand::Idle
        } else if self.active > 0 || self.streaming {
            TickDemand::NextFrame
        } else {
            TickDemand::Idle
        }
    }

    /// Returns `true` when the pool needs another frame tick.
    #[inline]
    pub const fn is_active(&self) -> bool {
        matches!(self.tick_demand(), TickDemand::NextFrame)
    }

    /// Clears all active particles and resets streaming accumulators without changing `last_burst_seq`.
    #[inline]
    pub fn clear_particles(&mut self) {
        self.active = 0;
        self.stream_accumulator = 0.0;
    }

    /// Resets the pool completely (including `last_burst_seq`).
    #[inline]
    pub fn reset(&mut self) {
        self.active = 0;
        self.last_burst_seq = 0;
        self.stream_accumulator = 0.0;
        self.streaming = false;
        self.paused = false;
        self.rng = SplitMix64::new(self.salt);
    }

    /// Synchronizes emitter configuration for a node of logical size `(width, height)`.
    ///
    /// When `config.burst_seq > self.last_burst_seq`, immediately spawns a deterministic burst
    /// seeded from `(config.burst_seq, self.salt)`.
    /// Returns `true` if a new burst was spawned.
    pub fn sync_config(&mut self, config: &ParticleConfig, width: f32, height: f32) -> bool {
        self.paused = config.paused();
        self.streaming = config.mode == EmissionMode::Stream && config.birth_rate > 0.0;
        let mut bursted = false;
        if config.burst_seq != self.last_burst_seq {
            if config.burst_seq > self.last_burst_seq && config.burst_seq > 0 {
                self.spawn_burst(config, width, height);
                bursted = true;
            }
            self.last_burst_seq = config.burst_seq;
        }
        bursted
    }

    /// Immediately spawns a deterministic burst seeded from `config.burst_seq`.
    pub fn spawn_burst(&mut self, config: &ParticleConfig, width: f32, height: f32) {
        if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
            return;
        }
        // Deterministically re-seed from `burst_seq` and node salt.
        let seed = ((config.burst_seq as u64) << 32) ^ self.salt ^ 0xD1B5_4A32_D192_ED03;
        self.rng = SplitMix64::new(seed);
        let raw_count = usize::from(config.count);
        let target = if config.reduced_motion() {
            raw_count.min(PARTICLES_REDUCED_MOTION_MAX_COUNT as usize)
        } else {
            raw_count
        }
        .min(PARTICLES_MAX_POOL_CAPACITY);

        for i in 0..target {
            self.spawn_one(config, width, height, i);
        }
    }

    /// Advances active particles by `dt_s` seconds (clamped to [`PARTICLES_MAX_DT_MS`]) and
    /// emits continuous stream particles when `config.mode == EmissionMode::Stream`.
    ///
    /// Returns the updated [`TickDemand`]. Zero heap allocations.
    pub fn step(&mut self, config: &ParticleConfig, dt_s: f32, width: f32, height: f32) -> TickDemand {
        self.paused = config.paused();
        self.streaming = config.mode == EmissionMode::Stream && config.birth_rate > 0.0;
        if self.paused {
            return TickDemand::Idle;
        }
        let max_dt = PARTICLES_MAX_DT_MS as f32 * 0.001;
        let dt = if dt_s.is_finite() && dt_s > 0.0 {
            dt_s.min(max_dt)
        } else {
            0.0
        };

        if dt > 0.0 {
            // Continuous stream emission.
            if self.streaming && width > 0.0 && height > 0.0 {
                let rate = if config.reduced_motion() {
                    config.birth_rate.min(8.0)
                } else {
                    config.birth_rate
                };
                self.stream_accumulator += rate * dt;
                let to_spawn = (self.stream_accumulator.floor() as usize).min(32);
                if to_spawn > 0 {
                    self.stream_accumulator -= to_spawn as f32;
                    for i in 0..to_spawn {
                        self.spawn_one(config, width, height, i);
                    }
                }
            } else {
                self.stream_accumulator = 0.0;
            }

            // Integrate physics & compact expired particles via swap-remove (0 allocs).
            let damp = if config.drag > 0.0 {
                (-config.drag * dt).exp()
            } else {
                1.0
            };
            let gravity_dt = config.gravity * dt;

            let mut i = 0;
            while i < self.active {
                let p = &mut self.particles[i];
                p.age += dt;
                if p.age >= p.max_age {
                    self.active -= 1;
                    if i < self.active {
                        self.particles[i] = self.particles[self.active];
                    }
                    continue;
                }
                if !p.reduced_motion {
                    p.vx *= damp;
                    p.vy = p.vy * damp + gravity_dt;
                    p.x += p.vx * dt;
                    p.y += p.vy * dt;
                    p.rotation += p.angular_vel * dt;
                    p.tumble_phase += p.tumble_vel * dt;
                } else {
                    p.rotation += p.angular_vel * dt * 0.15;
                }
                i += 1;
            }
        }

        self.tick_demand()
    }

    fn spawn_one(&mut self, config: &ParticleConfig, width: f32, height: f32, index: usize) {
        let slot = if self.active < PARTICLES_MAX_POOL_CAPACITY {
            let idx = self.active;
            self.active += 1;
            idx
        } else {
            // Pool full: recycle oldest slot deterministically without heap allocation.
            let mut oldest_idx = 0;
            let mut max_progress = -1.0f32;
            let mut k = 0;
            while k < self.active {
                let prog = self.particles[k].progress();
                if prog > max_progress {
                    max_progress = prog;
                    oldest_idx = k;
                }
                k += 1;
            }
            oldest_idx
        };

        let reduced = config.reduced_motion();
        let (x, y) = if reduced {
            // Distribute gentle stationary sparkles softly around the emitter area.
            let rx = 0.12 + self.rng.next_f32() * 0.76;
            let ry = 0.14 + self.rng.next_f32() * 0.72;
            (rx * width, ry * height)
        } else {
            self.sample_origin(config, width, height)
        };

        let (vx, vy) = if reduced {
            (0.0, 0.0)
        } else {
            let half_spread = config.spread_rad * 0.5;
            let angle = config.direction_rad + self.rng.next_signed() * half_spread;
            let speed_jitter = 0.55 + self.rng.next_f32() * 0.75;
            let speed = config.velocity * speed_jitter;
            (angle.cos() * speed, angle.sin() * speed)
        };

        let life_jitter = 0.72 + self.rng.next_f32() * 0.56;
        let max_age = (config.lifetime_s * life_jitter).max(0.12);
        let size_jitter = 0.70 + self.rng.next_f32() * 0.65;
        let size = (PARTICLES_BASE_SIZE_PX as f32) * config.scale * size_jitter;
        let color_idx = (index + (self.rng.next_u64() as usize)) % usize::from(config.palette.len.max(1));
        let color = config.palette.pick(color_idx);

        let angular_vel = self.rng.next_signed() * config.spin_speed_rad * 1.4;
        let tumble_vel = (0.6 + self.rng.next_f32() * 1.2) * config.spin_speed_rad.max(3.5);
        let rotation = self.rng.next_f32() * core::f32::consts::TAU;
        let tumble_phase = self.rng.next_f32() * core::f32::consts::TAU;

        self.particles[slot] = Particle {
            x,
            y,
            vx,
            vy,
            age: 0.0,
            max_age,
            rotation,
            angular_vel,
            tumble_phase,
            tumble_vel,
            size,
            shape: if reduced {
                ParticleShape::Sparkle
            } else {
                config.shape
            },
            color,
            reduced_motion: reduced,
        };
    }

    #[inline]
    fn sample_origin(&mut self, config: &ParticleConfig, width: f32, height: f32) -> (f32, f32) {
        let cx = config.origin_x * width;
        let cy = config.origin_y * height;
        match config.emitter_shape {
            EmitterShape::Point => (cx, cy),
            EmitterShape::Line => {
                let half = width * 0.40;
                (cx + self.rng.next_signed() * half, cy)
            }
            EmitterShape::Rect => (self.rng.next_f32() * width, self.rng.next_f32() * height),
            EmitterShape::Circle => {
                let r = width.min(height) * 0.35 * self.rng.next_f32().sqrt();
                let theta = self.rng.next_f32() * core::f32::consts::TAU;
                (cx + theta.cos() * r, cy + theta.sin() * r)
            }
        }
    }
}
