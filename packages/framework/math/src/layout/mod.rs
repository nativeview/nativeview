//! Deterministic TeX-inspired 2D box layout engine for pure-Rust mathematical typesetting.

mod blocks;
mod geometry;

use std::fmt::Write as _;

use crate::ast::{MathDisplayMode, MathFontStyle, MathNode};
use crate::symbols::apply_unicode_math_alphabet;

use self::blocks::{layout_accent, layout_big_op, layout_delimited, layout_matrix};
use self::geometry::{estimate_text_width, operator_side_padding, translate_item};

/// Configuration for [`layout_math`].
#[derive(Debug, Clone, PartialEq)]
pub struct MathLayoutConfig {
    /// Base font size in logical pixels/points (clamped `>= 4.0`, default `18.0`).
    pub font_size: f32,
    /// Display or inline layout mode.
    pub display: MathDisplayMode,
}

impl Default for MathLayoutConfig {
    fn default() -> Self {
        Self {
            font_size: 18.0,
            display: MathDisplayMode::Display,
        }
    }
}

/// Visual font style attached to a laid-out glyph run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct GlyphStyle {
    /// Slanted italic rendering (enabled by default for math variables).
    pub italic: bool,
    /// Bold weight (`700`).
    pub bold: bool,
    /// Sans-serif family override.
    pub sans_serif: bool,
    /// Monospace family override.
    pub monospace: bool,
}

/// Positioned drawing primitive produced by [`layout_math`].
///
/// Coordinates use a top-down Y axis where `y = 0.0` is the top edge of the enclosing [`MathBox`]
/// and `y = math_box.ascent` is the primary math baseline.
#[derive(Debug, Clone, PartialEq)]
pub enum MathDrawItem {
    /// Positioned text/symbol glyph run anchored at `(x, baseline_y)`.
    Glyph {
        /// Horizontal left origin.
        x: f32,
        /// Baseline Y coordinate.
        y: f32,
        /// Rendered Unicode string.
        text: String,
        /// Font size in logical pixels.
        font_size: f32,
        /// Typographic style flags.
        style: GlyphStyle,
        /// Optional validated foreground color override.
        color: Option<String>,
    },
    /// Filled horizontal or vertical rule (fraction bar, overline, underline).
    Rule {
        /// Left X coordinate.
        x: f32,
        /// Top Y coordinate.
        y: f32,
        /// Rule width.
        width: f32,
        /// Rule height (thickness).
        height: f32,
        /// Optional validated color override.
        color: Option<String>,
    },
    /// Vector path primitive (radical hook, stretched delimiters, wide accents).
    Path {
        /// SVG-compatible path data (`M`, `L`, `Q`, `C`, `Z`) in box coordinates.
        d: String,
        /// Stroke width in logical pixels (ignored when `fill` is `true` and stroke is `0.0`).
        stroke_width: f32,
        /// Whether the path is filled instead of stroked.
        fill: bool,
        /// Optional validated color override.
        color: Option<String>,
    },
}

/// Measured 2D mathematical box with baseline metrics and positioned primitives.
#[derive(Debug, Clone, PartialEq)]
pub struct MathBox {
    /// Total horizontal advance width.
    pub width: f32,
    /// Distance from top edge (`y = 0`) down to the primary math baseline.
    pub ascent: f32,
    /// Distance from primary math baseline down to bottom edge.
    pub descent: f32,
    /// Positioned draw primitives in box-local coordinates.
    pub items: Vec<MathDrawItem>,
}

impl MathBox {
    /// Total vertical height (`ascent + descent`).
    #[must_use]
    pub fn height(&self) -> f32 {
        self.ascent + self.descent
    }

    /// Y coordinate of the primary math baseline from the top edge (`self.ascent`).
    #[must_use]
    pub fn baseline(&self) -> f32 {
        self.ascent
    }

    pub(super) fn empty(font_size: f32) -> Self {
        Self {
            width: 0.0,
            ascent: font_size * 0.72,
            descent: font_size * 0.22,
            items: Vec::new(),
        }
    }

    pub(super) fn shift_and_append(&mut self, other: MathBox, dx: f32, dy: f32) {
        self.items.reserve(other.items.len());
        for item in other.items {
            self.items.push(translate_item(item, dx, dy));
        }
    }
}

#[derive(Clone)]
pub(super) struct LayoutCtx {
    pub(super) font_size: f32,
    pub(super) min_font_size: f32,
    pub(super) display: MathDisplayMode,
    pub(super) font_style: Option<MathFontStyle>,
    pub(super) color: Option<String>,
}

impl LayoutCtx {
    pub(super) fn script_ctx(&self) -> Self {
        Self {
            font_size: (self.font_size * 0.72).max(self.min_font_size),
            display: MathDisplayMode::Inline,
            ..self.clone()
        }
    }

    pub(super) fn frac_child_ctx(&self, display_mode: MathDisplayMode) -> Self {
        let scale = if display_mode == MathDisplayMode::Display {
            0.92
        } else {
            0.76
        };
        Self {
            font_size: (self.font_size * scale).max(self.min_font_size),
            display: MathDisplayMode::Inline,
            ..self.clone()
        }
    }

    pub(super) fn axis_height(&self) -> f32 {
        self.font_size * 0.26
    }

    pub(super) fn rule_thickness(&self) -> f32 {
        (self.font_size * 0.06).max(1.0)
    }

    pub(super) fn glyph_style(&self, default_italic: bool) -> GlyphStyle {
        match self.font_style {
            None => GlyphStyle {
                italic: default_italic,
                ..GlyphStyle::default()
            },
            Some(MathFontStyle::Bold) => GlyphStyle {
                bold: true,
                ..GlyphStyle::default()
            },
            Some(MathFontStyle::BoldItalic) => GlyphStyle {
                bold: true,
                italic: true,
                ..GlyphStyle::default()
            },
            Some(MathFontStyle::Italic) => GlyphStyle {
                italic: true,
                ..GlyphStyle::default()
            },
            Some(MathFontStyle::SansSerif) => GlyphStyle {
                sans_serif: true,
                ..GlyphStyle::default()
            },
            Some(MathFontStyle::Monospace) => GlyphStyle {
                monospace: true,
                ..GlyphStyle::default()
            },
            Some(
                MathFontStyle::Roman
                | MathFontStyle::BlackboardBold
                | MathFontStyle::Calligraphic
                | MathFontStyle::Fraktur,
            ) => GlyphStyle::default(),
        }
    }
}

/// Performs deterministic 2D TeX box layout for `node`.
#[must_use]
pub fn layout_math(node: &MathNode, config: &MathLayoutConfig) -> MathBox {
    let base_size = sanitize_size(config.font_size);
    let ctx = LayoutCtx {
        font_size: base_size,
        min_font_size: (base_size * 0.5).max(7.0),
        display: config.display,
        font_style: None,
        color: None,
    };
    layout_node(node, &ctx)
}

fn sanitize_size(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(4.0, 256.0)
    } else {
        18.0
    }
}

pub(super) fn layout_node(node: &MathNode, ctx: &LayoutCtx) -> MathBox {
    match node {
        MathNode::Row(items) => layout_row(items, ctx),
        MathNode::Number(n) => layout_text(n, false, ctx),
        MathNode::Ident(id) => {
            let styled_text = ctx
                .font_style
                .map_or_else(|| id.clone(), |st| apply_unicode_math_alphabet(id, st));
            layout_text(&styled_text, true, ctx)
        }
        MathNode::Text(text) => {
            let styled_text = ctx
                .font_style
                .map_or_else(|| text.clone(), |st| apply_unicode_math_alphabet(text, st));
            layout_text(&styled_text, false, ctx)
        }
        MathNode::Operator(op) => layout_operator(op, ctx),
        MathNode::Space(sp) => MathBox {
            width: (sp.em_width() * ctx.font_size).max(-ctx.font_size * 0.25),
            ascent: ctx.font_size * 0.5,
            descent: 0.0,
            items: Vec::new(),
        },
        MathNode::Frac {
            num,
            den,
            display_override,
            has_rule,
        } => layout_frac(
            num,
            den,
            display_override.unwrap_or(ctx.display),
            *has_rule,
            ctx,
        ),
        MathNode::Sqrt { index, radicand } => layout_sqrt(index.as_deref(), radicand, ctx),
        MathNode::Script { base, sup, sub } => {
            layout_script(base, sup.as_deref(), sub.as_deref(), ctx)
        }
        MathNode::BigOp {
            symbol,
            lower,
            upper,
            limits,
            ..
        } => layout_big_op(symbol, lower.as_deref(), upper.as_deref(), *limits, ctx),
        MathNode::Delimited { left, right, body } => layout_delimited(left, right, body, ctx),
        MathNode::Accent { kind, body } => layout_accent(*kind, body, ctx),
        MathNode::Matrix { env, rows } => layout_matrix(*env, rows, ctx),
        MathNode::Styled { style, body } => {
            let mut next = ctx.clone();
            next.font_style = Some(*style);
            layout_node(body, &next)
        }
        MathNode::Colored { color, body } => {
            let mut next = ctx.clone();
            if color.eq_ignore_ascii_case("currentcolor") {
                next.color = None;
            } else {
                next.color = Some(color.clone());
            }
            layout_node(body, &next)
        }
    }
}

pub(super) fn layout_text(text: &str, default_italic: bool, ctx: &LayoutCtx) -> MathBox {
    if text.is_empty() {
        return MathBox::empty(ctx.font_size);
    }
    let style = ctx.glyph_style(default_italic);
    let width = estimate_text_width(text, ctx.font_size, style);
    let ascent = ctx.font_size * 0.78;
    let descent = ctx.font_size * 0.24;
    MathBox {
        width,
        ascent,
        descent,
        items: vec![MathDrawItem::Glyph {
            x: 0.0,
            y: ascent,
            text: text.to_owned(),
            font_size: ctx.font_size,
            style,
            color: ctx.color.clone(),
        }],
    }
}

fn layout_operator(op: &str, ctx: &LayoutCtx) -> MathBox {
    let style = ctx.glyph_style(false);
    let pad = operator_side_padding(op) * ctx.font_size;
    let glyph_w = estimate_text_width(op, ctx.font_size, style);
    let ascent = ctx.font_size * 0.78;
    let descent = ctx.font_size * 0.24;
    MathBox {
        width: glyph_w + 2.0 * pad,
        ascent,
        descent,
        items: vec![MathDrawItem::Glyph {
            x: pad,
            y: ascent,
            text: op.to_owned(),
            font_size: ctx.font_size,
            style,
            color: ctx.color.clone(),
        }],
    }
}

fn layout_row(items: &[MathNode], ctx: &LayoutCtx) -> MathBox {
    if items.is_empty() {
        return MathBox::empty(ctx.font_size);
    }
    let boxes: Vec<MathBox> = items.iter().map(|n| layout_node(n, ctx)).collect();
    let max_ascent = boxes
        .iter()
        .map(|b| b.ascent)
        .fold(ctx.font_size * 0.72, f32::max);
    let max_descent = boxes
        .iter()
        .map(|b| b.descent)
        .fold(ctx.font_size * 0.22, f32::max);

    let mut out = MathBox {
        width: 0.0,
        ascent: max_ascent,
        descent: max_descent,
        items: Vec::new(),
    };
    let mut cursor_x = 0.0f32;
    let mut max_x = 0.0f32;
    for b in boxes {
        let dy = max_ascent - b.ascent;
        let advance = b.width;
        out.shift_and_append(b, cursor_x, dy);
        max_x = max_x.max(cursor_x + advance);
        cursor_x = (cursor_x + advance).max(0.0);
    }
    out.width = max_x.max(cursor_x);
    out
}

fn layout_frac(
    num: &MathNode,
    den: &MathNode,
    mode: MathDisplayMode,
    has_rule: bool,
    ctx: &LayoutCtx,
) -> MathBox {
    let child_ctx = ctx.frac_child_ctx(mode);
    let num_box = layout_node(num, &child_ctx);
    let den_box = layout_node(den, &child_ctx);

    let pad_x = ctx.font_size * 0.14;
    let gap = ctx.font_size * if has_rule { 0.14 } else { 0.18 };
    let rule_h = if has_rule { ctx.rule_thickness() } else { 0.0 };
    let content_w = num_box.width.max(den_box.width);
    let width = content_w + 2.0 * pad_x;

    let axis = ctx.axis_height();
    let num_h = num_box.height();
    let den_h = den_box.height();

    let ascent = (num_h + gap + rule_h * 0.5 + axis).max(ctx.font_size * 0.78);
    let descent = (den_h + gap + rule_h * 0.5 - axis).max(ctx.font_size * 0.24);
    let rule_y = ascent - axis - rule_h * 0.5;

    let num_x = (width - num_box.width) * 0.5;
    let num_y = rule_y - gap - num_h;
    let den_x = (width - den_box.width) * 0.5;
    let den_y = rule_y + rule_h + gap;

    let mut out = MathBox {
        width,
        ascent,
        descent,
        items: Vec::new(),
    };
    out.shift_and_append(num_box, num_x, num_y);
    if has_rule {
        out.items.push(MathDrawItem::Rule {
            x: pad_x * 0.4,
            y: rule_y,
            width: (width - pad_x * 0.8).max(1.0),
            height: rule_h,
            color: ctx.color.clone(),
        });
    }
    out.shift_and_append(den_box, den_x, den_y);
    out
}

fn layout_sqrt(index: Option<&MathNode>, radicand: &MathNode, ctx: &LayoutCtx) -> MathBox {
    let rad_box = layout_node(radicand, ctx);
    let stroke = ctx.rule_thickness();
    let top_pad = ctx.font_size * 0.18 + stroke;
    let right_pad = ctx.font_size * 0.10;
    let hook_w = ctx.font_size * 0.58;

    let idx_box = index.map(|idx| {
        let mut idx_ctx = ctx.script_ctx();
        idx_ctx.font_size = (ctx.font_size * 0.56).max(ctx.min_font_size);
        layout_node(idx, &idx_ctx)
    });
    let idx_extra_x = idx_box
        .as_ref()
        .map_or(0.0, |b| (b.width - hook_w * 0.36).max(0.0));

    let base_ascent = rad_box.ascent + top_pad;
    let descent = rad_box.descent + stroke * 0.5;
    let base_h = base_ascent + descent;
    let base_knee_y = base_h * 0.58;
    let hook_peak_lift = ctx.font_size * 0.08;
    let extra_top = idx_box.as_ref().map_or(0.0, |ib| {
        (ib.height() + stroke + hook_peak_lift - base_knee_y).max(0.0)
    });

    let ascent = base_ascent + extra_top;
    let total_h = ascent + descent;
    let rad_x = idx_extra_x + hook_w;
    let width = rad_x + rad_box.width + right_pad;

    let hook_start_x = idx_extra_x + stroke * 0.5;
    let knee_y = extra_top + base_knee_y;
    let dip_x = idx_extra_x + hook_w * 0.42;
    let dip_y = total_h - stroke;
    let top_y = extra_top + stroke * 0.7;
    let mut d = String::with_capacity(96);
    let _ = write!(
        d,
        "M {x0:.2} {y0:.2} L {x1:.2} {y1:.2} L {x2:.2} {y2:.2} L {x3:.2} {y3:.2} L {x4:.2} {y3:.2}",
        x0 = hook_start_x,
        y0 = knee_y,
        x1 = hook_start_x + hook_w * 0.16,
        y1 = knee_y - hook_peak_lift,
        x2 = dip_x,
        y2 = dip_y,
        x3 = rad_x - stroke * 0.4,
        y3 = top_y,
        x4 = width - right_pad * 0.3,
    );

    let mut out = MathBox {
        width,
        ascent,
        descent,
        items: vec![MathDrawItem::Path {
            d,
            stroke_width: stroke,
            fill: false,
            color: ctx.color.clone(),
        }],
    };
    if let Some(ib) = idx_box {
        let ix = (idx_extra_x + hook_w * 0.36 - ib.width).max(0.0);
        let iy = (knee_y - hook_peak_lift - ib.height() - stroke).max(0.0);
        out.shift_and_append(ib, ix, iy);
    }
    out.shift_and_append(rad_box, rad_x, extra_top + top_pad);
    out
}

fn layout_script(
    base: &MathNode,
    sup: Option<&MathNode>,
    sub: Option<&MathNode>,
    ctx: &LayoutCtx,
) -> MathBox {
    let base_box = layout_node(base, ctx);
    let sc = ctx.script_ctx();
    let sup_box = sup.map(|s| layout_node(s, &sc));
    let sub_box = sub.map(|s| layout_node(s, &sc));

    let sup_raise = (base_box.ascent * 0.55).max(ctx.font_size * 0.42);
    let sub_drop = (base_box.descent + ctx.font_size * 0.20).max(ctx.font_size * 0.28);

    layout_side_scripts(
        base_box,
        sup_box,
        sub_box,
        sup_raise,
        sub_drop,
        ctx.font_size * 0.04,
        0.0,
        ctx.font_size * 0.14,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn layout_side_scripts(
    base_box: MathBox,
    sup_box: Option<MathBox>,
    sub_box: Option<MathBox>,
    mut sup_raise: f32,
    mut sub_drop: f32,
    script_gap_x: f32,
    trailing_pad: f32,
    min_vgap: f32,
) -> MathBox {
    if let (Some(sup), Some(sub)) = (&sup_box, &sub_box) {
        let needed = sup.descent + sub.ascent + min_vgap;
        let current = sup_raise + sub_drop;
        if current < needed {
            let extra = (needed - current) * 0.5;
            sup_raise += extra;
            sub_drop += extra;
        }
    }

    let mut ascent = base_box.ascent;
    let mut descent = base_box.descent;
    if let Some(sb) = &sup_box {
        ascent = ascent.max(sup_raise + sb.ascent);
        descent = descent.max(sb.descent - sup_raise);
    }
    if let Some(sb) = &sub_box {
        ascent = ascent.max(sb.ascent - sub_drop);
        descent = descent.max(sub_drop + sb.descent);
    }

    let script_x = base_box.width + script_gap_x;
    let script_w = sup_box
        .as_ref()
        .map_or(0.0, |b| b.width)
        .max(sub_box.as_ref().map_or(0.0, |b| b.width));

    let mut out = MathBox {
        width: script_x + script_w + trailing_pad,
        ascent,
        descent,
        items: Vec::new(),
    };
    let base_dy = ascent - base_box.ascent;
    out.shift_and_append(base_box, 0.0, base_dy);
    if let Some(sb) = sup_box {
        let dy = ascent - sup_raise - sb.ascent;
        out.shift_and_append(sb, script_x, dy);
    }
    if let Some(sb) = sub_box {
        let dy = ascent + sub_drop - sb.ascent;
        out.shift_and_append(sb, script_x, dy);
    }
    out
}
