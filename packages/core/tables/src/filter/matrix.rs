//! [`ColorMatrix`]: the 4×5 `feColorMatrix` every CSS color filter function lowers to, with the
//! exact matrices of Filter Effects Module Level 1 §13.1 and composition.

/// Tolerance under which a coefficient counts as its identity value.
const EPS: f32 = 1e-6;

/// A 4×5 color matrix on unpremultiplied sRGB, row-major (`[r0..r4, g0..g4, b0..b4, a0..a4]`),
/// with the bias column in `0..=1` units, as in SVG `feColorMatrix type="matrix"`.
///
/// `out.r = m[0]*r + m[1]*g + m[2]*b + m[3]*a + m[4]`, and likewise for `g`, `b`, `a`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColorMatrix(pub [f32; 20]);

impl Default for ColorMatrix {
    #[inline]
    fn default() -> Self {
        Self::IDENTITY
    }
}

/// Rec. 709 luma weights used by `saturate()` and `hue-rotate()` (`feColorMatrix`).
const LR: f32 = 0.213;
const LG: f32 = 0.715;
const LB: f32 = 0.072;

impl ColorMatrix {
    /// The identity matrix.
    pub const IDENTITY: Self = Self([
        1.0, 0.0, 0.0, 0.0, 0.0, //
        0.0, 1.0, 0.0, 0.0, 0.0, //
        0.0, 0.0, 1.0, 0.0, 0.0, //
        0.0, 0.0, 0.0, 1.0, 0.0,
    ]);

    /// A matrix whose 3×3 RGB block is `rgb` (row-major) and whose alpha row is the identity.
    #[inline]
    const fn rgb(rgb: [f32; 9]) -> Self {
        Self([
            rgb[0], rgb[1], rgb[2], 0.0, 0.0, //
            rgb[3], rgb[4], rgb[5], 0.0, 0.0, //
            rgb[6], rgb[7], rgb[8], 0.0, 0.0, //
            0.0, 0.0, 0.0, 1.0, 0.0,
        ])
    }

    /// Per-channel linear transfer `c' = slope * c + intercept` on R, G and B (`feFuncX
    /// type="linear"`), alpha unchanged.
    #[inline]
    const fn linear_rgb(slope: f32, intercept: f32) -> Self {
        Self([
            slope, 0.0, 0.0, 0.0, intercept, //
            0.0, slope, 0.0, 0.0, intercept, //
            0.0, 0.0, slope, 0.0, intercept, //
            0.0, 0.0, 0.0, 1.0, 0.0,
        ])
    }

    /// `brightness(amount)`: `feFuncX type="linear" slope=amount`.
    #[inline]
    pub const fn brightness(amount: f32) -> Self {
        Self::linear_rgb(amount, 0.0)
    }

    /// `contrast(amount)`: `feFuncX type="linear" slope=amount intercept=-(0.5 * amount) + 0.5`.
    #[inline]
    pub fn contrast(amount: f32) -> Self {
        Self::linear_rgb(amount, -0.5 * amount + 0.5)
    }

    /// `invert(amount)`: `feFuncX type="table" tableValues="amount (1 - amount)"`, which is the
    /// line `c' = amount + (1 - 2 * amount) * c`.
    #[inline]
    pub fn invert(amount: f32) -> Self {
        Self::linear_rgb(1.0 - 2.0 * amount, amount)
    }

    /// `opacity(amount)`: `feFuncA type="table" tableValues="0 amount"`.
    #[inline]
    pub fn opacity(amount: f32) -> Self {
        let mut m = Self::IDENTITY;
        m.0[18] = amount;
        m
    }

    /// `saturate(amount)`: `feColorMatrix type="saturate" values=amount`.
    #[inline]
    pub fn saturate(s: f32) -> Self {
        Self::rgb([
            LR + (1.0 - LR) * s, LG - LG * s, LB - LB * s, //
            LR - LR * s, LG + (1.0 - LG) * s, LB - LB * s, //
            LR - LR * s, LG - LG * s, LB + (1.0 - LB) * s,
        ])
    }

    /// `hue-rotate(deg)`: `feColorMatrix type="hueRotate" values=deg`.
    #[inline]
    pub fn hue_rotate(deg: f32) -> Self {
        let (sin, cos) = deg.to_radians().sin_cos();
        Self::rgb([
            LR + cos * (1.0 - LR) - sin * LR,
            LG - cos * LG - sin * LG,
            LB - cos * LB + sin * (1.0 - LB),
            LR - cos * LR + sin * 0.143,
            LG + cos * (1.0 - LG) + sin * 0.140,
            LB - cos * LB - sin * 0.283,
            LR - cos * LR - sin * (1.0 - LR),
            LG - cos * LG + sin * LG,
            LB + cos * (1.0 - LB) + sin * LB,
        ])
    }

    /// `grayscale(amount)` (Filter Effects §13.1, Rec. 709 luma `0.2126 / 0.7152 / 0.0722`).
    #[inline]
    pub fn grayscale(amount: f32) -> Self {
        let k = 1.0 - amount;
        Self::rgb([
            0.2126 + 0.7874 * k, 0.7152 - 0.7152 * k, 0.0722 - 0.0722 * k, //
            0.2126 - 0.2126 * k, 0.7152 + 0.2848 * k, 0.0722 - 0.0722 * k, //
            0.2126 - 0.2126 * k, 0.7152 - 0.7152 * k, 0.0722 + 0.9278 * k,
        ])
    }

    /// `sepia(amount)` (Filter Effects §13.1).
    #[inline]
    pub fn sepia(amount: f32) -> Self {
        let k = 1.0 - amount;
        Self::rgb([
            0.393 + 0.607 * k, 0.769 - 0.769 * k, 0.189 - 0.189 * k, //
            0.349 - 0.349 * k, 0.686 + 0.314 * k, 0.168 - 0.168 * k, //
            0.272 - 0.272 * k, 0.534 - 0.534 * k, 0.131 + 0.869 * k,
        ])
    }

    /// The matrix applying `self` first and `next` second (`next · self` in homogeneous form).
    #[must_use]
    pub fn then(&self, next: &Self) -> Self {
        let a = &self.0;
        let b = &next.0;
        let mut out = [0.0f32; 20];
        for i in 0..4 {
            let row = &b[i * 5..i * 5 + 5];
            for j in 0..5 {
                let mut v = 0.0;
                for k in 0..4 {
                    v += row[k] * a[k * 5 + j];
                }
                if j == 4 {
                    v += row[4];
                }
                out[i * 5 + j] = v;
            }
        }
        Self(out)
    }

    /// Whether `self` is the identity within `1e-6` per coefficient.
    #[inline]
    pub fn is_identity(&self) -> bool {
        self.0.iter().zip(Self::IDENTITY.0.iter()).all(|(a, b)| (a - b).abs() <= EPS)
    }

    /// Whether every coefficient is finite.
    #[inline]
    pub fn is_finite(&self) -> bool {
        self.0.iter().all(|v| v.is_finite())
    }

    /// Whether `self` maps every color in the unit RGBA cube into the cube, so a following
    /// primitive needs no clamp in between and the two can be folded into one matrix exactly.
    pub fn preserves_unit_cube(&self) -> bool {
        self.0.as_chunks::<5>().0.iter().all(|row| {
            let (lo, hi) = row[..4].iter().fold((row[4], row[4]), |(lo, hi), &c| {
                if c < 0.0 { (lo + c, hi) } else { (lo, hi + c) }
            });
            lo >= -EPS && hi <= 1.0 + EPS
        })
    }

    /// Applies `self` to a straight (unpremultiplied) color in `0..=1`, clamping the result like a
    /// filter primitive does.
    #[must_use]
    pub fn apply(&self, rgba: [f32; 4]) -> [f32; 4] {
        let m = &self.0;
        let mut out = [0.0f32; 4];
        for (i, o) in out.iter_mut().enumerate() {
            let r = &m[i * 5..i * 5 + 5];
            *o = (r[0] * rgba[0] + r[1] * rgba[1] + r[2] * rgba[2] + r[3] * rgba[3] + r[4]).clamp(0.0, 1.0);
        }
        out
    }

    /// Element-wise linear interpolation (`t` may extrapolate).
    #[must_use]
    pub fn lerp(&self, to: &Self, t: f32) -> Self {
        let mut out = self.0;
        for (o, b) in out.iter_mut().zip(to.0.iter()) {
            *o += (b - *o) * t;
        }
        Self(out)
    }
}
