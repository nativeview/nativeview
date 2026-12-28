//! [`Filter`] functions and the bounded inline [`FilterList`].

use nativeview_store::Rgba;

use super::ColorMatrix;

/// One filter function. Lengths are logical pixels; `blur` and the drop-shadow `blur` are a
/// Gaussian standard deviation (CSS `blur(<length>)`, `drop-shadow(x y <deviation> color)`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Filter {
    /// `blur(<length>)`.
    Blur(f32),
    /// `brightness(<number>)` (`1` = unchanged).
    Brightness(f32),
    /// `contrast(<number>)` (`1` = unchanged).
    Contrast(f32),
    /// `grayscale(<number>)` (`0..=1`).
    Grayscale(f32),
    /// `hue-rotate(<angle>)` in degrees, not normalized.
    HueRotate(f32),
    /// `invert(<number>)` (`0..=1`).
    Invert(f32),
    /// `opacity(<number>)` (`0..=1`).
    Opacity(f32),
    /// `saturate(<number>)` (`1` = unchanged).
    Saturate(f32),
    /// `sepia(<number>)` (`0..=1`).
    Sepia(f32),
    /// `drop-shadow(x y blur color)`, plus a `spread` that grows (`> 0`) or shrinks (`< 0`) the
    /// silhouette before it is blurred (not in CSS `drop-shadow()`; a spread with a zero offset and
    /// blur in a solid color is a die-cut "sticker" outline).
    DropShadow {
        /// Horizontal offset.
        x: f32,
        /// Vertical offset.
        y: f32,
        /// Gaussian standard deviation (`>= 0`).
        blur: f32,
        /// Silhouette growth in logical pixels (morphological dilate `> 0`, erode `< 0`).
        spread: f32,
        /// Straight shadow color.
        color: Rgba,
    },
    /// An arbitrary 4×5 color matrix (`feColorMatrix`), not a CSS function.
    Matrix(ColorMatrix),
    /// Morphological dilate (`feMorphology operator="dilate"`): every pixel takes the maximum of
    /// its `x` by `y` radius neighborhood, growing shapes.
    Dilate {
        /// Horizontal radius (`>= 0`).
        x: f32,
        /// Vertical radius (`>= 0`).
        y: f32,
    },
    /// Morphological erode (`feMorphology operator="erode"`): the neighborhood minimum, shrinking
    /// shapes.
    Erode {
        /// Horizontal radius (`>= 0`).
        x: f32,
        /// Vertical radius (`>= 0`).
        y: f32,
    },
    /// A one-dimensional Gaussian blur along `angle` (motion blur).
    DirectionalBlur {
        /// Direction in degrees (`0` = horizontal, `90` = vertical).
        angle: f32,
        /// Standard deviation along the direction (`>= 0`).
        blur: f32,
    },
}

/// The type of a [`Filter`], in Tailwind's composition order (`blur, brightness, contrast,
/// grayscale, hue-rotate, invert, opacity, saturate, sepia, drop-shadow`), then the non-CSS
/// functions (matrix, dilate, erode, directional blur).
///
/// The discriminant is the resource word tag (`FilterKind::try_from_u32`).
#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, nativeview_abi::ReprEnum)]
pub enum FilterKind {
    /// [`Filter::Blur`].
    Blur = 1,
    /// [`Filter::Brightness`].
    Brightness = 2,
    /// [`Filter::Contrast`].
    Contrast = 3,
    /// [`Filter::Grayscale`].
    Grayscale = 4,
    /// [`Filter::HueRotate`].
    HueRotate = 5,
    /// [`Filter::Invert`].
    Invert = 6,
    /// [`Filter::Opacity`].
    Opacity = 7,
    /// [`Filter::Saturate`].
    Saturate = 8,
    /// [`Filter::Sepia`].
    Sepia = 9,
    /// [`Filter::DropShadow`].
    DropShadow = 10,
    /// [`Filter::Matrix`].
    Matrix = 11,
    /// [`Filter::Dilate`].
    Dilate = 12,
    /// [`Filter::Erode`].
    Erode = 13,
    /// [`Filter::DirectionalBlur`].
    DirectionalBlur = 14,
}

impl FilterKind {
    /// The function's initial value for interpolation (Filter Effects §6): its identity.
    #[inline]
    pub const fn identity(self) -> Filter {
        match self {
            Self::Blur => Filter::Blur(0.0),
            Self::Brightness => Filter::Brightness(1.0),
            Self::Contrast => Filter::Contrast(1.0),
            Self::Grayscale => Filter::Grayscale(0.0),
            Self::HueRotate => Filter::HueRotate(0.0),
            Self::Invert => Filter::Invert(0.0),
            Self::Opacity => Filter::Opacity(1.0),
            Self::Saturate => Filter::Saturate(1.0),
            Self::Sepia => Filter::Sepia(0.0),
            Self::DropShadow => Filter::DropShadow { x: 0.0, y: 0.0, blur: 0.0, spread: 0.0, color: Rgba::TRANSPARENT },
            Self::Matrix => Filter::Matrix(ColorMatrix::IDENTITY),
            Self::Dilate => Filter::Dilate { x: 0.0, y: 0.0 },
            Self::Erode => Filter::Erode { x: 0.0, y: 0.0 },
            Self::DirectionalBlur => Filter::DirectionalBlur { angle: 0.0, blur: 0.0 },
        }
    }
}

use nativeview_abi::num::finite_or_f32 as finite_or;

impl Filter {
    /// This function's [`FilterKind`].
    #[inline]
    pub const fn kind(&self) -> FilterKind {
        match self {
            Self::Blur(_) => FilterKind::Blur,
            Self::Brightness(_) => FilterKind::Brightness,
            Self::Contrast(_) => FilterKind::Contrast,
            Self::Grayscale(_) => FilterKind::Grayscale,
            Self::HueRotate(_) => FilterKind::HueRotate,
            Self::Invert(_) => FilterKind::Invert,
            Self::Opacity(_) => FilterKind::Opacity,
            Self::Saturate(_) => FilterKind::Saturate,
            Self::Sepia(_) => FilterKind::Sepia,
            Self::DropShadow { .. } => FilterKind::DropShadow,
            Self::Matrix(_) => FilterKind::Matrix,
            Self::Dilate { .. } => FilterKind::Dilate,
            Self::Erode { .. } => FilterKind::Erode,
            Self::DirectionalBlur { .. } => FilterKind::DirectionalBlur,
        }
    }

    /// The initial value for interpolation against `self`: its kind's identity, keeping a
    /// directional blur's angle so padding only fades the blur in or out.
    #[inline]
    #[must_use]
    pub fn identity_like(&self) -> Self {
        match *self {
            Self::DirectionalBlur { angle, .. } => Self::DirectionalBlur { angle, blur: 0.0 },
            _ => self.kind().identity(),
        }
    }

    /// Whether this function leaves its input unchanged (equals [`Self::identity_like`]).
    #[inline]
    pub fn is_identity(&self) -> bool {
        *self == self.identity_like()
    }

    /// The value a renderer uses: non-finite values become the identity, `blur`, `directional-blur`
    /// and shadow deviation clamp to `0..=MAX_FILTER_BLUR_SIGMA`, morphology / shadow spread radii
    /// clamp to `MAX_FILTER_MORPHOLOGY_RADIUS`, `brightness`/`contrast`/`saturate` floor at `0`,
    /// and `grayscale`/`invert`/`opacity`/`sepia` clamp to `0..=1`. `hue-rotate` is kept as is.
    #[must_use]
    pub fn sanitized(self) -> Self {
        let unit = |v: f32, id: f32| finite_or(v, id).clamp(0.0, 1.0);
        let pos = |v: f32, id: f32| finite_or(v, id).max(0.0);
        let sigma = |v: f32| finite_or(v, 0.0).clamp(0.0, MAX_FILTER_BLUR_SIGMA);
        let morph = |v: f32| finite_or(v, 0.0).clamp(0.0, MAX_FILTER_MORPHOLOGY_RADIUS);
        match self {
            Self::Blur(v) => Self::Blur(sigma(v)),
            Self::Brightness(v) => Self::Brightness(pos(v, 1.0)),
            Self::Contrast(v) => Self::Contrast(pos(v, 1.0)),
            Self::Saturate(v) => Self::Saturate(pos(v, 1.0)),
            Self::Grayscale(v) => Self::Grayscale(unit(v, 0.0)),
            Self::Invert(v) => Self::Invert(unit(v, 0.0)),
            Self::Opacity(v) => Self::Opacity(unit(v, 1.0)),
            Self::Sepia(v) => Self::Sepia(unit(v, 0.0)),
            Self::HueRotate(v) => Self::HueRotate(finite_or(v, 0.0)),
            Self::DropShadow { x, y, blur, spread, color } => Self::DropShadow {
                x: finite_or(x, 0.0),
                y: finite_or(y, 0.0),
                blur: sigma(blur),
                spread: finite_or(spread, 0.0)
                    .clamp(-MAX_FILTER_MORPHOLOGY_RADIUS, MAX_FILTER_MORPHOLOGY_RADIUS),
                color,
            },
            Self::Matrix(m) => Self::Matrix(if m.is_finite() { m } else { ColorMatrix::IDENTITY }),
            Self::Dilate { x, y } => Self::Dilate { x: morph(x), y: morph(y) },
            Self::Erode { x, y } => Self::Erode { x: morph(x), y: morph(y) },
            Self::DirectionalBlur { angle, blur } => {
                Self::DirectionalBlur { angle: finite_or(angle, 0.0), blur: sigma(blur) }
            }
        }
    }

    /// The color matrix of a color function (`None` for `blur` and `drop-shadow`). Call on a
    /// [`Self::sanitized`] value.
    #[must_use]
    pub fn color_matrix(&self) -> Option<ColorMatrix> {
        Some(match *self {
            Self::Brightness(v) => ColorMatrix::brightness(v),
            Self::Contrast(v) => ColorMatrix::contrast(v),
            Self::Grayscale(v) => ColorMatrix::grayscale(v),
            Self::HueRotate(v) => ColorMatrix::hue_rotate(v),
            Self::Invert(v) => ColorMatrix::invert(v),
            Self::Opacity(v) => ColorMatrix::opacity(v),
            Self::Saturate(v) => ColorMatrix::saturate(v),
            Self::Sepia(v) => ColorMatrix::sepia(v),
            Self::Matrix(m) => m,
            Self::Blur(_)
            | Self::DropShadow { .. }
            | Self::Dilate { .. }
            | Self::Erode { .. }
            | Self::DirectionalBlur { .. } => return None,
        })
    }
}

/// An ordered list of up to [`FilterList::CAPACITY`] [`Filter`]s stored inline (`Copy`, no
/// heap), with an optional generic native material hint byte (`NV_BLUR_MATERIAL_*`, `0` = none)
/// for `backdrop-filter` presets. The empty list is `filter: none`.
#[derive(Clone, Copy, PartialEq)]
pub struct FilterList {
    len: u8,
    material_hint: u8,
    items: [Filter; Self::CAPACITY],
}

impl Default for FilterList {
    #[inline]
    fn default() -> Self {
        Self::NONE
    }
}

impl core::fmt::Debug for FilterList {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_list().entries(self.as_slice()).finish()
    }
}

/// Maximum blur / directional-blur / drop-shadow standard deviation (points) accepted by renderers.
pub const MAX_FILTER_BLUR_SIGMA: f32 = 256.0;

/// Maximum dilate / erode / drop-shadow spread radius (points) accepted by renderers.
pub const MAX_FILTER_MORPHOLOGY_RADIUS: f32 = 128.0;

impl FilterList {
    /// Maximum functions in one list, and so stages in one chain.
    pub const CAPACITY: usize = 8;

    /// The empty list (`none`).
    pub const NONE: Self = Self { len: 0, material_hint: 0, items: [Filter::Blur(0.0); Self::CAPACITY] };

    /// Raw native material hint byte (`0` = `NV_BLUR_MATERIAL_NONE`, `1..=NV_BLUR_MATERIAL_MAX`).
    #[inline]
    pub const fn material_hint(&self) -> u8 {
        self.material_hint
    }

    /// Returns `self` tagged with raw native material hint byte `hint` (`0` = none).
    #[inline]
    #[must_use]
    pub const fn with_material_hint(mut self, hint: u8) -> Self {
        self.material_hint = hint;
        self
    }

    /// A list of the first [`Self::CAPACITY`] functions of `filters`.
    #[must_use]
    pub fn from_slice(filters: &[Filter]) -> Self {
        let mut list = Self::NONE;
        for &f in filters {
            list.push(f);
        }
        list
    }

    /// The functions.
    #[inline]
    pub fn as_slice(&self) -> &[Filter] {
        &self.items[..self.len as usize]
    }

    /// The number of functions.
    #[inline]
    pub const fn len(&self) -> usize {
        self.len as usize
    }

    /// Whether the list is `none`.
    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Appends `filter`; returns `false` (and keeps the list) when it is full.
    pub fn push(&mut self, filter: Filter) -> bool {
        if self.len() == Self::CAPACITY {
            return false;
        }
        self.items[self.len()] = filter;
        self.len += 1;
        true
    }

    /// Sets the function of `filter`'s kind: replaces the first function of that kind, else
    /// inserts it before the first function of a later [`FilterKind`]. Lists built only through
    /// `upsert` are in Tailwind's slot order whatever order the calls come in, so two states built
    /// from the same helpers interpolate pairwise. Returns `false` when the list is full.
    pub fn upsert(&mut self, filter: Filter) -> bool {
        let kind = filter.kind();
        let len = self.len();
        if let Some(slot) = self.items[..len].iter_mut().find(|f| f.kind() == kind) {
            *slot = filter;
            return true;
        }
        if len == Self::CAPACITY {
            return false;
        }
        let at = self.as_slice().iter().position(|f| f.kind() > kind).unwrap_or(self.len());
        self.items.copy_within(at..len, at + 1);
        self.items[at] = filter;
        self.len += 1;
        true
    }

    /// `self` with `filter` [upserted](Self::upsert).
    #[inline]
    #[must_use]
    pub fn with(mut self, filter: Filter) -> Self {
        self.upsert(filter);
        self
    }

    /// Every function [`Filter::sanitized`].
    #[must_use]
    pub fn sanitized(mut self) -> Self {
        for f in &mut self.items[..self.len as usize] {
            *f = f.sanitized();
        }
        self
    }
}

impl<const N: usize> From<[Filter; N]> for FilterList {
    #[inline]
    fn from(filters: [Filter; N]) -> Self {
        Self::from_slice(&filters)
    }
}

impl FromIterator<Filter> for FilterList {
    fn from_iter<I: IntoIterator<Item = Filter>>(iter: I) -> Self {
        let mut list = Self::NONE;
        for f in iter {
            list.push(f);
        }
        list
    }
}
