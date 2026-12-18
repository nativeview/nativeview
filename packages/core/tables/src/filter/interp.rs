//! Filter list interpolation (Filter Effects Module Level 1 §14.1).

use nativeview_abi::ColorRgba;

use crate::paint::lerp_color_premul;

use super::{Filter, FilterList};

#[inline]
fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

impl Filter {
    /// Interpolates two functions of the same kind (`None` for different kinds). Numbers and
    /// lengths mix linearly (`t` may extrapolate); hue angles mix linearly without wrapping;
    /// shadow colors mix in premultiplied RGBA like CSS; matrices mix per element.
    #[must_use]
    pub fn interpolate(&self, to: &Self, t: f32) -> Option<Self> {
        use Filter::*;
        Some(match (*self, *to) {
            (Blur(a), Blur(b)) => Blur(mix(a, b, t)),
            (Brightness(a), Brightness(b)) => Brightness(mix(a, b, t)),
            (Contrast(a), Contrast(b)) => Contrast(mix(a, b, t)),
            (Grayscale(a), Grayscale(b)) => Grayscale(mix(a, b, t)),
            (HueRotate(a), HueRotate(b)) => HueRotate(mix(a, b, t)),
            (Invert(a), Invert(b)) => Invert(mix(a, b, t)),
            (Opacity(a), Opacity(b)) => Opacity(mix(a, b, t)),
            (Saturate(a), Saturate(b)) => Saturate(mix(a, b, t)),
            (Sepia(a), Sepia(b)) => Sepia(mix(a, b, t)),
            (
                DropShadow { x: x0, y: y0, blur: b0, spread: s0, color: c0 },
                DropShadow { x: x1, y: y1, blur: b1, spread: s1, color: c1 },
            ) => DropShadow {
                x: mix(x0, x1, t),
                y: mix(y0, y1, t),
                blur: mix(b0, b1, t),
                spread: mix(s0, s1, t),
                color: lerp_color_premul(ColorRgba::from(c0), ColorRgba::from(c1), t).into(),
            },
            (Matrix(a), Matrix(b)) => Matrix(a.lerp(&b, t)),
            (Dilate { x: x0, y: y0 }, Dilate { x: x1, y: y1 }) => Dilate { x: mix(x0, x1, t), y: mix(y0, y1, t) },
            (Erode { x: x0, y: y0 }, Erode { x: x1, y: y1 }) => Erode { x: mix(x0, x1, t), y: mix(y0, y1, t) },
            (DirectionalBlur { angle: a0, blur: b0 }, DirectionalBlur { angle: a1, blur: b1 }) => {
                DirectionalBlur { angle: mix(a0, a1, t), blur: mix(b0, b1, t) }
            }
            _ => return None,
        })
    }
}

impl FilterList {
    /// Whether `self` and `to` interpolate: their functions have the same kinds up to the shorter
    /// list's length (`none` is the empty list).
    #[must_use]
    pub fn interpolates_with(&self, to: &Self) -> bool {
        self.as_slice().iter().zip(to.as_slice()).all(|(a, b)| a.kind() == b.kind())
    }

    /// The list at progress `t` from `self` to `to` (Filter Effects §14.1): pairwise when the kinds
    /// match index by index; when one list is shorter and its kinds match the other's prefix, it is
    /// padded with the other's remaining functions at their initial values for interpolation
    /// ([`super::FilterKind::identity`]); otherwise `None` (discrete, the transition does not
    /// run). `t` outside `0..=1` extrapolates. Zero allocations.
    #[must_use]
    pub fn interpolate(&self, to: &Self, t: f32) -> Option<Self> {
        if !self.interpolates_with(to) {
            return None;
        }
        let (a, b) = (self.as_slice(), to.as_slice());
        let n = a.len().max(b.len());
        let mut out = Self::NONE.with_material_hint(if t < 0.5 { self.material_hint() } else { to.material_hint() });
        for i in 0..n {
            let (from, end) = match (a.get(i), b.get(i)) {
                (Some(x), Some(y)) => (*x, *y),
                (Some(x), None) => (*x, x.identity_like()),
                (None, Some(y)) => (y.identity_like(), *y),
                (None, None) => unreachable!("i < max(len)"),
            };
            out.push(from.interpolate(&end, t)?);
        }
        Some(out)
    }
}
