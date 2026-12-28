//! Backdrop surface construction and inside-out `DisplayList.Effect` wrapping (clip, drop
//! shadow, `ChronoEffect` GPU effects, 2D transform, `nv.motion` tag-11 loops, opacity,
//! `WidgetStyle`, and `WidgetAction` / `Link` interactive modifiers).

use nativeview_glass::{Glass, GLASS_FLAG_INTERACTIVE};
use nativeview_linking::Link;
use nativeview_tables::filter::{Filter, FilterList, FilterListRes, FilterListView};
use nativeview_tables::tables::{Transform, Visual};
use nativeview_widgets::tables::{
    WidgetAction, WidgetStyle, WIDGET_STYLE_ACCENTABLE, WIDGET_STYLE_PRIVACY_SENSITIVE,
};

use crate::bplist::{encode_bplist, PlistValue};
use crate::display_list::{
    ColorHdr, DlContent, DlEffect, DlFilter, DlImage, DlItem, DlPath, DlSdfShape, Rect,
    ShadowStyle, Vec2, PROP_ARCHIVES_INTERACTIVE_CONTROLS, PROP_PRIVACY_SENSITIVE,
};
use crate::effects::{
    ChronoEffect, CHRONO_EFFECT_LIVE_BACKDROP, CHRONO_EFFECT_METABALL_GROUP,
    CHRONO_EFFECT_TRANSFORM_3D, CHRONO_EFFECT_VARIABLE_BLUR,
};
use crate::error::ChronoError;
use crate::manifest::{encode_archivable_button_intent_chunk, encode_archivable_link_chunk};
use crate::png::generate_vertical_alpha_mask_png;
use crate::scene_tables::SceneCursor;
use crate::vectors::decode_box_shape_words;

use super::motion::decode_motion_animations;
use super::ChronoArchiveCompiler;

impl ChronoArchiveCompiler<'_> {
    pub(super) fn variable_blur_mask_image(&mut self) -> DlImage {
        let chunk_index = match self.variable_blur_mask_chunk {
            Some(idx) => idx,
            None => {
                let png = generate_vertical_alpha_mask_png(1, 64, 0.0, 1.0);
                let idx = self.writer.push_dedup(png);
                self.variable_blur_mask_chunk = Some(idx);
                idx
            }
        };
        DlImage {
            chunk_index,
            scale: 1.0,
            pixel_width: 1.0,
            pixel_height: 64.0,
            mask_color: None,
        }
    }

    pub(super) fn build_backdrop_content(
        &mut self,
        scene: &SceneCursor<'_>,
        idx: usize,
    ) -> Option<DlContent> {
        if let Some(ce) = scene.words_of::<ChronoEffect>(idx) {
            let flags = ChronoEffect::EFFECT_FLAGS.get(ce);
            if (flags & CHRONO_EFFECT_LIVE_BACKDROP) != 0 {
                let radius = ChronoEffect::BLUR_RADIUS.get(ce).max(12.0);
                let scale = ChronoEffect::BACKDROP_SCALE.get(ce).clamp(0.25, 1.0);
                let mut filters = Vec::new();
                filters.push(DlFilter::Saturation(1.85));
                filters.push(DlFilter::Brightness(0.06));
                if (flags & CHRONO_EFFECT_VARIABLE_BLUR) != 0 {
                    let mask = self.variable_blur_mask_image();
                    filters.push(DlFilter::VariableBlur {
                        radius,
                        is_opaque: true,
                        dither: true,
                        mask,
                    });
                } else {
                    // Match Apple's own `CABackdropLayer` recipe (`is_opaque: true, dither: true`)
                    // so moving background elements blur smoothly with zero temporal shimmer.
                    filters.push(DlFilter::Blur { radius, is_opaque: true, dither: true });
                }
                return Some(DlContent::Backdrop {
                    scale,
                    tint: ColorHdr::CLEAR,
                    filters,
                });
            }
        }
        if let Some(gl) = scene.words_of::<Glass>(idx) {
            let variant = Glass::VARIANT.get(gl);
            if !variant.is_container() {
                let flags = Glass::GLASS_FLAGS.get(gl).0;
                let optics = variant.resolve_optics(
                    Glass::REFRACTION.get(gl),
                    Glass::SPECULAR.get(gl),
                    (flags & GLASS_FLAG_INTERACTIVE) != 0,
                );
                let tint = variant
                    .effective_tint(Glass::TINT.get(gl))
                    .map(ColorHdr::from_rgba)
                    .unwrap_or_else(|| ColorHdr::from_srgb_f32(1.0, 1.0, 1.0, optics.base_tint_alpha));
                return Some(DlContent::Backdrop {
                    scale: 0.5,
                    tint,
                    filters: vec![
                        DlFilter::Blur {
                            radius: optics.blur_sigma,
                            is_opaque: false,
                            dither: true,
                        },
                        DlFilter::Saturation(f64::from(optics.saturation)),
                    ],
                });
            }
        }
        if let Some(list) = scene.words_of::<Visual>(idx).and_then(|v| filter_list(scene, v, Visual::BACKDROP_FILTER)) {
            let filters = dl_filters(&list);
            if !filters.is_empty() {
                return Some(DlContent::Backdrop { scale: 0.5, tint: ColorHdr::CLEAR, filters });
            }
        }
        None
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn wrap_node_effects(
        &mut self,
        scene: &SceneCursor<'_>,
        idx: usize,
        visual: Option<&[u32]>,
        w: f32,
        h: f32,
        shape_path: DlPath,
        mut node_items: Vec<DlItem>,
        discovered_url: &mut Option<String>,
    ) -> Result<Vec<DlItem>, ChronoError> {
        let local_frame = Rect::size_only(w, h);

        // Clip (`overflow: hidden/clip` or explicit `Visual::CLIP_PATH`).
        let clip_shape = shape_path.clone();
        if let Some(v) = visual {
            let clip_explicit = scene
                .read_resource_words(v, Visual::CLIP_PATH)
                .and_then(|cw| decode_box_shape_words(&cw, w, h));
            let clip_overflow =
                Visual::OVERFLOW_X.get(v).clips() || Visual::OVERFLOW_Y.get(v).clips();
            if let Some(cp) = clip_explicit {
                node_items = vec![DlItem::effect(
                    self.alloc_id(),
                    local_frame,
                    DlEffect::Clip { path: cp, eo_fill: false },
                    node_items,
                )];
            } else if clip_overflow && w > 0.0 && h > 0.0 {
                node_items = vec![DlItem::effect(
                    self.alloc_id(),
                    local_frame,
                    DlEffect::Clip { path: clip_shape, eo_fill: false },
                    node_items,
                )];
            }
        }

        // `filter` list (`Visual::filter`): the first function wraps innermost, like CSS.
        if let Some(list) = visual.and_then(|v| filter_list(scene, v, Visual::FILTER)) {
            for f in dl_filters(&list) {
                node_items = vec![DlItem::effect(self.alloc_id(), local_frame, DlEffect::Filter(f), node_items)];
            }
        }

        if let Some(gl) = scene.words_of::<Glass>(idx) {
            let variant = Glass::VARIANT.get(gl);
            if !variant.is_container() && w > 0.0 && h > 0.0 {
                let flags = Glass::GLASS_FLAGS.get(gl).0;
                let optics = variant.resolve_optics(
                    Glass::REFRACTION.get(gl),
                    Glass::SPECULAR.get(gl),
                    (flags & GLASS_FLAG_INTERACTIVE) != 0,
                );
                let sdf = DlSdfShape::apple_liquid_glass(shape_path.clone(), optics.blur_sigma.max(4.0), 1.0);
                node_items = vec![DlItem::effect(
                    self.alloc_id(),
                    local_frame,
                    DlEffect::SdfShape(sdf),
                    node_items,
                )];
            }
        }

        // Experimental GPU effects (`nv.chrono.effect`):
        // - Metaballs: CompositingGroup + Gaussian Blur + AlphaThreshold (Filter tag 21)
        // - VariableBlurStyle progressive blur (Filter tag 18)
        // - CATransform3D m34 perspective (Effect tag 22)
        if let Some(ce) = scene.words_of::<ChronoEffect>(idx) {
            let flags = ChronoEffect::EFFECT_FLAGS.get(ce);
            if (flags & CHRONO_EFFECT_LIVE_BACKDROP) != 0
                && (flags & CHRONO_EFFECT_VARIABLE_BLUR) == 0
                && w > 0.0
                && h > 0.0
            {
                // Real Apple iOS 26/27 GPU Liquid Glass (`SwiftUI.SDFLayer` / `CASDFLayer`,
                // Effect tag 24): optical displacement lensing + RGB chromatic dispersion +
                // dual SDF specular rim highlights + foreground `SDFPortalLayer`.
                let blur_r = ChronoEffect::BLUR_RADIUS.get(ce).max(4.0);
                let scale = ChronoEffect::BACKDROP_SCALE.get(ce).clamp(0.5, 1.0);
                let sdf = DlSdfShape::apple_liquid_glass(shape_path, blur_r, scale);
                node_items = vec![DlItem::effect(
                    self.alloc_id(),
                    local_frame,
                    DlEffect::SdfShape(sdf),
                    node_items,
                )];
            }
            if (flags & CHRONO_EFFECT_METABALL_GROUP) != 0 {
                let blur_r = ChronoEffect::BLUR_RADIUS.get(ce).max(4.0);
                let threshold = ChronoEffect::ALPHA_THRESHOLD.get(ce).clamp(0.05, 0.95);
                node_items = vec![DlItem::effect(
                    self.alloc_id(),
                    local_frame,
                    DlEffect::CompositingGroup,
                    node_items,
                )];
                node_items = vec![DlItem::effect(
                    self.alloc_id(),
                    local_frame,
                    DlEffect::Filter(DlFilter::Blur {
                        radius: blur_r,
                        is_opaque: false,
                        dither: false,
                    }),
                    node_items,
                )];
                node_items = vec![DlItem::effect(
                    self.alloc_id(),
                    local_frame,
                    DlEffect::Filter(DlFilter::AlphaThreshold {
                        color: ColorHdr::from_srgb_f32(0.22, 0.74, 0.97, 1.0),
                        amount: threshold,
                    }),
                    node_items,
                )];
            }
            if (flags & CHRONO_EFFECT_VARIABLE_BLUR) != 0
                && (flags & CHRONO_EFFECT_LIVE_BACKDROP) == 0
            {
                let blur_r = ChronoEffect::BLUR_RADIUS.get(ce).max(6.0);
                let mask = self.variable_blur_mask_image();
                node_items = vec![DlItem::effect(
                    self.alloc_id(),
                    local_frame,
                    DlEffect::Filter(DlFilter::VariableBlur {
                        radius: blur_r,
                        is_opaque: false,
                        dither: true,
                        mask,
                    }),
                    node_items,
                )];
            }
            if (flags & CHRONO_EFFECT_TRANSFORM_3D) != 0 {
                let m34 = ChronoEffect::PERSPECTIVE_M34.get(ce);
                let rx = ChronoEffect::ROTATE_X_DEG.get(ce);
                let ry = ChronoEffect::ROTATE_Y_DEG.get(ce);
                // `_Rotation3DEffect.Data` computes `p.m34 = -1 / perspective` and translates
                // around `anchor` in local points (`anchor.in(size)`).
                let perspective = if m34.abs() > 1e-6 {
                    (-1.0 / m34).abs().clamp(80.0, 4_000.0)
                } else {
                    w.max(h).max(160.0) * 2.5
                };
                let (angle_deg, axis) =
                    if ry.abs() >= rx.abs() { (ry, (0.0, 1.0, 0.0)) } else { (rx, (1.0, 0.0, 0.0)) };
                node_items = vec![DlItem::effect(
                    self.alloc_id(),
                    local_frame,
                    DlEffect::Rotation3D {
                        angle_rad: f64::from(angle_deg).to_radians(),
                        axis,
                        anchor: (w * 0.5, h * 0.5, 0.0),
                        perspective,
                        flip_width: 0.0,
                    },
                    node_items,
                )];
            }
        }

        // 2D static transform (`nv.transform`).
        if let Some(tr) = scene.words_of::<Transform>(idx) {
            let tx = Transform::TRANSLATE_X.get(tr);
            let ty = Transform::TRANSLATE_Y.get(tr);
            let sx = Transform::SCALE_X.get(tr);
            let sy = Transform::SCALE_Y.get(tr);
            let rot = Transform::ROTATE_DEG.get(tr);
            if tx != 0.0
                || ty != 0.0
                || (sx - 1.0).abs() > 1e-5
                || (sy - 1.0).abs() > 1e-5
                || rot != 0.0
            {
                let (sin_r, cos_r) = rot.to_radians().sin_cos();
                let ox = w * Transform::ORIGIN_X.get(tr);
                let oy = h * Transform::ORIGIN_Y.get(tr);
                let a = cos_r * sx;
                let b = sin_r * sx;
                let c = -sin_r * sy;
                let d = cos_r * sy;
                let eff_tx = tx + ox - (a * ox + c * oy);
                let eff_ty = ty + oy - (b * ox + d * oy);
                node_items = vec![DlItem::effect(
                    self.alloc_id(),
                    local_frame,
                    DlEffect::Affine { a, b, c, d, tx: eff_tx, ty: eff_ty },
                    node_items,
                )];
            }
        }

        // Continuous 60/120fps `@keyframes` animations (`nv.motion` -> Effect tag 11).
        for anim in decode_motion_animations(scene, idx, Vec2::new(w, h)) {
            node_items = vec![DlItem::effect(
                self.alloc_id(),
                local_frame,
                DlEffect::Animation(anim),
                node_items,
            )];
        }

        // Opacity (`Visual::OPACITY`).
        if let Some(v) = visual {
            let opacity = Visual::OPACITY.get(v);
            if (opacity - 1.0).abs() > 1e-4 {
                node_items = vec![DlItem::effect(
                    self.alloc_id(),
                    local_frame,
                    DlEffect::Opacity(opacity.clamp(0.0, 1.0)),
                    node_items,
                )];
            }
        }

        // WidgetStyle flags (`privacy_sensitive`, `accentable`).
        if let Some(ws) = scene.words_of::<WidgetStyle>(idx) {
            let flags = WidgetStyle::STYLE_FLAGS.get(ws).0;
            if (flags & WIDGET_STYLE_PRIVACY_SENSITIVE) != 0 {
                node_items = vec![DlItem::effect(
                    self.alloc_id(),
                    local_frame,
                    DlEffect::Properties(PROP_PRIVACY_SENSITIVE),
                    node_items,
                )];
            }
            if (flags & WIDGET_STYLE_ACCENTABLE) != 0 {
                let acc_id = self.alloc_id();
                let plist = PlistValue::Array(vec![PlistValue::Dict(vec![
                    (
                        "modifier".into(),
                        PlistValue::Dict(vec![("accented".into(), PlistValue::Bool(true))]),
                    ),
                    (
                        "identity".into(),
                        PlistValue::Dict(vec![("value".into(), PlistValue::UInt(u64::from(acc_id)))]),
                    ),
                    (
                        "size".into(),
                        PlistValue::Array(vec![
                            PlistValue::Real(f64::from(w)),
                            PlistValue::Real(f64::from(h)),
                        ]),
                    ),
                ])]);
                let chunk = self.writer.push_dedup(encode_bplist(&plist)?);
                node_items = vec![DlItem::effect(
                    self.alloc_id(),
                    local_frame,
                    DlEffect::ViewFactory {
                        type_name: "WidgetKit.WidgetAccentedDesaturatedViewModifier".into(),
                        chunk_index: chunk,
                    },
                    node_items,
                )];
            }
        }

        // Interactive hotspot: `nv.widget.action` -> `Properties(0x08)` + `ArchivableButtonAppIntentModifier`.
        if let Some(wa) = scene.words_of::<WidgetAction>(idx) {
            let action_id = WidgetAction::ACTION_ID.get(wa);
            let route = scene.read_str(wa, WidgetAction::ROUTE);
            let action_id_str =
                if !route.is_empty() { route.to_owned() } else { action_id.to_string() };
            let payload_str = scene
                .read_resource_bytes(wa, WidgetAction::PAYLOAD)
                .and_then(|raw| {
                    if raw.len() >= 4 {
                        let blen = u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]) as usize;
                        raw.get(4..4 + blen).and_then(|s| core::str::from_utf8(s).ok())
                    } else {
                        None
                    }
                })
                .unwrap_or("")
                .to_owned();

            if let Some(ln_bytes) =
                self.template.instantiate_ln_action(&action_id_str, &payload_str)?
            {
                let mod_id = self.alloc_id();
                let chunk = self.writer.push_dedup(encode_archivable_button_intent_chunk(
                    &ln_bytes, mod_id, w, h,
                )?);
                let inner = DlItem::effect(
                    self.alloc_id(),
                    local_frame,
                    DlEffect::ViewFactory {
                        type_name: "SwiftUI.ArchivableButtonAppIntentModifier".into(),
                        chunk_index: chunk,
                    },
                    node_items,
                );
                node_items = vec![DlItem::effect(
                    self.alloc_id(),
                    local_frame,
                    DlEffect::Properties(PROP_ARCHIVES_INTERACTIVE_CONTROLS),
                    vec![inner],
                )];
            }
        } else if let Some(lnk) = scene.words_of::<Link>(idx) {
            // Interactive link hotspot: `nv.link` -> `Properties(0x08)` + `ArchivableLinkModifier`.
            let href = scene.read_str(lnk, Link::HREF);
            if !href.is_empty() {
                if discovered_url.is_none() {
                    *discovered_url = Some(href.to_owned());
                }
                let mod_id = self.alloc_id();
                let chunk = self.writer.push_dedup(encode_archivable_link_chunk(
                    href, false, mod_id, w, h,
                )?);
                let inner = DlItem::effect(
                    self.alloc_id(),
                    local_frame,
                    DlEffect::ViewFactory {
                        type_name: "SwiftUI.ArchivableLinkModifier".into(),
                        chunk_index: chunk,
                    },
                    node_items,
                );
                node_items = vec![DlItem::effect(
                    self.alloc_id(),
                    local_frame,
                    DlEffect::Properties(PROP_ARCHIVES_INTERACTIVE_CONTROLS),
                    vec![inner],
                )];
            }
        }

        Ok(node_items)
    }
}

/// The filter list a `Visual` resource field holds.
fn filter_list(
    scene: &SceneCursor<'_>,
    visual: &[u32],
    prop: nativeview_store::ResProp<Visual, FilterListRes>,
) -> Option<FilterList> {
    let words = scene.read_resource_words(visual, prop)?;
    FilterListView::new(&words).map(FilterListView::functions)
}

/// SwiftUI `GraphicsFilter`s for the functions with an exact SwiftUI equivalent: blur,
/// saturation, grayscale, contrast, a multiplicative brightness (`ColorMultiply`, for amounts up
/// to 1) and drop shadows. Hue rotation, inversion, sepia, filter opacity and raw matrices have no
/// `GraphicsFilter` in this encoder and are skipped.
fn dl_filters(list: &FilterList) -> Vec<DlFilter> {
    list.sanitized()
        .as_slice()
        .iter()
        .filter_map(|f| match *f {
            Filter::Blur(sigma) if sigma > 0.0 => Some(DlFilter::Blur { radius: sigma, is_opaque: false, dither: false }),
            Filter::Saturate(s) if (s - 1.0).abs() > 1e-4 => Some(DlFilter::Saturation(f64::from(s))),
            Filter::Grayscale(g) if g > 0.0 => Some(DlFilter::Grayscale(f64::from(g))),
            Filter::Contrast(c) if (c - 1.0).abs() > 1e-4 => Some(DlFilter::Contrast(f64::from(c))),
            Filter::Brightness(b) if b < 1.0 => Some(DlFilter::ColorMultiply(ColorHdr::from_srgb_f32(b, b, b, 1.0))),
            Filter::DropShadow { x, y, blur, color, .. } if color.a() > 0 => Some(DlFilter::Shadow(ShadowStyle {
                color: ColorHdr::from_rgba(color),
                radius: blur,
                offset: Vec2::new(x, y),
                inset: false,
            })),
            _ => None,
        })
        .collect()
}
