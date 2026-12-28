//! Flat `FlatResource` codec for CSS `mask-image` + `mask-mode` (`nv.res.mask_image`,
//! `Visual::mask_image`) with zero-copy borrowed views over `ResourceStore`'s `u32` slab.

mod cutout;
pub use cutout::{CutoutShapesIter, CutoutShapesView};

use std::sync::Arc;

use nativeview_abi::{
    Key64, NV_MASK_CUTOUT_FLAG_CLIP_TO_BOX, NV_MASK_IMAGE_TAG_CONIC, NV_MASK_IMAGE_TAG_CUTOUT,
    NV_MASK_IMAGE_TAG_IMAGE, NV_MASK_IMAGE_TAG_LINEAR, NV_MASK_IMAGE_TAG_RADIAL,
    NV_MASK_MODE_LUMINANCE,
};
use nativeview_codec::{
    FlatHeaderField, FlatRecordDesc, FlatRecordField, FlatRecordHeader, FlatRecordList,
    FlatRecordRules, FlatRecordShape, FlatRecordStr, FlatRecordTail, FlatStrPolicy, FloatConstraint,
    flat_record_words, resource_uri_allowed, write_flat_op_str_words,
};
use nativeview_store::{FlatResource, ValidatedWords, words_as_le_bytes};

use crate::paint::{stops_are_normalized, GradientStop};
use crate::shape::BoxShape;

use super::GradientStopsView;
use cutout::{CUTOUT, CUTOUT_MAX_WORDS, validate_cutout_slices, write_cutout};

/// CSS `mask-mode` (`alpha` vs `luminance`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, nativeview_abi::ReprEnum)]
pub enum MaskMode {
    /// Mask opacity comes from the mask image's alpha channel (`mask-mode: alpha`, default).
    #[default]
    Alpha = 0,
    /// Mask opacity comes from Rec. 709 luminance × alpha (`mask-mode: luminance`).
    Luminance = 1,
}

/// Mask image source payload carried inside [`MaskImage`].
#[derive(Debug, Clone, PartialEq)]
pub enum MaskImageKind {
    /// Linear gradient mask (`angle_deg` clockwise from 12 o'clock; `180.0` = top to bottom).
    Linear {
        /// Clockwise gradient direction angle in degrees.
        angle_deg: f32,
        /// Monotonic normalized color stops (`2..=4096`, offsets in `[0.0, 1.0]`).
        stops: Arc<[GradientStop]>,
    },
    /// Elliptical radial gradient mask with normalized center and half-extent radii.
    Radial {
        /// Normalized horizontal center (`0.5` = box center).
        cx: f32,
        /// Normalized vertical center (`0.5` = box center).
        cy: f32,
        /// Normalized horizontal radius relative to box half-width (finite, `>= 0.0`).
        rx: f32,
        /// Normalized vertical radius relative to box half-height (finite, `>= 0.0`).
        ry: f32,
        /// Monotonic normalized color stops (`2..=4096`, offsets in `[0.0, 1.0]`).
        stops: Arc<[GradientStop]>,
    },
    /// Conic (sweep) gradient mask matching CSS `conic-gradient` clockwise from 12 o'clock.
    Conic {
        /// Normalized horizontal center (off-box centers allowed).
        cx: f32,
        /// Normalized vertical center (off-box centers allowed).
        cy: f32,
        /// Starting angle in radians clockwise from 12 o'clock.
        start_angle_rad: f32,
        /// Monotonic normalized color stops (`2..=4096`, offsets in `[0.0, 1.0]`).
        stops: Arc<[GradientStop]>,
    },
    /// Self-contained validated UTF-8 URI or asset path (`mask-image: url("...")`).
    Image {
        /// Validated URI/asset string (`1..=4096` bytes, no control or CSS-breakout chars).
        uri: Arc<str>,
    },
    /// Subtractive shape cutout mask punching `1..=64` [`BoxShape`] holes out of the node.
    Cutout {
        /// One or more non-`None` [`BoxShape`] holes in box-local coordinates.
        shapes: Arc<[BoxShape]>,
        /// When `true`, also clips paint and hit-testing to the node's border box. When `false`
        /// (default), preserves outer rings and outlines while punching holes through them.
        clip_to_box: bool,
    },
}

/// Owned CSS `mask-image` + `mask-mode` specification.
#[derive(Debug, Clone, PartialEq)]
pub struct MaskImage {
    /// Mask channel interpretation (`Alpha` or `Luminance`).
    pub mode: MaskMode,
    /// Mask source geometry or URI.
    pub kind: MaskImageKind,
}

impl MaskImage {
    /// Constructs a linear gradient mask with default [`MaskMode::Alpha`].
    pub fn linear(angle_deg: f32, stops: impl Into<Arc<[GradientStop]>>) -> Self {
        Self {
            mode: MaskMode::Alpha,
            kind: MaskImageKind::Linear {
                angle_deg,
                stops: stops.into(),
            },
        }
    }

    /// Constructs a radial gradient mask with default [`MaskMode::Alpha`].
    pub fn radial(cx: f32, cy: f32, rx: f32, ry: f32, stops: impl Into<Arc<[GradientStop]>>) -> Self {
        Self {
            mode: MaskMode::Alpha,
            kind: MaskImageKind::Radial {
                cx,
                cy,
                rx,
                ry,
                stops: stops.into(),
            },
        }
    }

    /// Constructs a conic gradient mask (start angle in radians clockwise from 12 o'clock).
    pub fn conic(
        cx: f32,
        cy: f32,
        start_angle_rad: f32,
        stops: impl Into<Arc<[GradientStop]>>,
    ) -> Self {
        Self {
            mode: MaskMode::Alpha,
            kind: MaskImageKind::Conic {
                cx,
                cy,
                start_angle_rad,
                stops: stops.into(),
            },
        }
    }

    /// Constructs a conic gradient mask from a start angle in degrees.
    pub fn conic_deg(
        cx: f32,
        cy: f32,
        start_angle_deg: f32,
        stops: impl Into<Arc<[GradientStop]>>,
    ) -> Self {
        Self::conic(cx, cy, start_angle_deg.to_radians(), stops)
    }

    /// Constructs a URI/asset image mask with default [`MaskMode::Alpha`].
    pub fn image(uri: impl Into<Arc<str>>) -> Self {
        Self {
            mode: MaskMode::Alpha,
            kind: MaskImageKind::Image { uri: uri.into() },
        }
    }

    /// Constructs a subtractive cutout mask (`clip_to_box: false` — preserves outer rings/outlines).
    pub fn cutout(shapes: impl Into<Arc<[BoxShape]>>) -> Self {
        Self {
            mode: MaskMode::Alpha,
            kind: MaskImageKind::Cutout {
                shapes: shapes.into(),
                clip_to_box: false,
            },
        }
    }

    /// Constructs a subtractive cutout mask that also clips to the node's border box (`clip_to_box: true`).
    pub fn cutout_clipped(shapes: impl Into<Arc<[BoxShape]>>) -> Self {
        Self {
            mode: MaskMode::Alpha,
            kind: MaskImageKind::Cutout {
                shapes: shapes.into(),
                clip_to_box: true,
            },
        }
    }

    /// Constructs a single-shape subtractive cutout mask (`clip_to_box: false`).
    pub fn cutout_one(shape: BoxShape) -> Self {
        Self::cutout([shape])
    }

    /// Returns a copy of this mask using `mode`.
    #[inline]
    pub fn with_mode(mut self, mode: MaskMode) -> Self {
        self.mode = mode;
        self
    }

    /// Whether `uri` can be a mask source: at most 4096 UTF-8 bytes and
    /// [allowed](resource_uri_allowed) (no blank strings, CSS or markup breakouts, script or HTML
    /// schemes).
    pub fn is_valid_uri(uri: &str) -> bool {
        uri.len() <= MAX_URI_BYTES as usize && resource_uri_allowed(uri.as_bytes())
    }
}

/// Owned [`MaskImage`] wrapper stored as a flat `FlatResource` (`nv.res.mask_image`).
#[derive(Debug, Clone, PartialEq)]
pub struct MaskImageRes(pub MaskImage);

/// Zero-copy borrowed view over flat [`MaskImageRes`] words.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MaskImageView<'a> {
    /// Linear gradient mask.
    Linear {
        /// Mask channel interpretation.
        mode: MaskMode,
        /// Clockwise gradient direction angle in degrees.
        angle_deg: f32,
        /// Borrowed gradient color stops.
        stops: GradientStopsView<'a>,
    },
    /// Radial gradient mask.
    Radial {
        /// Mask channel interpretation.
        mode: MaskMode,
        /// Normalized horizontal center.
        cx: f32,
        /// Normalized vertical center.
        cy: f32,
        /// Normalized horizontal radius relative to box half-width.
        rx: f32,
        /// Normalized vertical radius relative to box half-height.
        ry: f32,
        /// Borrowed gradient color stops.
        stops: GradientStopsView<'a>,
    },
    /// Conic (sweep) gradient mask.
    Conic {
        /// Mask channel interpretation.
        mode: MaskMode,
        /// Normalized horizontal center.
        cx: f32,
        /// Normalized vertical center.
        cy: f32,
        /// Starting angle in radians clockwise from 12 o'clock.
        start_angle_rad: f32,
        /// Borrowed gradient color stops.
        stops: GradientStopsView<'a>,
    },
    /// URI/asset image mask referencing raw validated UTF-8 bytes inside the word slab.
    Image {
        /// Mask channel interpretation.
        mode: MaskMode,
        /// Borrowed validated UTF-8 URI string.
        uri: &'a str,
    },
    /// Subtractive shape cutout mask carrying `1..=64` zero-copy [`BoxShapeView`] holes.
    Cutout {
        /// Mask channel interpretation.
        mode: MaskMode,
        /// Whether paint and hit-testing are also clipped to the node's border box.
        clip_to_box: bool,
        /// Zero-copy view over the cutout shapes.
        shapes: CutoutShapesView<'a>,
    },
}

impl MaskImageView<'_> {
    /// Returns the [`MaskMode`] of this mask view.
    #[inline(always)]
    pub const fn mode(self) -> MaskMode {
        match self {
            Self::Linear { mode, .. }
            | Self::Radial { mode, .. }
            | Self::Conic { mode, .. }
            | Self::Image { mode, .. }
            | Self::Cutout { mode, .. } => mode,
        }
    }

    /// Materializes an owned [`MaskImage`] from this borrowed view.
    pub fn to_owned(self) -> MaskImage {
        match self {
            Self::Linear {
                mode,
                angle_deg,
                stops,
            } => MaskImage {
                mode,
                kind: MaskImageKind::Linear {
                    angle_deg,
                    stops: stops.to_vec().into(),
                },
            },
            Self::Radial {
                mode,
                cx,
                cy,
                rx,
                ry,
                stops,
            } => MaskImage {
                mode,
                kind: MaskImageKind::Radial {
                    cx,
                    cy,
                    rx,
                    ry,
                    stops: stops.to_vec().into(),
                },
            },
            Self::Conic {
                mode,
                cx,
                cy,
                start_angle_rad,
                stops,
            } => MaskImage {
                mode,
                kind: MaskImageKind::Conic {
                    cx,
                    cy,
                    start_angle_rad,
                    stops: stops.to_vec().into(),
                },
            },
            Self::Image { mode, uri } => MaskImage {
                mode,
                kind: MaskImageKind::Image { uri: Arc::from(uri) },
            },
            Self::Cutout { mode, clip_to_box, shapes } => MaskImage {
                mode,
                kind: MaskImageKind::Cutout {
                    shapes: shapes.to_vec().into(),
                    clip_to_box,
                },
            },
        }
    }
}

/// Bounds of a gradient mask's stop count.
const MIN_STOPS: u32 = 2;
const MAX_STOPS: u32 = 4096;
/// Largest accepted URI in UTF-8 bytes.
const MAX_URI_BYTES: u32 = 4096;

const STOP_COUNT: FlatRecordField = FlatRecordField::u32_in("stop_count", MIN_STOPS, MAX_STOPS);
const STOPS: FlatRecordTail = FlatRecordTail::List(FlatRecordList {
    name: "stop",
    item: "MaskStop",
    count: "stop_count",
    offset: None,
    fields: &[
        FlatRecordField::f32("offset", FloatConstraint::Finite).within(0.0, 1.0).non_decreasing(),
        FlatRecordField::color("color"),
    ],
});
/// Normalized center; it may lie outside the box.
const CX: FlatRecordField = FlatRecordField::f32("cx", FloatConstraint::Finite);
const CY: FlatRecordField = FlatRecordField::f32("cy", FloatConstraint::Finite);

const LINEAR: FlatRecordShape = FlatRecordShape {
    name: "Linear",
    tag: NV_MASK_IMAGE_TAG_LINEAR,
    fields: &[FlatRecordField::f32("angle_deg", FloatConstraint::Finite), STOP_COUNT],
    tail: STOPS,
};
const RADIAL: FlatRecordShape = FlatRecordShape {
    name: "Radial",
    tag: NV_MASK_IMAGE_TAG_RADIAL,
    fields: &[
        CX,
        CY,
        FlatRecordField::f32("rx", FloatConstraint::NonNegative),
        FlatRecordField::f32("ry", FloatConstraint::NonNegative),
        STOP_COUNT,
    ],
    tail: STOPS,
};
const CONIC: FlatRecordShape = FlatRecordShape {
    name: "Conic",
    tag: NV_MASK_IMAGE_TAG_CONIC,
    fields: &[CX, CY, FlatRecordField::f32("start_angle_rad", FloatConstraint::Finite), STOP_COUNT],
    tail: STOPS,
};
const IMAGE: FlatRecordShape = FlatRecordShape {
    name: "Image",
    tag: NV_MASK_IMAGE_TAG_IMAGE,
    fields: &[],
    tail: FlatRecordTail::Str(FlatRecordStr {
        name: "uri",
        max_bytes: MAX_URI_BYTES,
        policy: Some(FlatStrPolicy::ResourceUri),
    }),
};

const MODE_SHIFT: u32 = 8;

/// Layout and rules of `nv.res.mask_image`: the source of [`MaskImageRes::validate`] and of every
/// host's generated reader.
///
/// - Header: tag in bits `0..8`, [`MaskMode`] in bits `8..16`, the rest `0`.
/// - `Linear`: `angle_deg`, clockwise (`180.0`: top to bottom).
/// - `Radial`: `cx`, `cy` relative to the box (`0.5`: center); `rx`, `ry` relative to half its size.
/// - `Conic`: `cx`, `cy`; `start_angle_rad`, clockwise from 12 o'clock.
/// - `Image`: `uri` ([`MaskImage::is_valid_uri`]).
/// - `Cutout`: `cutout_flags` (bit 0 = `clip_to_box`), `cutout_count` (`1..=64`), monotonic
///   `end_words[0..N]`, and concatenated `nv.res.box_shape` word slices.
pub const MASK_IMAGE_RECORD: FlatRecordDesc = FlatRecordDesc {
    name: "MaskImage",
    kind_name: "nv.res.mask_image",
    header: Some(FlatRecordHeader {
        tag_bits: 8,
        fields: &[FlatHeaderField { name: "mode", shift: MODE_SHIFT, bits: 8, max: NV_MASK_MODE_LUMINANCE }],
    }),
    shapes: &[LINEAR, RADIAL, CONIC, IMAGE, CUTOUT],
    host_encoder: false,
};
static RULES: FlatRecordRules = MASK_IMAGE_RECORD.rules();

pub(super) fn header_word(shape: &FlatRecordShape, mode: MaskMode) -> u32 {
    shape.tag | u32::from(mode as u8) << MODE_SHIFT
}

/// Appends a gradient `shape`; nothing is reserved or written when a value is not acceptable.
fn write_gradient(
    out: &mut Vec<u32>,
    shape: &FlatRecordShape,
    mode: MaskMode,
    params: &[f32],
    stops: &[GradientStop],
) -> bool {
    let count = u32::try_from(stops.len()).unwrap_or(u32::MAX);
    if !params.iter().zip(shape.fields).all(|(v, f)| f.accepts(v.to_bits()))
        || !STOP_COUNT.accepts(count)
        || !stops_are_normalized(stops)
    {
        return false;
    }
    out.reserve(2 + params.len() + stops.len() * 2);
    out.push(header_word(shape, mode));
    out.extend(params.iter().map(|v| v.to_bits()));
    out.push(count);
    out.extend(stops.iter().flat_map(|s| [s.offset.to_bits(), s.color.to_u32()]));
    true
}

const GRADIENT_MAX_WORDS: usize = 1 + flat_record_words(RADIAL.fields) + MAX_STOPS as usize * 2;

impl MaskImageRes {
    /// Words of the largest valid payload.
    pub const MAX_WORDS: usize =
        if CUTOUT_MAX_WORDS > GRADIENT_MAX_WORDS { CUTOUT_MAX_WORDS } else { GRADIENT_MAX_WORDS };
}

impl FlatResource for MaskImageRes {
    const KIND: Key64 = Key64::of(MASK_IMAGE_RECORD.kind_name);
    type View<'a> = MaskImageView<'a>;

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        let start = out.len();
        let mode = self.0.mode;
        let written = match &self.0.kind {
            MaskImageKind::Linear { angle_deg, stops } => write_gradient(out, &LINEAR, mode, &[*angle_deg], stops),
            MaskImageKind::Radial { cx, cy, rx, ry, stops } => {
                write_gradient(out, &RADIAL, mode, &[*cx, *cy, *rx, *ry], stops)
            }
            MaskImageKind::Conic { cx, cy, start_angle_rad, stops } => {
                write_gradient(out, &CONIC, mode, &[*cx, *cy, *start_angle_rad], stops)
            }
            MaskImageKind::Image { uri } => {
                MaskImage::is_valid_uri(uri) && {
                    out.push(header_word(&IMAGE, mode));
                    write_flat_op_str_words(out, uri, MAX_URI_BYTES)
                }
            }
            MaskImageKind::Cutout { shapes, clip_to_box } => {
                write_cutout(out, mode, shapes, *clip_to_box)
            }
        };
        debug_assert!(!written || Self::validate(&out[start..]));
        written
    }

    fn validate(words: &[u32]) -> bool {
        if !RULES.accept(words, words_as_le_bytes) {
            return false;
        }
        if (words[0] & 0xFF) == NV_MASK_IMAGE_TAG_CUTOUT {
            return validate_cutout_slices(words);
        }
        true
    }

    #[inline]
    fn view(words: ValidatedWords<'_, Self>) -> MaskImageView<'_> {
        let raw = words.as_slice();
        let [header, body @ ..] = raw else {
            return MaskImageView::Image { mode: MaskMode::Alpha, uri: "" };
        };
        let mode = if header >> MODE_SHIFT == NV_MASK_MODE_LUMINANCE { MaskMode::Luminance } else { MaskMode::Alpha };
        let f = |w: &u32| f32::from_bits(*w);
        match (header & 0xFF, body) {
            (NV_MASK_IMAGE_TAG_LINEAR, [angle_deg, _, stops @ ..]) => {
                MaskImageView::Linear { mode, angle_deg: f(angle_deg), stops: GradientStopsView(stops) }
            }
            (NV_MASK_IMAGE_TAG_RADIAL, [cx, cy, rx, ry, _, stops @ ..]) => MaskImageView::Radial {
                mode,
                cx: f(cx),
                cy: f(cy),
                rx: f(rx),
                ry: f(ry),
                stops: GradientStopsView(stops),
            },
            (NV_MASK_IMAGE_TAG_CONIC, [cx, cy, start_angle_rad, _, stops @ ..]) => MaskImageView::Conic {
                mode,
                cx: f(cx),
                cy: f(cy),
                start_angle_rad: f(start_angle_rad),
                stops: GradientStopsView(stops),
            },
            (NV_MASK_IMAGE_TAG_IMAGE, [byte_len, text @ ..]) => {
                let utf8 = &nativeview_store::words_as_le_bytes(text)[..*byte_len as usize];
                // SAFETY: `ValidatedWords<MaskImageRes>` proves `validate` accepted these words,
                // which checks that the `byte_len` bytes after the length are UTF-8.
                let uri = unsafe { core::str::from_utf8_unchecked(utf8) };
                MaskImageView::Image { mode, uri }
            }
            (NV_MASK_IMAGE_TAG_CUTOUT, [flags, count, ..]) => MaskImageView::Cutout {
                mode,
                clip_to_box: (*flags & NV_MASK_CUTOUT_FLAG_CLIP_TO_BOX) != 0,
                shapes: CutoutShapesView {
                    record: raw,
                    table_words: 3,
                    count: *count as usize,
                },
            },
            _ => MaskImageView::Image { mode, uri: "" },
        }
    }
}
