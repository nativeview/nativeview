//! iOS 26/27 Apple Liquid Glass (`SwiftUI.SDFLayer` / `CASDFLayer`) Protobuf IR and encoder.
//!
//! Verified against iOS 27.0 `SwiftUICore` disassembly and live GPU rendering through
//! `SwiftUI._ArchivedView`:
//! - `DisplayList.Effect` tag 24 (`SDFShape`) -> `SwiftUI.SDFLayer` + `CASDFElementLayer`
//! - `SDFStyle` tag 5 (`GlassDisplacement`) -> `CASDFGlassDisplacementEffect`
//! - `GraphicsFilter` tag 22 (`DisplacementMap`) -> `CAFilter(type="displacementMap")`
//! - `GraphicsFilter` tag 23 (`ChromaticAberrationMap`) -> `CAFilter(type="chromaticAberrationMap")`
//! - `SDFStyle` tag 6 (`GlassHighlight`) -> `CASDFGlassHighlightEffect` (key + fill)
//! - `SDFStyle` tag 8 (`Mask`) + tag 1 (`Fill`) -> `CABackdropLayer.mask = CASDFFillEffect`
//! - `SDFStyle` tag 7 (`Group`, kind=3) -> `SwiftUI.SDFPortalLayer` for foreground children

use crate::display_list::anim::DlFilter;
use crate::display_list::paint::{write_cg_float, ColorHdr, DlImage, DlPath, Vec2};
use crate::proto::ProtoWriter;

/// `VariableBlurStyle.Mask` used by `VariableBlur` (tag 18), `DisplacementMap` (tag 22),
/// and `ChromaticAberrationMap` (tag 23).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DlFilterMask {
    /// Image mask (`f1: GraphicsImage`).
    Image(DlImage),
    /// Sublayer reference by index (`f2: varint`, resolves to `inputSourceSublayerName = "@<n>"`).
    LayerIndex(u64),
}

impl DlFilterMask {
    pub fn encode(&self, w: &mut ProtoWriter) {
        match *self {
            Self::Image(img) => w.write_message(1, |m| img.encode(m)),
            Self::LayerIndex(idx) => w.write_varint(2, idx),
        }
    }
}

/// Element inside an `SDFShape`'s `PathSet`.
#[derive(Debug, Clone)]
pub struct DlPathSetElement {
    pub path: DlPath,
    pub element_id: u64,
    pub combine_mode: u8,
}

impl DlPathSetElement {
    pub fn encode(&self, w: &mut ProtoWriter) {
        w.write_message(1, |m| self.path.encode(m));
        if self.element_id != 0 {
            w.write_varint(2, self.element_id);
        }
        if self.combine_mode != 0 {
            w.write_varint(3, u64::from(self.combine_mode));
        }
    }
}

/// `PathSet` geometry + SDF corner smoothness (`SDFShape.f2`).
#[derive(Debug, Clone)]
pub struct DlPathSet {
    pub elements: Vec<DlPathSetElement>,
    pub smoothness: f32,
}

impl DlPathSet {
    pub fn encode(&self, w: &mut ProtoWriter) {
        for el in &self.elements {
            w.write_message(1, |m| el.encode(m));
        }
        write_cg_float(w, 2, self.smoothness, true);
    }
}

/// `SDFStyle.GroupType` (`SDFStyle.Group.f1`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DlSdfGroupType {
    /// `0` = passThrough, `1` = compositing, `2` = `CABackdropLayer`, `3` = `SDFPortalLayer` content.
    pub kind: u64,
    /// Backdrop capture scale (omitted when `1.0`).
    pub scale: f32,
    pub allows_window_server_aware: bool,
}

impl DlSdfGroupType {
    pub const PASS_THROUGH: Self = Self { kind: 0, scale: 1.0, allows_window_server_aware: true };
    pub const CONTENT_PORTAL: Self = Self { kind: 3, scale: 1.0, allows_window_server_aware: true };

    pub const fn backdrop(scale: f32) -> Self {
        Self { kind: 2, scale, allows_window_server_aware: true }
    }

    pub fn encode(&self, w: &mut ProtoWriter) {
        if self.kind != 0 {
            w.write_varint(1, self.kind);
        }
        if (self.scale - 1.0).abs() > 1e-5 {
            w.write_f32(2, self.scale);
        }
        if !self.allows_window_server_aware {
            w.write_bool(4, false);
        }
    }
}

/// One child layer inside an `SDFStyle.Group`.
#[derive(Debug, Clone)]
pub struct DlSdfGroupLayer {
    pub style: DlSdfStyle,
    pub opacity: f32,
}

impl DlSdfGroupLayer {
    pub fn new(style: DlSdfStyle) -> Self {
        Self { style, opacity: 1.0 }
    }

    pub fn encode(&self, w: &mut ProtoWriter) {
        w.write_message(1, |m| self.style.encode(m));
        if (self.opacity - 1.0).abs() > 1e-5 {
            w.write_f32(3, self.opacity);
        }
    }
}

/// `SDFStyle` oneof variants supported natively by iOS 27 `_ArchivedViewHost`.
#[derive(Debug, Clone)]
pub enum DlSdfStyle {
    /// Tag 1: `CASDFFillEffect`.
    Fill { effect_offset: f32, color: ColorHdr },
    /// Tag 5: `CASDFGlassDisplacementEffect` (optical normal/displacement map).
    GlassDisplacement {
        effect_offset: f32,
        height: f32,
        curvature: f32,
        angle_rad: f64,
        mask_offset: f32,
    },
    /// Tag 6: `CASDFGlassHighlightEffect` (directional SDF specular rim highlight).
    GlassHighlight {
        color: ColorHdr,
        height: f32,
        angle_rad: f64,
        amount: f32,
        spread_rad: f64,
        curvature: f32,
        global: bool,
        inset: f32,
    },
    /// Tag 7: `SDFStyle.Group` (`passThrough`, `backdrop`, `content` portal) + `CAFilter`s.
    Group {
        group_type: DlSdfGroupType,
        layers: Vec<DlSdfGroupLayer>,
        filters: Vec<DlFilter>,
    },
    /// Tag 8: `SDFStyle.Mask` (`layer` masked by `mask`, e.g. `Fill(white)`).
    Mask { layer: Box<DlSdfStyle>, mask: Box<DlSdfStyle> },
}

impl DlSdfStyle {
    pub fn encode(&self, w: &mut ProtoWriter) {
        match self {
            Self::Fill { effect_offset, color } => {
                w.write_message(1, |m| {
                    write_cg_float(m, 1, *effect_offset, true);
                    m.write_message(2, |cm| color.encode(cm));
                });
            }
            Self::GlassDisplacement { effect_offset, height, curvature, angle_rad, mask_offset } => {
                w.write_message(5, |m| {
                    write_cg_float(m, 1, *effect_offset, true);
                    write_cg_float(m, 2, *height, true);
                    write_cg_float(m, 3, *curvature, true);
                    if *angle_rad != 0.0 {
                        m.write_f64(7, *angle_rad);
                    }
                    write_cg_float(m, 8, *mask_offset, true);
                });
            }
            Self::GlassHighlight {
                color,
                height,
                angle_rad,
                amount,
                spread_rad,
                curvature,
                global,
                inset,
            } => {
                w.write_message(6, |m| {
                    m.write_message(1, |cm| color.encode(cm));
                    write_cg_float(m, 2, *height, true);
                    if *angle_rad != 0.0 {
                        m.write_f64(3, *angle_rad);
                    }
                    write_cg_float(m, 4, *amount, true);
                    if *spread_rad != 0.0 {
                        m.write_f64(5, *spread_rad);
                    }
                    write_cg_float(m, 6, *curvature, true);
                    if *global {
                        m.write_bool(7, true);
                    }
                    write_cg_float(m, 8, *inset, true);
                });
            }
            Self::Group { group_type, layers, filters } => {
                w.write_message(7, |m| {
                    m.write_message(1, |gt| group_type.encode(gt));
                    for layer in layers {
                        m.write_message(2, |gl| layer.encode(gl));
                    }
                    for filter in filters {
                        m.write_message(3, |fl| filter.encode(fl));
                    }
                });
            }
            Self::Mask { layer, mask } => {
                w.write_message(8, |m| {
                    m.write_message(1, |lm| layer.encode(lm));
                    m.write_message(2, |mm| mask.encode(mm));
                });
            }
        }
    }
}

/// `SDFShape` (`DisplayList.Effect` tag 24 / `DisplayList.Content` tag 14).
#[derive(Debug, Clone)]
pub struct DlSdfShape {
    pub origin: Vec2,
    pub path_set: DlPathSet,
    pub style: DlSdfStyle,
    pub options: u32,
}

impl DlSdfShape {
    /// Builds Apple's live-verified GPU Liquid Glass `SDFLayer` stack wrapping foreground children:
    /// - Masked `CABackdropLayer` driven by `CASDFGlassDisplacementEffect` (`"@0"`),
    ///   `Blur`, `DisplacementMap` (true edge lensing), `ChromaticAberrationMap` (RGB dispersion),
    ///   `Saturation`, and `Brightness`
    /// - Subtle luminous glass tint fill
    /// - Dual opposing `CASDFGlassHighlightEffect` specular rim lights (key `-π/4` + fill `+3π/4`)
    /// - `SDFPortalLayer` (`GroupType = 3`) portaling the node's child `DisplayList` on top
    pub fn apple_liquid_glass(path: DlPath, blur_radius: f32, backdrop_scale: f32) -> Self {
        let blur = blur_radius.clamp(2.0, 24.0);
        let scale = backdrop_scale.clamp(0.5, 1.0);
        let backdrop_group = DlSdfStyle::Group {
            group_type: DlSdfGroupType::backdrop(scale),
            layers: vec![DlSdfGroupLayer::new(DlSdfStyle::GlassDisplacement {
                effect_offset: 0.0,
                height: 18.0,
                curvature: 0.78,
                angle_rad: 0.0,
                mask_offset: 0.0,
            })],
            filters: vec![
                DlFilter::Blur { radius: blur, is_opaque: true, dither: true },
                DlFilter::DisplacementMap { mask: DlFilterMask::LayerIndex(0), amount: 30.0 },
                DlFilter::ChromaticAberrationMap { mask: DlFilterMask::LayerIndex(0), amount: 10.0 },
                DlFilter::Saturation(1.45),
                DlFilter::Brightness(0.05),
            ],
        };
        let masked_backdrop = DlSdfStyle::Mask {
            layer: Box::new(backdrop_group),
            mask: Box::new(DlSdfStyle::Fill { effect_offset: 0.0, color: ColorHdr::WHITE }),
        };
        let glass_tint = DlSdfStyle::Fill {
            effect_offset: 0.0,
            color: ColorHdr::from_srgb_f32(1.0, 1.0, 1.0, 0.12),
        };
        let key_highlight = DlSdfStyle::GlassHighlight {
            color: ColorHdr::WHITE,
            height: 2.2,
            angle_rad: -core::f64::consts::FRAC_PI_4,
            amount: 0.85,
            spread_rad: 1.45,
            curvature: 0.75,
            global: false,
            inset: 0.0,
        };
        let fill_highlight = DlSdfStyle::GlassHighlight {
            color: ColorHdr::WHITE,
            height: 2.0,
            angle_rad: 3.0 * core::f64::consts::FRAC_PI_4,
            amount: 0.55,
            spread_rad: 1.45,
            curvature: 0.75,
            global: false,
            inset: 0.0,
        };
        let content_portal = DlSdfStyle::Group {
            group_type: DlSdfGroupType::CONTENT_PORTAL,
            layers: Vec::new(),
            filters: Vec::new(),
        };

        Self {
            origin: Vec2::new(0.0, 0.0),
            path_set: DlPathSet {
                elements: vec![DlPathSetElement { path, element_id: 0, combine_mode: 0 }],
                smoothness: 8.0,
            },
            style: DlSdfStyle::Group {
                group_type: DlSdfGroupType::PASS_THROUGH,
                layers: vec![
                    DlSdfGroupLayer::new(masked_backdrop),
                    DlSdfGroupLayer::new(glass_tint),
                    DlSdfGroupLayer::new(key_highlight),
                    DlSdfGroupLayer::new(fill_highlight),
                    DlSdfGroupLayer::new(content_portal),
                ],
                filters: Vec::new(),
            },
            options: 0,
        }
    }

    pub fn encode(&self, w: &mut ProtoWriter) {
        if self.origin.x != 0.0 || self.origin.y != 0.0 {
            w.write_message(1, |m| self.origin.encode(m));
        }
        w.write_message(2, |m| self.path_set.encode(m));
        w.write_message(5, |m| self.style.encode(m));
        if self.options != 0 {
            w.write_varint(6, u64::from(self.options));
        }
    }
}
