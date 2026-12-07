//! 2D points, bounding circles, and a deterministic `splitmix64` PRNG.
//!
//! One unit is the radius of a leaf at the default overview parameters.

use core::ops::{Add, AddAssign, Mul, Sub};

/// A 2D point or displacement vector in layout space.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pt {
    /// Horizontal coordinate.
    pub x: f32,
    /// Vertical coordinate.
    pub y: f32,
}

impl Pt {
    /// Origin point `(0.0, 0.0)`.
    pub const ZERO: Self = Self { x: 0.0, y: 0.0 };

    /// Constructs a 2D point `(x, y)`.
    #[inline]
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    /// Returns `true` when both `x` and `y` are finite floats.
    #[inline]
    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite()
    }

    /// Squared Euclidean length (`x*x + y*y`).
    #[inline]
    pub fn len_sq(self) -> f32 {
        self.x * self.x + self.y * self.y
    }

    /// Euclidean length (`sqrt(x*x + y*y)`).
    #[inline]
    pub fn len(self) -> f32 {
        self.len_sq().sqrt()
    }

    /// Euclidean distance between `self` and `other`.
    #[inline]
    pub fn dist(self, other: Self) -> f32 {
        (self - other).len()
    }
}

impl Add for Pt {
    type Output = Self;

    #[inline]
    fn add(self, other: Self) -> Self {
        Self::new(self.x + other.x, self.y + other.y)
    }
}

impl AddAssign for Pt {
    #[inline]
    fn add_assign(&mut self, other: Self) {
        self.x += other.x;
        self.y += other.y;
    }
}

impl Sub for Pt {
    type Output = Self;

    #[inline]
    fn sub(self, other: Self) -> Self {
        Self::new(self.x - other.x, self.y - other.y)
    }
}

impl Mul<f32> for Pt {
    type Output = Self;

    #[inline]
    fn mul(self, k: f32) -> Self {
        Self::new(self.x * k, self.y * k)
    }
}

/// Computes an enclosing circle `(centre, radius)` around `circles`.
///
/// Centred on their axis-aligned bounding box so every circle is contained; guaranteed within a
/// factor of √2 of the minimum enclosing circle.
pub fn enclosing(circles: impl Iterator<Item = (Pt, f32)> + Clone) -> (Pt, f32) {
    let mut lo = Pt::new(f32::INFINITY, f32::INFINITY);
    let mut hi = Pt::new(f32::NEG_INFINITY, f32::NEG_INFINITY);
    for (p, r) in circles.clone() {
        if !(p.is_finite() && r.is_finite()) {
            continue;
        }
        let r = r.max(0.0);
        lo = Pt::new(lo.x.min(p.x - r), lo.y.min(p.y - r));
        hi = Pt::new(hi.x.max(p.x + r), hi.y.max(p.y + r));
    }
    if lo.x > hi.x {
        return (Pt::ZERO, 0.0);
    }
    let centre = (lo + hi) * 0.5;
    let radius = circles
        .filter(|(p, r)| p.is_finite() && r.is_finite())
        .map(|(p, r)| p.dist(centre) + r.max(0.0))
        .fold(0.0_f32, f32::max);
    (centre, radius)
}

/// Deterministic `splitmix64` PRNG (zero external dependencies, identical across all targets).
#[derive(Clone, Debug)]
pub struct Rng(pub u64);

impl Rng {
    /// Advances the `splitmix64` state and returns the next pseudo-random `u64`.
    #[inline]
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Returns a deterministic value in `[-1.0, 1.0)`.
    #[inline]
    pub fn signed(&mut self) -> f32 {
        // 24 bits: exact in an IEEE-754 f32.
        ((self.next_u64() >> 40) as f32 / (1u64 << 23) as f32) - 1.0
    }
}
