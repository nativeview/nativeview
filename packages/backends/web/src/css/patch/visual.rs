//! Patched `Visual` scalar, border, and outline CSS declaration emission.

use nativeview_abi::num::write_i64;
use nativeview_abi::ColorRgba;
use nativeview_store::{prop_written, SemanticColorSlot, Word};
use nativeview_tables::tables::{BorderStyle, CornerRadiusMode, Isolation, Overflow, Visual};

use crate::css::borders::border_style_keyword;
use crate::css::box_shape::{BG_COLOR_VAR, BORDER_COLOR_VAR};
use crate::css::tokens::write_semantic_color_var;
use crate::css::{canonical_f32, write_compact_num, Keyword, WriteCss};

#[derive(Clone, Copy)]
enum PatchColor {
    Concrete(ColorRgba),
    Semantic(SemanticColorSlot),
}

impl PatchColor {
    #[inline]
    fn write_css(self, out: &mut String) {
        match self {
            Self::Concrete(c) => c.write_css(out),
            Self::Semantic(slot) => {
                let _ = write_semantic_color_var(slot, out);
            }
        }
    }
}

pub(super) fn emit_border_decls(
    vw: &[Word],
    vm: &[u32],
    border_sem: Option<SemanticColorSlot>,
    var_color: bool,
    suppress_color: bool,
    out: &mut String,
) {
    let width = prop_written(vm, Visual::BORDER_WIDTH)
        .then(|| canonical_f32(Visual::BORDER_WIDTH.get(vw)).max(0.0));
    let style = prop_written(vm, Visual::BORDER_STYLE).then(|| Visual::BORDER_STYLE.get(vw));
    let color = if suppress_color {
        None
    } else {
        border_sem.map(PatchColor::Semantic).or_else(|| {
            prop_written(vm, Visual::BORDER_COLOR)
                .then(|| PatchColor::Concrete(ColorRgba::from(Visual::BORDER_COLOR.get(vw))))
        })
    };
    let st_kw = border_style_keyword(style.unwrap_or(BorderStyle::Solid));
    if var_color {
        if let Some(w) = width {
            out.push_str("border-style:");
            out.push_str(st_kw);
            out.push_str(";border-width:");
            crate::css::write_px(w, out);
            out.push(';');
        } else if let Some(s) = style {
            out.push_str("border-style:");
            out.push_str(border_style_keyword(s));
            out.push(';');
        }
        if let Some(c) = color {
            out.push_str(BORDER_COLOR_VAR);
            out.push(':');
            c.write_css(out);
            out.push(';');
        }
        return;
    }
    match (width, color) {
        (Some(w), Some(c)) => {
            out.push_str("border:");
            crate::css::write_px(w, out);
            out.push(' ');
            out.push_str(st_kw);
            out.push(' ');
            c.write_css(out);
            out.push(';');
        }
        (Some(w), None) => {
            if let Some(s) = style {
                out.push_str("border-style:");
                out.push_str(border_style_keyword(s));
                out.push(';');
            }
            out.push_str("border-width:");
            crate::css::write_px(w, out);
            out.push(';');
        }
        (None, Some(c)) => {
            if let Some(s) = style {
                out.push_str("border-style:");
                out.push_str(border_style_keyword(s));
                out.push(';');
            }
            out.push_str("border-color:");
            c.write_css(out);
            out.push(';');
        }
        (None, None) => {
            if let Some(s) = style {
                out.push_str("border-style:");
                out.push_str(border_style_keyword(s));
                out.push(';');
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn emit_visual_decls(
    vw: &[Word],
    vm: &[u32],
    bg_sem: Option<SemanticColorSlot>,
    outline_sem: Option<SemanticColorSlot>,
    shape_owns_radius: bool,
    custom_border_shape: bool,
    clear_layered_bg_img: bool,
    out: &mut String,
) {
    if let Some(slot) = bg_sem {
        if clear_layered_bg_img {
            out.push_str("--nv-bg-img:none;");
        }
        out.push_str("background-color:");
        let _ = write_semantic_color_var(slot, out);
        out.push(';');
        if custom_border_shape {
            out.push_str(BG_COLOR_VAR);
            out.push(':');
            let _ = write_semantic_color_var(slot, out);
            out.push(';');
        }
    } else if prop_written(vm, Visual::BACKGROUND) {
        if clear_layered_bg_img {
            out.push_str("--nv-bg-img:none;");
        }
        let color = ColorRgba::from(Visual::BACKGROUND.get(vw));
        out.push_str("background-color:");
        color.write_css(out);
        out.push(';');
        if custom_border_shape {
            out.push_str(BG_COLOR_VAR);
            out.push(':');
            color.write_css(out);
            out.push(';');
        }
    }
    if !shape_owns_radius {
        let concentric = nativeview_tables::usage::concentric_corners_used()
            && prop_written(vm, Visual::CORNER_RADIUS_MODE)
            && Visual::CORNER_RADIUS_MODE.get(vw) == CornerRadiusMode::Concentric;
        if concentric {
            let min_r = if prop_written(vm, Visual::BORDER_RADIUS) {
                Visual::BORDER_RADIUS.get(vw)
            } else {
                0.0
            };
            crate::css::paint::write_concentric_radius_decl(None, None, min_r, out);
        } else if prop_written(vm, Visual::BORDER_RADIUS) {
            out.push_str("border-radius:");
            crate::css::write_px(canonical_f32(Visual::BORDER_RADIUS.get(vw)).max(0.0), out);
            out.push(';');
        }
    }
    let has_ow = prop_written(vm, Visual::OUTLINE_WIDTH);
    let o_style = prop_written(vm, Visual::OUTLINE_STYLE).then(|| Visual::OUTLINE_STYLE.get(vw));
    let o_kw = border_style_keyword(o_style.unwrap_or(BorderStyle::Solid));
    let outline_color = outline_sem.map(PatchColor::Semantic).or_else(|| {
        prop_written(vm, Visual::OUTLINE_COLOR)
            .then(|| PatchColor::Concrete(ColorRgba::from(Visual::OUTLINE_COLOR.get(vw))))
    });
    if o_style == Some(BorderStyle::None) {
        out.push_str("outline:none;");
    } else {
        match (has_ow, outline_color) {
            (true, Some(oc)) => {
                let w = canonical_f32(Visual::OUTLINE_WIDTH.get(vw)).max(0.0);
                if w == 0.0 {
                    out.push_str("outline:0;");
                } else {
                    out.push_str("outline:");
                    crate::css::write_px(w, out);
                    out.push(' ');
                    out.push_str(o_kw);
                    out.push(' ');
                    oc.write_css(out);
                    out.push(';');
                }
            }
            (true, None) => {
                let w = canonical_f32(Visual::OUTLINE_WIDTH.get(vw)).max(0.0);
                if w == 0.0 {
                    out.push_str("outline:0;");
                } else {
                    out.push_str("outline-style:");
                    out.push_str(o_kw);
                    out.push_str(";outline-width:");
                    crate::css::write_px(w, out);
                    out.push(';');
                }
            }
            (false, Some(oc)) => {
                if let Some(s) = o_style {
                    out.push_str("outline-style:");
                    out.push_str(border_style_keyword(s));
                    out.push(';');
                }
                out.push_str("outline-color:");
                oc.write_css(out);
                out.push(';');
            }
            (false, None) => {
                if let Some(s) = o_style {
                    out.push_str("outline-style:");
                    out.push_str(border_style_keyword(s));
                    out.push(';');
                }
            }
        }
    }
    if prop_written(vm, Visual::OUTLINE_OFFSET) {
        out.push_str("outline-offset:");
        crate::css::write_px(canonical_f32(Visual::OUTLINE_OFFSET.get(vw)), out);
        out.push(';');
    }
    if prop_written(vm, Visual::OPACITY) {
        out.push_str("opacity:");
        write_compact_num(canonical_f32(Visual::OPACITY.get(vw)).clamp(0.0, 1.0), out);
        out.push(';');
    }
    if prop_written(vm, Visual::Z_INDEX) {
        out.push_str("z-index:");
        match Visual::Z_INDEX.get(vw) {
            Some(z) => write_i64(out, i64::from(z)),
            None => out.push_str("auto"),
        }
        out.push(';');
    }
    if prop_written(vm, Visual::ISOLATION) {
        out.push_str(match Visual::ISOLATION.get(vw) {
            Isolation::Auto => "isolation:auto;",
            Isolation::Isolate => "isolation:isolate;",
        });
    }
    if prop_written(vm, Visual::MIX_BLEND_MODE) {
        out.push_str("mix-blend-mode:");
        out.push_str(crate::css::paint::blend_mode_css(Visual::MIX_BLEND_MODE.get(vw)));
        out.push(';');
    }
    let has_ox = prop_written(vm, Visual::OVERFLOW_X);
    let has_oy = prop_written(vm, Visual::OVERFLOW_Y);
    match (has_ox, has_oy) {
        (true, true) => {
            let ox = Visual::OVERFLOW_X.get(vw);
            let oy = Visual::OVERFLOW_Y.get(vw);
            if ox == oy {
                out.push_str("overflow:");
                out.push_str(ox.keyword());
                out.push(';');
            } else {
                out.push_str("overflow-x:");
                out.push_str(ox.keyword());
                out.push_str(";overflow-y:");
                out.push_str(oy.keyword());
                out.push(';');
            }
        }
        (true, false) => {
            out.push_str("overflow-x:");
            out.push_str(Visual::OVERFLOW_X.get(vw).keyword());
            out.push(';');
        }
        (false, true) => {
            out.push_str("overflow-y:");
            out.push_str(Visual::OVERFLOW_Y.get(vw).keyword());
            out.push(';');
        }
        (false, false) => {}
    }
    if custom_border_shape {
        if has_ox {
            out.push_str(if Visual::OVERFLOW_X.get(vw) == Overflow::Visible {
                "--nv-bs-vx: ;"
            } else {
                "--nv-bs-vx:initial;"
            });
        }
        if has_oy {
            out.push_str(if Visual::OVERFLOW_Y.get(vw) == Overflow::Visible {
                "--nv-bs-vy: ;"
            } else {
                "--nv-bs-vy:initial;"
            });
        }
    }
}
