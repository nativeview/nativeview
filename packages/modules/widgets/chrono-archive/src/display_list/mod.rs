//! Byte-exact iOS 27 `DisplayList` Protobuf and `RBPath` encoder for `_ArchivedViewHost`.
//!
//! Every tag number, wire type, and default-omission rule in this module is verified against
//! real iOS 27.0 `.chrono-timeline` archives, `SwiftUICore`/`RenderBox` arm64 binaries, and
//! `OpenSwiftUI`.

pub mod anim;
pub mod paint;
pub mod sdf;
pub mod text;

use crate::proto::{ProtoWriter, WireType};

pub use anim::{DlEffectAnimation, DlFilter, DlTiming};
pub use paint::{
    srgb_f32_to_linear, srgb_u8_to_linear, write_cg_float, ColorHdr, DlImage, DlPaint, DlPath,
    GradientStop, RbPathBuilder, RbStrokeStyle, Rect, ShadowStyle, Vec2,
};
pub use sdf::{
    DlFilterMask, DlPathSet, DlPathSetElement, DlSdfGroupLayer, DlSdfGroupType, DlSdfShape,
    DlSdfStyle,
};
pub use text::{encode_platform_font_chunk, DlText, DlTextAlign};

/// `DisplayList.Properties` bitmask (Effect tag 10).
pub const PROP_FOREGROUND_LAYER: u8 = 1 << 0;
pub const PROP_IGNORES_EVENTS: u8 = 1 << 1;
pub const PROP_PRIVACY_SENSITIVE: u8 = 1 << 2;
pub const PROP_ARCHIVES_INTERACTIVE_CONTROLS: u8 = 1 << 3;

/// `DisplayList.Content.Value` leaf variants.
#[derive(Debug, Clone)]
pub enum DlContent {
    Color(ColorHdr),
    Image(DlImage),
    Shape { path: DlPath, paint: DlPaint, eo_fill: bool },
    Text(DlText),
    Shadow { path: DlPath, style: ShadowStyle },
    /// Content tag 11: live `CABackdropLayer` refraction/blur surface.
    Backdrop { scale: f32, tint: ColorHdr, filters: Vec<DlFilter> },
}

impl DlContent {
    pub fn encode(&self, w: &mut ProtoWriter) {
        match self {
            Self::Color(c) => w.write_message(1, |m| c.encode(m)),
            Self::Image(img) => w.write_message(2, |m| img.encode(m)),
            Self::Shape { path, paint, eo_fill } => {
                w.write_message(3, |m| {
                    m.write_message(1, |pm| path.encode(pm));
                    m.write_message(2, |pt| paint.encode(pt));
                    if *eo_fill {
                        m.write_message(3, |fs| fs.write_bool(1, true));
                    }
                });
            }
            Self::Text(t) => w.write_message(4, |m| t.encode(m)),
            Self::Shadow { path, style } => {
                w.write_message(5, |m| {
                    m.write_message(1, |pm| path.encode(pm));
                    m.write_message(2, |sm| style.encode(sm));
                });
            }
            Self::Backdrop { scale, tint, filters } => {
                w.write_message(11, |m| {
                    m.write_f32(1, *scale);
                    m.write_message(2, |cm| tint.encode(cm));
                    for f in filters {
                        m.write_message(3, |fm| f.encode(fm));
                    }
                });
            }
        }
    }
}

/// `DisplayList.Effect` wrapper variants.
#[derive(Debug, Clone)]
pub enum DlEffect {
    Identity,
    CompositingGroup,
    Opacity(f32),
    BlendMode(u32),
    Clip { path: DlPath, eo_fill: bool },
    Affine { a: f32, b: f32, c: f32, d: f32, tx: f32, ty: f32 },
    Filter(DlFilter),
    Properties(u8),
    Animation(DlEffectAnimation),
    ViewFactory { type_name: String, chunk_index: u32 },
    Rotation { angle_rad: f64, anchor: Vec2 },
    /// Effect tag 22: `_Rotation3DEffect.Data` (`CATransform3D` `m34` perspective).
    Rotation3D {
        angle_rad: f64,
        axis: (f32, f32, f32),
        anchor: (f32, f32, f32),
        perspective: f32,
        flip_width: f32,
    },
    /// Effect tag 24: `SDFShape` (`SwiftUI.SDFLayer` / `CASDFLayer` real Apple Liquid Glass).
    SdfShape(DlSdfShape),
}

impl DlEffect {
    pub fn is_identity(&self) -> bool {
        matches!(self, Self::Identity)
    }

    pub fn encode(&self, w: &mut ProtoWriter) {
        match self {
            Self::Identity => {}
            Self::CompositingGroup => {
                w.write_tag(2, WireType::LengthDelimited);
                w.write_raw_varint(0);
            }
            Self::Opacity(alpha) => w.write_f32(3, *alpha),
            Self::BlendMode(mode) => w.write_message(4, |m| m.write_varint(1, u64::from(*mode))),
            Self::Clip { path, eo_fill } => {
                w.write_message(5, |m| {
                    m.write_message(1, |pm| path.encode(pm));
                    if *eo_fill {
                        m.write_message(2, |fs| fs.write_bool(1, true));
                    }
                });
            }
            Self::Affine { a, b, c, d, tx, ty } => {
                w.write_message(7, |m| {
                    if (*a - 1.0).abs() > 1e-6 {
                        write_cg_float(m, 1, *a, false);
                    }
                    write_cg_float(m, 2, *b, true);
                    write_cg_float(m, 3, *c, true);
                    if (*d - 1.0).abs() > 1e-6 {
                        write_cg_float(m, 4, *d, false);
                    }
                    write_cg_float(m, 5, *tx, true);
                    write_cg_float(m, 6, *ty, true);
                });
            }
            Self::Filter(f) => w.write_message(9, |m| f.encode(m)),
            Self::Properties(bits) => w.write_varint(10, u64::from(*bits)),
            Self::Animation(anim) => w.write_message(11, |m| anim.encode(m)),
            Self::ViewFactory { type_name, chunk_index } => {
                w.write_message(12, |m| {
                    m.write_str(1, type_name);
                    m.write_message(2, |av| av.write_varint(1, u64::from(*chunk_index)));
                });
            }
            Self::Rotation { angle_rad, anchor } => {
                w.write_message(21, |m| {
                    if *angle_rad != 0.0 {
                        m.write_f64(1, *angle_rad);
                    }
                    m.write_message(2, |a| anchor.encode(a));
                });
            }
            Self::Rotation3D { angle_rad, axis, anchor, perspective, flip_width } => {
                w.write_message(22, |m| {
                    if *angle_rad != 0.0 {
                        m.write_f64(1, *angle_rad);
                    }
                    if axis.0 != 0.0 {
                        m.write_f32(2, axis.0);
                    }
                    if axis.1 != 0.0 {
                        m.write_f32(3, axis.1);
                    }
                    if axis.2 != 0.0 {
                        m.write_f32(4, axis.2);
                    }
                    write_cg_float(m, 5, anchor.0, true);
                    write_cg_float(m, 6, anchor.1, true);
                    write_cg_float(m, 7, anchor.2, true);
                    write_cg_float(m, 8, *perspective, true);
                    write_cg_float(m, 9, *flip_width, true);
                });
            }
            Self::SdfShape(sdf) => w.write_message(24, |m| sdf.encode(m)),
        }
    }
}

/// One `DisplayList.Item`.
#[derive(Debug, Clone)]
pub enum DlItemValue {
    Content(DlContent),
    Effect { effect: DlEffect, children: Vec<DlItem> },
}

/// Tree node in a `DisplayList`.
#[derive(Debug, Clone)]
pub struct DlItem {
    pub identity: u32,
    pub frame: Rect,
    pub value: DlItemValue,
}

impl DlItem {
    pub fn content(identity: u32, frame: Rect, content: DlContent) -> Self {
        Self { identity, frame, value: DlItemValue::Content(content) }
    }

    pub fn effect(identity: u32, frame: Rect, effect: DlEffect, children: Vec<DlItem>) -> Self {
        Self { identity, frame, value: DlItemValue::Effect { effect, children } }
    }

    pub fn encode(&self, w: &mut ProtoWriter) {
        match &self.value {
            DlItemValue::Content(c) => {
                w.write_message(1, |m| {
                    m.write_message(1, |cm| c.encode(cm));
                });
            }
            DlItemValue::Effect { effect, children } => {
                w.write_message(2, |m| {
                    if !effect.is_identity() {
                        m.write_message(1, |em| effect.encode(em));
                    }
                    m.write_message(2, |dl| encode_display_list(dl, children));
                });
            }
        }
        w.write_message(3, |r| self.frame.encode(r));
        if self.identity != 0 {
            w.write_varint(4, u64::from(self.identity));
        }
    }
}

/// Encodes a `DisplayList` message (`repeated Item items = 1`).
pub fn encode_display_list(w: &mut ProtoWriter, items: &[DlItem]) {
    for item in items {
        w.write_message(1, |m| item.encode(m));
    }
}

/// Encodes a complete `_ArchivedViewStates.State` chunk (`f1: CGSize`, `f2: DisplayList`).
pub fn encode_archived_state(width: f32, height: f32, items: &[DlItem]) -> Vec<u8> {
    let mut w = ProtoWriter::with_capacity(512);
    w.write_message(1, |s| Vec2::new(width, height).encode(s));
    w.write_message(2, |dl| encode_display_list(dl, items));
    w.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::ProtoReader;

    #[test]
    fn encodes_all_four_chrono_effects_valid_protobuf() {
        let anim = DlItem::effect(
            10,
            Rect::new(0.0, 0.0, 164.0, 164.0),
            DlEffect::Animation(DlEffectAnimation::Offset {
                from: Vec2::new(0.0, -6.0),
                to: Vec2::new(0.0, 6.0),
                timing: DlTiming::infinite_ease_in_out(2.4, true),
                size: Vec2::new(164.0, 164.0),
            }),
            vec![DlItem::effect(
                11,
                Rect::size_only(164.0, 164.0),
                DlEffect::Rotation3D {
                    angle_rad: 0.35,
                    axis: (0.0, 1.0, 0.0),
                    anchor: (0.5, 0.5, 0.0),
                    perspective: 0.5,
                    flip_width: 0.0,
                },
                vec![DlItem::content(
                    12,
                    Rect::size_only(164.0, 164.0),
                    DlContent::Backdrop {
                        scale: 0.5,
                        tint: ColorHdr::from_srgb_f32(1.0, 1.0, 1.0, 0.12),
                        filters: vec![
                            DlFilter::Blur { radius: 12.0, is_opaque: false, dither: false },
                            DlFilter::VariableBlur {
                                radius: 16.0,
                                is_opaque: false,
                                dither: false,
                                mask: DlImage {
                                    chunk_index: 3,
                                    scale: 1.0,
                                    pixel_width: 8.0,
                                    pixel_height: 32.0,
                                    mask_color: None,
                                },
                            },
                            DlFilter::AlphaThreshold { color: ColorHdr::WHITE, amount: 0.5 },
                        ],
                    },
                )],
            )],
        );
        let bytes = encode_archived_state(164.0, 164.0, &[anim]);
        let top = ProtoReader::new(&bytes).collect_all();
        assert!(top.is_ok());
        assert_eq!(top.map(|v| v.len()), Ok(2));
    }
}
