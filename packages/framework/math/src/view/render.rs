//! Recursive NativeView flexbox and text tree renderer for [`MathNode`].

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AlignSelf, FontStyle, WhiteSpace};
use nativeview_view::{AnyView, Node, Text};

use crate::ast::{AccentKind, LimitsMode, MathDisplayMode, MathFontStyle, MathNode, MatrixEnv};
use crate::layout::{MathLayoutConfig, layout_math};
use crate::symbols::{apply_unicode_math_alphabet, lookup_named_function, parse_color_rgba};

#[derive(Clone, Copy)]
pub(super) struct ViewCtx {
    pub(super) font_size: f32,
    pub(super) min_font_size: f32,
    pub(super) display: MathDisplayMode,
    pub(super) font_style: Option<MathFontStyle>,
    pub(super) color: Option<ColorRgba>,
    pub(super) base_color: Option<ColorRgba>,
    pub(super) compact: bool,
}

const MATH_SERIF_FONT: &str = "\"STIX Two Math\", \"Cambria Math\", \"Latin Modern Math\", \"Times New Roman\", Georgia, serif";

impl ViewCtx {
    fn script(self) -> Self {
        let scale = if self.compact { 0.64 } else { 0.68 };
        Self {
            font_size: (self.font_size * scale).max(self.min_font_size),
            display: MathDisplayMode::Inline,
            ..self
        }
    }

    fn frac_child(self, mode: MathDisplayMode) -> Self {
        let scale = match (mode, self.compact) {
            (MathDisplayMode::Display, false) => 0.90,
            (MathDisplayMode::Display, true) => 0.76,
            (MathDisplayMode::Inline, false) => 0.78,
            (MathDisplayMode::Inline, true) => 0.68,
        };
        Self {
            font_size: (self.font_size * scale).max(self.min_font_size),
            display: MathDisplayMode::Inline,
            ..self
        }
    }

    fn text_style(self, default_italic: bool) -> TypedStyle {
        let mut st = TypedStyle::new()
            .font_size(self.font_size)
            .line_height_ratio(1.15)
            .font_family(MATH_SERIF_FONT)
            .white_space(WhiteSpace::NoWrap);
        if let Some(c) = self.color {
            st = st.color(c);
        }
        match self.font_style {
            None => {
                if default_italic {
                    st = st.italic();
                }
            }
            Some(MathFontStyle::Bold) => {
                st = st.font_weight(700).font_style(FontStyle::Normal);
            }
            Some(MathFontStyle::BoldItalic) => {
                st = st.font_weight(700).italic();
            }
            Some(MathFontStyle::Italic) => {
                st = st.italic();
            }
            Some(MathFontStyle::Monospace) => {
                st = st
                    .font_family("ui-monospace, Menlo, Consolas, monospace")
                    .font_style(FontStyle::Normal);
            }
            Some(MathFontStyle::SansSerif) => {
                st = st
                    .font_family("system-ui, -apple-system, sans-serif")
                    .font_style(FontStyle::Normal);
            }
            Some(
                MathFontStyle::Roman
                | MathFontStyle::BlackboardBold
                | MathFontStyle::Calligraphic
                | MathFontStyle::Fraktur,
            ) => {
                st = st.font_style(FontStyle::Normal);
            }
        }
        st
    }

    fn rule_color(self) -> ColorRgba {
        self.color.unwrap_or(ColorRgba::rgb(110, 118, 129))
    }
}

pub(super) fn render_node(node: &MathNode, ctx: &ViewCtx) -> AnyView {
    match node {
        MathNode::Row(items) => {
            let mut children: Vec<AnyView> = Vec::with_capacity(items.len());
            let mut prev: Option<&MathNode> = None;
            for (idx, item) in items.iter().enumerate() {
                let next = items[idx + 1..]
                    .iter()
                    .find(|n| !matches!(n, MathNode::Space(_)));
                let rendered = match item {
                    MathNode::Operator(op) => {
                        render_operator(op, prev_is_prefix_context(prev), ctx)
                    }
                    MathNode::Text(text) if lookup_named_function(text).is_some() => {
                        render_named_function(text, prev, next, ctx)
                    }
                    _ => render_node(item, ctx),
                };
                children.push(rendered);
                if !matches!(item, MathNode::Space(_)) {
                    prev = Some(item);
                }
            }
            AnyView::new(
                Node::new()
                    .style(TypedStyle::row().align_items(FlexAlign::Center))
                    .children(children),
            )
        }
        MathNode::Number(n) => AnyView::new(Text(n.clone()).style(ctx.text_style(false))),
        MathNode::Ident(id) => {
            let rendered = ctx
                .font_style
                .map_or_else(|| id.clone(), |st| apply_unicode_math_alphabet(id, st));
            let is_italic = matches!(
                ctx.font_style,
                None | Some(MathFontStyle::Italic | MathFontStyle::BoldItalic)
            );
            let mut st = ctx.text_style(true);
            if is_italic {
                st = st.padding_right(ctx.font_size * 0.05);
            }
            AnyView::new(Text(rendered).style(st))
        }
        MathNode::Text(text) => {
            let rendered = ctx
                .font_style
                .map_or_else(|| text.clone(), |st| apply_unicode_math_alphabet(text, st));
            AnyView::new(Text(rendered).style(ctx.text_style(false)))
        }
        MathNode::Operator(op) => render_operator(op, true, ctx),
        MathNode::Space(sp) => {
            let scale = if ctx.compact { 0.75 } else { 1.0 };
            let px = (sp.em_width() * ctx.font_size * scale).max(0.0);
            AnyView::new(Node::new().style(TypedStyle::new().width_px(px).height_px(1.0)))
        }
        MathNode::Frac {
            num,
            den,
            display_override,
            has_rule,
        } => render_frac(num, den, *display_override, *has_rule, ctx),
        MathNode::Sqrt { index, radicand } => render_sqrt(index.as_deref(), radicand, ctx),
        MathNode::Script { base, sup, sub } => {
            render_script(base, sup.as_deref(), sub.as_deref(), ctx)
        }
        MathNode::BigOp {
            symbol,
            lower,
            upper,
            limits,
            ..
        } => render_big_op(symbol, lower.as_deref(), upper.as_deref(), *limits, ctx),
        MathNode::Delimited { left, right, body } => render_delimited(left, right, body, ctx),
        MathNode::Accent { kind, body } => render_accent(*kind, body, ctx),
        MathNode::Matrix { env, rows } => render_matrix(*env, rows, ctx),
        MathNode::Styled { style, body } => {
            let mut next = *ctx;
            next.font_style = Some(*style);
            render_node(body, &next)
        }
        MathNode::Colored { color, body } => {
            let mut next = *ctx;
            if color.eq_ignore_ascii_case("currentcolor") {
                next.color = ctx.base_color;
            } else if let Some((r, g, b, a)) = parse_color_rgba(color) {
                next.color = Some(ColorRgba::rgba(r, g, b, a));
            }
            render_node(body, &next)
        }
    }
}

fn is_named_func_node(node: Option<&MathNode>) -> bool {
    matches!(node, Some(MathNode::Text(t)) if lookup_named_function(t).is_some())
}

fn next_suppresses_func_space(next: Option<&MathNode>) -> bool {
    match next {
        None => true,
        Some(MathNode::Operator(op)) => matches!(
            op.as_str(),
            "(" | "[" | "{" | ")" | "]" | "}" | "," | ";" | "." | "!" | "/"
        ),
        Some(MathNode::Delimited { .. }) => true,
        _ => false,
    }
}

fn render_named_function(
    text: &str,
    prev: Option<&MathNode>,
    next: Option<&MathNode>,
    ctx: &ViewCtx,
) -> AnyView {
    let pad = ctx.font_size * if ctx.compact { 0.12 } else { 0.16 };
    let mut st = ctx.text_style(false);
    if !prev_is_prefix_context(prev) && !is_named_func_node(prev) {
        st = st.padding_left(pad);
    }
    if !next_suppresses_func_space(next) {
        st = st.padding_right(pad);
    }
    let rendered = ctx
        .font_style
        .map_or_else(|| text.to_owned(), |s| apply_unicode_math_alphabet(text, s));
    AnyView::new(Text(rendered).style(st))
}

fn prev_is_prefix_context(prev: Option<&MathNode>) -> bool {
    match prev {
        None => true,
        Some(MathNode::Operator(op)) => !matches!(op.as_str(), ")" | "]" | "}" | "!" | "′"),
        Some(MathNode::BigOp { .. }) => true,
        _ => false,
    }
}

fn render_operator(op: &str, unary: bool, ctx: &ViewCtx) -> AnyView {
    let rel_pad = if ctx.compact { 0.14 } else { 0.22 };
    let bin_pad = if ctx.compact { 0.09 } else { 0.15 };
    let mut st = ctx.text_style(false);
    match op {
        "," | ";" => {
            st = st.padding_right(ctx.font_size * if ctx.compact { 0.12 } else { 0.18 });
        }
        "=" | "≠" | "<" | ">" | "≤" | "≥" | "≈" | "≡" | "≅" | "∼" | "≍" | "≪" | "≫" | "≺" | "≻"
        | "⪯" | "⪰" | "→" | "←" | "↦" | "⇒" | "⇐" | "⇔" | "⟹" | "⟺" | "∈" | "∉" | "⊂" | "⊃"
        | "⊆" | "⊇" | "⊥" | "∥" => {
            st = st.padding_x(ctx.font_size * rel_pad);
        }
        "+" | "−" | "-" | "±" | "∓" => {
            if !unary {
                st = st.padding_x(ctx.font_size * bin_pad);
            }
        }
        "×" | "÷" | "·" | "∪" | "∩" => {
            st = st.padding_x(ctx.font_size * bin_pad);
        }
        _ if op.len() > 1 && op.chars().all(|c| c.is_ascii_alphabetic()) => {
            let word_pad = ctx.font_size * if ctx.compact { 0.08 } else { 0.14 };
            st = if unary {
                st.padding_right(word_pad)
            } else {
                st.padding_x(word_pad)
            };
        }
        _ => {}
    }
    AnyView::new(Text(op.to_owned()).style(st))
}

fn render_frac(
    num: &MathNode,
    den: &MathNode,
    display_override: Option<MathDisplayMode>,
    has_rule: bool,
    ctx: &ViewCtx,
) -> AnyView {
    let mode = display_override.unwrap_or(ctx.display);
    let child_ctx = ctx.frac_child(mode);
    let mut children = vec![render_node(num, &child_ctx)];
    if has_rule {
        let rule_h = (ctx.font_size * 0.06).max(1.0);
        let rule_my = ctx.font_size * if ctx.compact { 0.04 } else { 0.08 };
        children.push(AnyView::new(
            Node::new().style(
                TypedStyle::new()
                    .width_pct(100.0)
                    .height_px(rule_h)
                    .margin_y(rule_my)
                    .bg(ctx.rule_color()),
            ),
        ));
    }
    children.push(render_node(den, &child_ctx));
    let pad_x = ctx.font_size * if ctx.compact { 0.06 } else { 0.12 };
    AnyView::new(
        Node::new()
            .style(
                TypedStyle::col()
                    .align_items(FlexAlign::Center)
                    .padding_x(pad_x),
            )
            .children(children),
    )
}

fn render_sqrt(index: Option<&MathNode>, radicand: &MathNode, ctx: &ViewCtx) -> AnyView {
    let rule_h = (ctx.font_size * 0.055).max(1.0);
    let mut parts: Vec<AnyView> = Vec::with_capacity(3);
    if let Some(idx) = index {
        let mut idx_ctx = ctx.script();
        idx_ctx.font_size = (ctx.font_size * 0.56).max(ctx.min_font_size);
        parts.push(AnyView::new(
            Node::new()
                .style(
                    TypedStyle::new()
                        .align_self(AlignSelf::FlexStart)
                        .padding_right(ctx.font_size * 0.03),
                )
                .child(render_node(idx, &idx_ctx)),
        ));
    }
    parts.push(AnyView::new(
        Text("√").style(
            ctx.text_style(false)
                .font_size(ctx.font_size * 1.10)
                .line_height_ratio(1.15),
        ),
    ));
    let overbar = Node::new().style(
        TypedStyle::new()
            .width_pct(100.0)
            .height_px(rule_h)
            .margin_bottom(ctx.font_size * 0.04)
            .bg(ctx.rule_color()),
    );
    let radicand_box = Node::new()
        .style(
            TypedStyle::new()
                .padding_left(ctx.font_size * 0.06)
                .padding_right(ctx.font_size * 0.08),
        )
        .child(render_node(radicand, ctx));
    parts.push(AnyView::new(
        Node::new()
            .style(
                TypedStyle::col()
                    .align_items(FlexAlign::Stretch)
                    .margin_top(-ctx.font_size * 0.045)
                    .margin_left(-ctx.font_size * 0.11),
            )
            .children(vec![AnyView::new(overbar), AnyView::new(radicand_box)]),
    ));
    AnyView::new(
        Node::new()
            .style(TypedStyle::row().align_items(FlexAlign::FlexStart))
            .children(parts),
    )
}

fn render_script(
    base: &MathNode,
    sup: Option<&MathNode>,
    sub: Option<&MathNode>,
    ctx: &ViewCtx,
) -> AnyView {
    let sc = ctx.script();
    let script_pad_l = ctx.font_size * if ctx.compact { 0.01 } else { 0.02 };
    let script_pad_r = ctx.font_size * if ctx.compact { 0.03 } else { 0.05 };
    let shift = ctx.font_size * if ctx.compact { 0.24 } else { 0.30 };
    let script_view = match (sup, sub) {
        (Some(s), None) => AnyView::new(
            Node::new()
                .style(
                    TypedStyle::new()
                        .align_self(AlignSelf::FlexStart)
                        .margin_bottom(shift)
                        .padding_left(script_pad_l)
                        .padding_right(script_pad_r),
                )
                .child(render_node(s, &sc)),
        ),
        (None, Some(s)) => AnyView::new(
            Node::new()
                .style(
                    TypedStyle::new()
                        .align_self(AlignSelf::FlexEnd)
                        .margin_top(shift)
                        .padding_left(script_pad_l)
                        .padding_right(script_pad_r),
                )
                .child(render_node(s, &sc)),
        ),
        (Some(u), Some(l)) => {
            let gap = ctx.font_size * if ctx.compact { 0.10 } else { 0.14 };
            AnyView::new(
                Node::new()
                    .style(
                        TypedStyle::col()
                            .align_items(FlexAlign::FlexStart)
                            .padding_left(script_pad_l)
                            .padding_right(script_pad_r)
                            .gap(gap),
                    )
                    .children(vec![render_node(u, &sc), render_node(l, &sc)]),
            )
        }
        (None, None) => return render_node(base, ctx),
    };
    AnyView::new(
        Node::new()
            .style(TypedStyle::row().align_items(FlexAlign::Center))
            .children(vec![render_node(base, ctx), script_view]),
    )
}

fn render_big_op(
    symbol: &str,
    lower: Option<&MathNode>,
    upper: Option<&MathNode>,
    limits: LimitsMode,
    ctx: &ViewCtx,
) -> AnyView {
    let is_word = symbol.chars().all(|c| c.is_ascii_alphabetic() || c == ' ');
    let op_size = if is_word {
        ctx.font_size
    } else if ctx.display == MathDisplayMode::Display {
        ctx.font_size * if ctx.compact { 1.22 } else { 1.45 }
    } else {
        ctx.font_size * if ctx.compact { 1.05 } else { 1.15 }
    };
    let op_view =
        AnyView::new(Text(symbol.to_owned()).style(ctx.text_style(false).font_size(op_size)));
    let stacked = match limits {
        LimitsMode::Limits => true,
        LimitsMode::NoLimits => false,
        LimitsMode::DisplayLimits => ctx.display == MathDisplayMode::Display,
    };
    let sc = ctx.script();
    if stacked {
        let mut col_children = Vec::with_capacity(3);
        if let Some(u) = upper {
            col_children.push(render_node(u, &sc));
        }
        col_children.push(op_view);
        if let Some(l) = lower {
            col_children.push(render_node(l, &sc));
        }
        let pad_x = ctx.font_size * if ctx.compact { 0.08 } else { 0.14 };
        AnyView::new(
            Node::new()
                .style(
                    TypedStyle::col()
                        .align_items(FlexAlign::Center)
                        .padding_x(pad_x),
                )
                .children(col_children),
        )
    } else {
        let mut side = Vec::with_capacity(2);
        if let Some(u) = upper {
            side.push(render_node(u, &sc));
        }
        if let Some(l) = lower {
            side.push(render_node(l, &sc));
        }
        let mut row_children = vec![op_view];
        if !side.is_empty() {
            row_children.push(AnyView::new(
                Node::new()
                    .style(TypedStyle::col().align_items(FlexAlign::FlexStart))
                    .children(side),
            ));
        }
        let pad_x = ctx.font_size * if ctx.compact { 0.07 } else { 0.12 };
        let row_style = if is_word {
            TypedStyle::row()
                .align_items(FlexAlign::Center)
                .padding_x(pad_x)
        } else {
            TypedStyle::row()
                .align_items(FlexAlign::Center)
                .padding_right(pad_x)
        };
        AnyView::new(Node::new().style(row_style).children(row_children))
    }
}

fn render_delimited(left: &str, right: &str, body: &MathNode, ctx: &ViewCtx) -> AnyView {
    let mut parts = Vec::with_capacity(3);
    let delim_size = ctx.font_size * if ctx.compact { 1.08 } else { 1.15 };
    if !left.is_empty() {
        parts.push(AnyView::new(
            Text(left.to_owned()).style(ctx.text_style(false).font_size(delim_size)),
        ));
    }
    parts.push(render_node(body, ctx));
    if !right.is_empty() {
        parts.push(AnyView::new(
            Text(right.to_owned()).style(ctx.text_style(false).font_size(delim_size)),
        ));
    }
    AnyView::new(
        Node::new()
            .style(TypedStyle::row().align_items(FlexAlign::Center))
            .children(parts),
    )
}

fn render_accent(kind: AccentKind, body: &MathNode, ctx: &ViewCtx) -> AnyView {
    let rule_h = (ctx.font_size * 0.06).max(1.0);
    let body_view = render_node(body, ctx);
    let children = match kind {
        AccentKind::Underline => vec![
            body_view,
            AnyView::new(
                Node::new().style(
                    TypedStyle::new()
                        .width_pct(100.0)
                        .height_px(rule_h)
                        .bg(ctx.rule_color()),
                ),
            ),
        ],
        AccentKind::Bar | AccentKind::Overline => vec![
            AnyView::new(
                Node::new().style(
                    TypedStyle::new()
                        .width_pct(100.0)
                        .height_px(rule_h)
                        .bg(ctx.rule_color()),
                ),
            ),
            body_view,
        ],
        _ => {
            let mark = match kind {
                AccentKind::Hat | AccentKind::WideHat => "^",
                AccentKind::Vec => "→",
                AccentKind::Tilde | AccentKind::WideTilde => "~",
                AccentKind::Dot => "˙",
                AccentKind::Ddot => "¨",
                AccentKind::Bar | AccentKind::Overline | AccentKind::Underline => "",
            };
            return AnyView::new(
                Node::new()
                    .style(
                        TypedStyle::new()
                            .position_relative()
                            .display(nativeview_tables::tables::Display::InlineFlex)
                            .align_items(FlexAlign::Center),
                    )
                    .children(vec![
                        body_view,
                        AnyView::new(
                            Text(mark).style(
                                ctx.text_style(false)
                                    .font_size(ctx.font_size * 0.72)
                                    .line_height_ratio(1.0)
                                    .position_absolute()
                                    .inset_top_px(-ctx.font_size * 0.32)
                                    .inset_left_px(ctx.font_size * 0.12),
                            ),
                        ),
                    ]),
            );
        }
    };
    AnyView::new(
        Node::new()
            .style(TypedStyle::col().align_items(FlexAlign::Center))
            .children(children),
    )
}

fn render_matrix(env: MatrixEnv, rows: &[Vec<MathNode>], ctx: &ViewCtx) -> AnyView {
    let ncols = rows.iter().map(Vec::len).max().unwrap_or(0);
    let measure_cfg = MathLayoutConfig {
        font_size: ctx.font_size,
        display: ctx.display,
    };
    let mut col_widths = vec![0.0f32; ncols];
    for row in rows {
        for (c, cell) in row.iter().enumerate() {
            let w = layout_math(cell, &measure_cfg).width;
            if let Some(slot) = col_widths.get_mut(c) {
                *slot = slot.max(w);
            }
        }
    }

    let cell_pad_x = ctx.font_size * if ctx.compact { 0.14 } else { 0.25 };
    let row_gap = ctx.font_size * if ctx.compact { 0.10 } else { 0.18 };
    let row_views: Vec<AnyView> = rows
        .iter()
        .map(|row| {
            let cells: Vec<AnyView> = (0..ncols)
                .map(|c| {
                    let justify = match env {
                        MatrixEnv::Cases => FlexJustify::FlexStart,
                        MatrixEnv::Aligned if c.is_multiple_of(2) => FlexJustify::FlexEnd,
                        MatrixEnv::Aligned => FlexJustify::FlexStart,
                        _ => FlexJustify::Center,
                    };
                    let mut st = TypedStyle::row()
                        .align_items(FlexAlign::Center)
                        .justify_content(justify)
                        .min_width_px(col_widths[c]);
                    if env == MatrixEnv::Aligned {
                        if c % 2 == 1 && c + 1 < ncols {
                            st = st.padding_right(
                                ctx.font_size * if ctx.compact { 0.50 } else { 0.80 },
                            );
                        }
                    } else {
                        st = st.padding_x(cell_pad_x);
                    }
                    let mut cell_node = Node::new().style(st);
                    if let Some(cell) = row.get(c) {
                        cell_node = cell_node.child(render_node(cell, ctx));
                    }
                    AnyView::new(cell_node)
                })
                .collect();
            AnyView::new(
                Node::new()
                    .style(TypedStyle::row().align_items(FlexAlign::Center))
                    .children(cells),
            )
        })
        .collect();

    let align = match env {
        MatrixEnv::Cases | MatrixEnv::Aligned => FlexAlign::FlexStart,
        _ => FlexAlign::Center,
    };
    let grid = AnyView::new(
        Node::new()
            .style(TypedStyle::col().align_items(align).gap(row_gap))
            .children(row_views),
    );
    let Some((left, right)) = env.delimiters() else {
        return grid;
    };
    let delim_size = ctx.font_size * (1.2 + 0.35 * rows.len().min(4) as f32);
    let mut wrapped = Vec::with_capacity(3);
    if !left.is_empty() {
        wrapped.push(AnyView::new(
            Text(left).style(ctx.text_style(false).font_size(delim_size)),
        ));
    }
    wrapped.push(grid);
    if !right.is_empty() {
        wrapped.push(AnyView::new(
            Text(right).style(ctx.text_style(false).font_size(delim_size)),
        ));
    }
    AnyView::new(
        Node::new()
            .style(TypedStyle::row().align_items(FlexAlign::Center))
            .children(wrapped),
    )
}
