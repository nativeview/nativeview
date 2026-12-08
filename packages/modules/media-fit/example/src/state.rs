//! Pure state, presets, and `nativeview-media-fit` evaluation shared across Skia desktop and Web.

use nativeview_abi::ColorRgba;
use nativeview_media_fit::{
    ImageFit, ImagePlacement, ImageSampling, ResolvedSampling, compute_matrix_sampling_flags,
    compute_placement, compute_placement_scaled, compute_scaled_dimensions, resolve_sampling_mode,
    unclipped_image_dest_rect,
};

/// Dark slate stage backdrop so letterbox/pillarbox margins stay visually unmistakable.
pub const STAGE_WELL_BG: ColorRgba = ColorRgba::rgb(13, 20, 36);

/// Maximum width of the source-crop mini-map preview.
pub const SOURCE_MAP_MAX_W: f32 = 220.0;
/// Maximum height of the source-crop mini-map preview.
pub const SOURCE_MAP_MAX_H: f32 = 136.0;

/// Every [`ImageFit`] mode exposed by `nativeview-media-fit`.
pub const ALL_FITS: [ImageFit; 5] = [
    ImageFit::Cover,
    ImageFit::Contain,
    ImageFit::Fill,
    ImageFit::None,
    ImageFit::ScaleDown,
];

/// Every [`ImageSampling`] mode exposed by `nativeview-media-fit`.
pub const ALL_SAMPLINGS: [ImageSampling; 4] = [
    ImageSampling::Auto,
    ImageSampling::Nearest,
    ImageSampling::Linear,
    ImageSampling::High,
];

#[must_use]
pub const fn fit_label(fit: ImageFit) -> &'static str {
    match fit {
        ImageFit::Cover => "Cover",
        ImageFit::Contain => "Contain",
        ImageFit::Fill => "Fill",
        ImageFit::None => "None",
        ImageFit::ScaleDown => "ScaleDown",
    }
}

#[must_use]
pub const fn fit_token(fit: ImageFit) -> &'static str {
    match fit {
        ImageFit::Cover => "cover",
        ImageFit::Contain => "contain",
        ImageFit::Fill => "fill",
        ImageFit::None => "none",
        ImageFit::ScaleDown => "scale-down",
    }
}

#[must_use]
pub const fn fit_test_id(fit: ImageFit) -> &'static str {
    match fit {
        ImageFit::Cover => "fit-cover",
        ImageFit::Contain => "fit-contain",
        ImageFit::Fill => "fit-fill",
        ImageFit::None => "fit-none",
        ImageFit::ScaleDown => "fit-scale-down",
    }
}

#[must_use]
pub const fn sampling_label(s: ImageSampling) -> &'static str {
    match s {
        ImageSampling::Auto => "Auto",
        ImageSampling::Nearest => "Nearest",
        ImageSampling::Linear => "Linear",
        ImageSampling::High => "High",
    }
}

#[must_use]
pub const fn sampling_token(s: ImageSampling) -> &'static str {
    match s {
        ImageSampling::Auto => "auto",
        ImageSampling::Nearest => "nearest",
        ImageSampling::Linear => "linear",
        ImageSampling::High => "high",
    }
}

#[must_use]
pub const fn sampling_test_id(s: ImageSampling) -> &'static str {
    match s {
        ImageSampling::Auto => "sampling-auto",
        ImageSampling::Nearest => "sampling-nearest",
        ImageSampling::Linear => "sampling-linear",
        ImageSampling::High => "sampling-high",
    }
}

#[must_use]
pub const fn resolved_sampling_label(r: ResolvedSampling) -> &'static str {
    match r {
        ResolvedSampling::Nearest => "Nearest",
        ResolvedSampling::Linear => "Linear",
        ResolvedSampling::Trilinear => "Trilinear",
        ResolvedSampling::Cubic => "Cubic",
    }
}

/// Source media aspect-ratio and natural-pixel presets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourcePreset {
    Landscape16x9,
    Portrait9x16,
    Square1x1,
    Small120x80,
}

impl SourcePreset {
    pub const ALL: [Self; 4] = [
        Self::Landscape16x9,
        Self::Portrait9x16,
        Self::Square1x1,
        Self::Small120x80,
    ];

    #[must_use]
    pub const fn dimensions(self) -> (u32, u32) {
        match self {
            Self::Landscape16x9 => (640, 360),
            Self::Portrait9x16 => (360, 640),
            Self::Square1x1 => (400, 400),
            Self::Small120x80 => (120, 80),
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Landscape16x9 => "16:9 (640x360)",
            Self::Portrait9x16 => "9:16 (360x640)",
            Self::Square1x1 => "1:1 (400x400)",
            Self::Small120x80 => "Small (120x80)",
        }
    }

    #[must_use]
    pub const fn test_id(self) -> &'static str {
        match self {
            Self::Landscape16x9 => "source-landscape",
            Self::Portrait9x16 => "source-portrait",
            Self::Square1x1 => "source-square",
            Self::Small120x80 => "source-small",
        }
    }
}

/// Clipped viewport container dimension presets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContainerPreset {
    Wide,
    Square,
    Tall,
}

impl ContainerPreset {
    pub const ALL: [Self; 3] = [Self::Wide, Self::Square, Self::Tall];

    #[must_use]
    pub const fn size(self) -> (f32, f32) {
        match self {
            Self::Wide => (340.0, 192.0),
            Self::Square => (240.0, 240.0),
            Self::Tall => (180.0, 248.0),
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Wide => "Wide",
            Self::Square => "Square",
            Self::Tall => "Tall",
        }
    }

    #[must_use]
    pub const fn test_id(self) -> &'static str {
        match self {
            Self::Wide => "container-wide",
            Self::Square => "container-square",
            Self::Tall => "container-tall",
        }
    }
}

/// Anchor / focal-point alignment presets inside the source and viewport frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnchorPreset {
    TopLeft,
    Center,
    TopRight,
    BottomLeft,
    BottomRight,
    Focal,
}

impl AnchorPreset {
    pub const ALL: [Self; 6] = [
        Self::TopLeft,
        Self::Center,
        Self::TopRight,
        Self::BottomLeft,
        Self::BottomRight,
        Self::Focal,
    ];

    /// Normalized `(ax, ay)` in `[0.0, 1.0]`. `Center` is `(0.5, 0.5)`.
    #[must_use]
    pub const fn normalized(self) -> (f32, f32) {
        match self {
            Self::TopLeft => (0.0, 0.0),
            Self::Center => (0.5, 0.5),
            Self::TopRight => (1.0, 0.0),
            Self::BottomLeft => (0.0, 1.0),
            Self::BottomRight => (1.0, 1.0),
            Self::Focal => (0.75, 0.25),
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::TopLeft => "TopLeft",
            Self::Center => "Center",
            Self::TopRight => "TopRight",
            Self::BottomLeft => "BottomLeft",
            Self::BottomRight => "BottomRight",
            Self::Focal => "Focal (75,25)",
        }
    }

    #[must_use]
    pub const fn test_id(self) -> &'static str {
        match self {
            Self::TopLeft => "anchor-top-left",
            Self::Center => "anchor-center",
            Self::TopRight => "anchor-top-right",
            Self::BottomLeft => "anchor-bottom-left",
            Self::BottomRight => "anchor-bottom-right",
            Self::Focal => "anchor-focal",
        }
    }
}

/// Decoded texture edge-cap presets exercising [`compute_scaled_dimensions`] and
/// [`compute_placement_scaled`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecodeCapPreset {
    Full,
    Px256,
    Px128,
}

impl DecodeCapPreset {
    pub const ALL: [Self; 3] = [Self::Full, Self::Px256, Self::Px128];

    #[must_use]
    pub const fn max_edge(self) -> u32 {
        match self {
            Self::Full => 0,
            Self::Px256 => 256,
            Self::Px128 => 128,
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Full => "Full",
            Self::Px256 => "256px",
            Self::Px128 => "128px",
        }
    }

    #[must_use]
    pub const fn test_id(self) -> &'static str {
        match self {
            Self::Full => "cap-full",
            Self::Px256 => "cap-256",
            Self::Px128 => "cap-128",
        }
    }
}

/// Full interactive parameter tuple driving the showcase.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FitParams {
    pub fit: ImageFit,
    pub sampling: ImageSampling,
    pub source: SourcePreset,
    pub container: ContainerPreset,
    pub anchor: AnchorPreset,
    pub decode_cap: DecodeCapPreset,
}

impl Default for FitParams {
    fn default() -> Self {
        Self {
            fit: ImageFit::Contain,
            sampling: ImageSampling::Auto,
            source: SourcePreset::Landscape16x9,
            container: ContainerPreset::Square,
            anchor: AnchorPreset::Center,
            decode_cap: DecodeCapPreset::Full,
        }
    }
}

/// Scaled mini-map geometry for displaying `src_rect` inside the full uncropped source frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SourceMapLayout {
    pub map_w: f32,
    pub map_h: f32,
    pub crop_x: f32,
    pub crop_y: f32,
    pub crop_w: f32,
    pub crop_h: f32,
}

/// Complete computed result from `nativeview-media-fit` plus anchor alignment and invariant checks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FitEvaluation {
    pub params: FitParams,
    pub nat_w: u32,
    pub nat_h: u32,
    pub dec_w: u32,
    pub dec_h: u32,
    pub container_w: f32,
    pub container_h: f32,
    pub base_placement: ImagePlacement,
    pub placement: ImagePlacement,
    pub scaled_placement: ImagePlacement,
    pub unclipped_rect: [f32; 4],
    pub scale_x: f32,
    pub scale_y: f32,
    pub is_exact: bool,
    pub is_minifying: bool,
    pub resolved_sampling: ResolvedSampling,
    pub is_clipped: bool,
    pub is_letterboxed: bool,
    pub is_stretched: bool,
    pub invariants_ok: bool,
    pub source_map: SourceMapLayout,
}

impl FitEvaluation {
    /// Evaluates every `nativeview-media-fit` API for `params` and applies the active anchor.
    #[must_use]
    pub fn evaluate(params: FitParams) -> Self {
        let (nat_w, nat_h) = params.source.dimensions();
        let (container_w, container_h) = params.container.size();
        let (ax, ay) = params.anchor.normalized();

        let fallback = ImagePlacement {
            src_x: 0.0,
            src_y: 0.0,
            src_w: nat_w as f32,
            src_h: nat_h as f32,
            dst_x: 0.0,
            dst_y: 0.0,
            dst_w: container_w,
            dst_h: container_h,
        };
        let base_placement = compute_placement(
            0.0, 0.0, container_w, container_h, nat_w, nat_h, params.fit,
        )
        .unwrap_or(fallback);

        let placement = ImagePlacement {
            src_x: (nat_w as f32 - base_placement.src_w) * ax,
            src_y: (nat_h as f32 - base_placement.src_h) * ay,
            src_w: base_placement.src_w,
            src_h: base_placement.src_h,
            dst_x: (container_w - base_placement.dst_w) * ax,
            dst_y: (container_h - base_placement.dst_h) * ay,
            dst_w: base_placement.dst_w,
            dst_h: base_placement.dst_h,
        };

        let (dec_w, dec_h) = compute_scaled_dimensions(nat_w, nat_h, params.decode_cap.max_edge());
        let base_scaled = compute_placement_scaled(
            0.0, 0.0, container_w, container_h, nat_w, nat_h, dec_w, dec_h, params.fit,
        )
        .unwrap_or(placement);
        let scaled_placement = ImagePlacement {
            src_x: (dec_w as f32 - base_scaled.src_w) * ax,
            src_y: (dec_h as f32 - base_scaled.src_h) * ay,
            src_w: base_scaled.src_w,
            src_h: base_scaled.src_h,
            dst_x: placement.dst_x,
            dst_y: placement.dst_y,
            dst_w: base_scaled.dst_w,
            dst_h: base_scaled.dst_h,
        };

        let base_unclipped = unclipped_image_dest_rect(
            container_w, container_h, nat_w as f32, nat_h as f32, params.fit,
        )
        .unwrap_or([0.0, 0.0, container_w, container_h]);
        let unclipped_rect = [
            (container_w - base_unclipped[2]) * ax,
            (container_h - base_unclipped[3]) * ay,
            base_unclipped[2],
            base_unclipped[3],
        ];

        let scale_x = if placement.src_w > 0.0 { placement.dst_w / placement.src_w } else { 1.0 };
        let scale_y = if placement.src_h > 0.0 { placement.dst_h / placement.src_h } else { 1.0 };

        let (is_exact, is_minifying) = compute_matrix_sampling_flags(
            1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0,
            scaled_placement.dst_w, scaled_placement.dst_h,
            scaled_placement.src_w, scaled_placement.src_h,
            true,
        );
        let resolved_sampling = resolve_sampling_mode(params.sampling, is_exact, is_minifying);

        let is_clipped = placement.src_w + 0.01 < nat_w as f32 || placement.src_h + 0.01 < nat_h as f32;
        let is_letterboxed = placement.dst_w + 0.01 < container_w || placement.dst_h + 0.01 < container_h;
        let is_stretched = (scale_x - scale_y).abs() > 0.01;

        let eps = 0.05;
        let all_finite = [
            placement.src_x, placement.src_y, placement.src_w, placement.src_h,
            placement.dst_x, placement.dst_y, placement.dst_w, placement.dst_h,
            unclipped_rect[0], unclipped_rect[1], unclipped_rect[2], unclipped_rect[3],
        ]
        .iter()
        .all(|v| v.is_finite());
        let dst_in_bounds = placement.dst_x >= -eps
            && placement.dst_y >= -eps
            && placement.dst_x + placement.dst_w <= container_w + eps
            && placement.dst_y + placement.dst_h <= container_h + eps;
        let src_in_bounds = placement.src_x >= -eps
            && placement.src_y >= -eps
            && placement.src_x + placement.src_w <= nat_w as f32 + eps
            && placement.src_y + placement.src_h <= nat_h as f32 + eps;
        let aspect_ok = params.fit == ImageFit::Fill || (scale_x - scale_y).abs() < 1e-2;
        let center_matches = params.anchor != AnchorPreset::Center || placement == base_placement;
        let parse_ok = ImageFit::parse(fit_token(params.fit)) == Some(params.fit)
            && ImageSampling::parse(sampling_token(params.sampling)) == Some(params.sampling);
        let invariants_ok =
            all_finite && dst_in_bounds && src_in_bounds && aspect_ok && center_matches && parse_ok;

        let map_fit = compute_placement(
            0.0, 0.0, SOURCE_MAP_MAX_W, SOURCE_MAP_MAX_H, nat_w, nat_h, ImageFit::Contain,
        )
        .unwrap_or(fallback);
        let map_w = map_fit.dst_w.round().max(1.0);
        let map_h = map_fit.dst_h.round().max(1.0);
        let sx = map_w / nat_w as f32;
        let sy = map_h / nat_h as f32;
        let source_map = SourceMapLayout {
            map_w,
            map_h,
            crop_x: placement.src_x * sx,
            crop_y: placement.src_y * sy,
            crop_w: placement.src_w * sx,
            crop_h: placement.src_h * sy,
        };

        Self {
            params,
            nat_w,
            nat_h,
            dec_w,
            dec_h,
            container_w,
            container_h,
            base_placement,
            placement,
            scaled_placement,
            unclipped_rect,
            scale_x,
            scale_y,
            is_exact,
            is_minifying,
            resolved_sampling,
            is_clipped,
            is_letterboxed,
            is_stretched,
            invariants_ok,
            source_map,
        }
    }

    #[must_use]
    pub fn status_badge(&self) -> &'static str {
        if self.is_stretched {
            "Stretched"
        } else if self.is_clipped && self.is_letterboxed {
            "Clipped + Letterboxed"
        } else if self.is_clipped {
            "Cropped"
        } else if self.is_letterboxed {
            if self.placement.dst_h + 0.01 < self.container_h
                && self.placement.dst_w + 0.01 >= self.container_w
            {
                "Letterboxed"
            } else if self.placement.dst_w + 0.01 < self.container_w
                && self.placement.dst_h + 0.01 >= self.container_h
            {
                "Pillarboxed"
            } else {
                "Unscaled Inset"
            }
        } else {
            "Exact Fit"
        }
    }

    #[must_use]
    pub fn fit_badge(&self) -> String {
        format!("Fit: {} ({})", fit_label(self.params.fit), self.params.fit.to_word())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_combinations_satisfy_media_fit_invariants() {
        for &fit in &ALL_FITS {
            for &sampling in &ALL_SAMPLINGS {
                for source in SourcePreset::ALL {
                    for container in ContainerPreset::ALL {
                        for anchor in AnchorPreset::ALL {
                            for decode_cap in DecodeCapPreset::ALL {
                                let eval = FitEvaluation::evaluate(FitParams {
                                    fit,
                                    sampling,
                                    source,
                                    container,
                                    anchor,
                                    decode_cap,
                                });
                                assert!(eval.invariants_ok);
                                if anchor == AnchorPreset::Center {
                                    assert_eq!(eval.placement, eval.base_placement);
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn scale_down_distinguishes_small_vs_large_sources() {
        let small_sd = FitEvaluation::evaluate(FitParams {
            fit: ImageFit::ScaleDown,
            source: SourcePreset::Small120x80,
            ..FitParams::default()
        });
        let small_none = FitEvaluation::evaluate(FitParams {
            fit: ImageFit::None,
            source: SourcePreset::Small120x80,
            ..FitParams::default()
        });
        let small_contain = FitEvaluation::evaluate(FitParams {
            fit: ImageFit::Contain,
            source: SourcePreset::Small120x80,
            ..FitParams::default()
        });
        assert_eq!(small_sd.placement, small_none.placement);
        assert_eq!((small_sd.placement.dst_w, small_sd.placement.dst_h), (120.0, 80.0));
        assert_eq!((small_contain.placement.dst_w, small_contain.placement.dst_h), (240.0, 160.0));
    }

    #[test]
    fn anchors_shift_dst_in_contain_and_src_in_cover() {
        let contain_tl = FitEvaluation::evaluate(FitParams {
            fit: ImageFit::Contain,
            anchor: AnchorPreset::TopLeft,
            ..FitParams::default()
        });
        let contain_br = FitEvaluation::evaluate(FitParams {
            fit: ImageFit::Contain,
            anchor: AnchorPreset::BottomRight,
            ..FitParams::default()
        });
        assert_eq!(contain_tl.placement.dst_y, 0.0);
        assert!((contain_br.placement.dst_y - 105.0).abs() < 0.01);

        let cover_tl = FitEvaluation::evaluate(FitParams {
            fit: ImageFit::Cover,
            anchor: AnchorPreset::TopLeft,
            ..FitParams::default()
        });
        let cover_br = FitEvaluation::evaluate(FitParams {
            fit: ImageFit::Cover,
            anchor: AnchorPreset::BottomRight,
            ..FitParams::default()
        });
        assert_eq!(cover_tl.placement.src_x, 0.0);
        assert!((cover_br.placement.src_x - 280.0).abs() < 0.01);
    }
}
