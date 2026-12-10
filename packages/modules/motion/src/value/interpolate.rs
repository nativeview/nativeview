//! Range mapping: [`interpolate`], [`interpolate_color`], and their inline lookup tables
//! ([`InterpolateLut`], [`ColorLut`]) used by derived motion values.
//!
//! Both functions map `value` through piecewise-linear segments between consecutive
//! `input_range` breakpoints (non-decreasing). Outside the range, [`Extrapolation`] decides:
//! hold the edge output ([`Extrapolation::Clamp`]), continue the edge segment's slope
//! ([`Extrapolation::Extend`]), or return the input unchanged ([`Extrapolation::Identity`]).
//! Colors blend in premultiplied alpha so fades through transparent colors keep their hue.

use nativeview_abi::ColorRgba;

/// Breakpoints an [`InterpolateLut`] / [`ColorLut`] holds inline.
pub const MAX_INTERPOLATE_STOPS: usize = 8;

/// Behavior of [`interpolate`] / [`interpolate_color`] outside the input range.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Extrapolation {
    /// Holds the first / last output value.
    #[default]
    Clamp,
    /// Continues the first / last segment linearly (colors clamp each channel to `0..=255`).
    Extend,
    /// Returns the input value itself (colors behave like [`Self::Clamp`]).
    Identity,
}

/// Segment `i` (between `input[i]` and `input[i + 1]`) and its local progress for `value`, or
/// `Err(edge)` when `value` lies outside the range and the extrapolation does not extend it.
#[inline]
fn locate(value: f32, input: &[f32], extrapolation: Extrapolation) -> Result<(usize, f32), usize> {
    let last = input.len() - 1;
    let below = value < input[0];
    let above = value > input[last];
    // An infinite value cannot extend a segment (`0 * inf`); it holds the edge instead.
    if (below || above) && (extrapolation != Extrapolation::Extend || value.is_infinite()) {
        return Err(if below { 0 } else { last });
    }
    let seg = if below {
        0
    } else {
        // Last breakpoint `<= value`, capped so the segment end exists.
        input[1..last].iter().take_while(|&&x| x <= value).count()
    };
    let (x0, x1) = (input[seg], input[seg + 1]);
    let span = x1 - x0;
    let t = if span > 0.0 {
        (value - x0) / span
    } else if value >= x1 {
        1.0
    } else {
        0.0
    };
    Ok((seg, t))
}

/// Maps `value` from `input_range` onto `output_range` (pairs beyond the shorter slice are
/// ignored). An empty range returns `value`; a single pair returns its output. NaN maps like the
/// lower edge.
///
/// ```rust
/// use nativeview_motion::value::{interpolate, Extrapolation};
///
/// let range = [-150.0, 0.0, 150.0];
/// let scale = [0.5, 1.0, 0.5];
/// assert_eq!(interpolate(75.0, &range, &scale, Extrapolation::Clamp), 0.75);
/// assert_eq!(interpolate(300.0, &range, &scale, Extrapolation::Clamp), 0.5);
/// assert_eq!(interpolate(300.0, &range, &scale, Extrapolation::Extend), 0.0);
/// assert_eq!(interpolate(300.0, &range, &scale, Extrapolation::Identity), 300.0);
/// ```
pub fn interpolate(value: f32, input_range: &[f32], output_range: &[f32], extrapolation: Extrapolation) -> f32 {
    let n = input_range.len().min(output_range.len());
    match n {
        0 => return value,
        1 => return output_range[0],
        _ => {}
    }
    let (input, output) = (&input_range[..n], &output_range[..n]);
    if value.is_nan() {
        return output[0];
    }
    match locate(value, input, extrapolation) {
        Err(_) if extrapolation == Extrapolation::Identity => value,
        Err(edge) => output[edge],
        Ok((seg, t)) => {
            let (y0, y1) = (output[seg], output[seg + 1]);
            if t == 1.0 { y1 } else { y0 + (y1 - y0) * t }
        }
    }
}

/// Maps `value` from `input_range` onto `output_colors`, blending in premultiplied alpha.
/// [`Extrapolation::Identity`] behaves like [`Extrapolation::Clamp`]. An empty range returns
/// transparent.
///
/// ```rust
/// use nativeview_abi::ColorRgba;
/// use nativeview_motion::value::{interpolate_color, Extrapolation};
///
/// let red = ColorRgba::rgba(255, 0, 0, 255);
/// let clear = ColorRgba::rgba(0, 0, 255, 0);
/// let half = interpolate_color(0.5, &[0.0, 1.0], &[red, clear], Extrapolation::Clamp);
/// // Premultiplied blending keeps the hue of the opaque endpoint while fading out.
/// assert_eq!(half, ColorRgba::rgba(255, 0, 0, 128));
/// ```
pub fn interpolate_color(
    value: f32,
    input_range: &[f32],
    output_colors: &[ColorRgba],
    extrapolation: Extrapolation,
) -> ColorRgba {
    let n = input_range.len().min(output_colors.len());
    match n {
        0 => return ColorRgba::TRANSPARENT,
        1 => return output_colors[0],
        _ => {}
    }
    let (input, output) = (&input_range[..n], &output_colors[..n]);
    if value.is_nan() {
        return output[0];
    }
    let extrapolation = match extrapolation {
        Extrapolation::Identity => Extrapolation::Clamp,
        other => other,
    };
    match locate(value, input, extrapolation) {
        Err(edge) => output[edge],
        Ok((seg, t)) => premultiplied_lerp(output[seg], output[seg + 1], t),
    }
}

/// Premultiplied-alpha blend of `a -> b` at `t` (extrapolates for `t` outside `[0, 1]`, clamping
/// every channel); exact at `t == 0` and `t == 1`.
pub(crate) fn premultiplied_lerp(a: ColorRgba, b: ColorRgba, t: f32) -> ColorRgba {
    if t == 0.0 || a == b {
        return a;
    }
    if t == 1.0 {
        return b;
    }
    let a0 = f32::from(a.a) / 255.0;
    let a1 = f32::from(b.a) / 255.0;
    let alpha = (a0 + (a1 - a0) * t).clamp(0.0, 1.0);
    if alpha <= 1e-6 {
        return ColorRgba::TRANSPARENT;
    }
    let channel = |c0: u8, c1: u8| {
        let p0 = f32::from(c0) * a0;
        let p1 = f32::from(c1) * a1;
        ((p0 + (p1 - p0) * t) / alpha).round().clamp(0.0, 255.0) as u8
    };
    ColorRgba::rgba(
        channel(a.r, b.r),
        channel(a.g, b.g),
        channel(a.b, b.b),
        (alpha * 255.0).round() as u8,
    )
}

/// Copies up to [`MAX_INTERPOLATE_STOPS`] leading pairs of `src` into a fixed array.
#[inline]
fn fill<T: Copy, const N: usize>(dst: &mut [T; N], src: &[T]) {
    for (d, s) in dst.iter_mut().zip(src) {
        *d = *s;
    }
}

/// Inline scalar [`interpolate`] table (up to [`MAX_INTERPOLATE_STOPS`] breakpoints).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InterpolateLut {
    input: [f32; MAX_INTERPOLATE_STOPS],
    output: [f32; MAX_INTERPOLATE_STOPS],
    len: u8,
    extrapolation: Extrapolation,
}

impl InterpolateLut {
    /// Builds a table from the leading `min(input.len(), output.len(), 8)` pairs.
    pub fn new(input: &[f32], output: &[f32], extrapolation: Extrapolation) -> Self {
        let len = input.len().min(output.len()).min(MAX_INTERPOLATE_STOPS);
        debug_assert!(input.len().min(output.len()) <= MAX_INTERPOLATE_STOPS, "InterpolateLut holds at most 8 stops");
        let mut lut = Self {
            input: [0.0; MAX_INTERPOLATE_STOPS],
            output: [0.0; MAX_INTERPOLATE_STOPS],
            len: len as u8,
            extrapolation,
        };
        fill(&mut lut.input, &input[..len]);
        fill(&mut lut.output, &output[..len]);
        lut
    }

    /// The input breakpoints.
    #[inline]
    pub fn input(&self) -> &[f32] {
        &self.input[..usize::from(self.len)]
    }

    /// The output values.
    #[inline]
    pub fn output(&self) -> &[f32] {
        &self.output[..usize::from(self.len)]
    }

    /// The extrapolation mode.
    #[inline]
    pub const fn extrapolation(&self) -> Extrapolation {
        self.extrapolation
    }

    /// Maps `value` through the table.
    #[inline]
    pub fn eval(&self, value: f32) -> f32 {
        interpolate(value, self.input(), self.output(), self.extrapolation)
    }
}

/// Inline [`interpolate_color`] table (up to [`MAX_INTERPOLATE_STOPS`] breakpoints).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColorLut {
    input: [f32; MAX_INTERPOLATE_STOPS],
    output: [ColorRgba; MAX_INTERPOLATE_STOPS],
    len: u8,
    extrapolation: Extrapolation,
}

impl ColorLut {
    /// Builds a table from the leading `min(input.len(), colors.len(), 8)` pairs.
    pub fn new(input: &[f32], colors: &[ColorRgba], extrapolation: Extrapolation) -> Self {
        let len = input.len().min(colors.len()).min(MAX_INTERPOLATE_STOPS);
        debug_assert!(input.len().min(colors.len()) <= MAX_INTERPOLATE_STOPS, "ColorLut holds at most 8 stops");
        let mut lut = Self {
            input: [0.0; MAX_INTERPOLATE_STOPS],
            output: [ColorRgba::TRANSPARENT; MAX_INTERPOLATE_STOPS],
            len: len as u8,
            extrapolation,
        };
        fill(&mut lut.input, &input[..len]);
        fill(&mut lut.output, &colors[..len]);
        lut
    }

    /// The input breakpoints.
    #[inline]
    pub fn input(&self) -> &[f32] {
        &self.input[..usize::from(self.len)]
    }

    /// The output colors.
    #[inline]
    pub fn output(&self) -> &[ColorRgba] {
        &self.output[..usize::from(self.len)]
    }

    /// Maps `value` through the table.
    #[inline]
    pub fn eval(&self, value: f32) -> ColorRgba {
        interpolate_color(value, self.input(), self.output(), self.extrapolation)
    }
}
