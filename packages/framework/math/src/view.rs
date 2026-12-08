//! Declarative NativeView `view!` component (`MathView`, `MathViewProps`, `math_view`).
//!
//! Renders parsed LaTeX equations natively using standard `Node`, `Text`, `TypedStyle`, and
//! `AriaProps` primitives — zero WebViews, inherits ambient text styling across Skia, Web,
//! Apple/SwiftUI, Android/Compose, GTK4, Qt 6, Windows, and Flutter.

use std::borrow::Cow;
use std::rc::Rc;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, FontStyle, WhiteSpace};
use nativeview_view::{component, AnyView, AriaProps, Match, Node, Text, TextProp, View};

use crate::ast::{
    AccentKind, LimitsMode, MathDisplayMode, MathFontStyle, MathNode, MatrixEnv,
};
use crate::parser::parse_math;
use crate::speech::math_to_spoken_text;
use crate::symbols::{apply_unicode_math_alphabet, parse_color_rgba};

/// Rendering strategy for [`MathView`] / [`math_view`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum MathRenderMode {
    /// Native flexbox + typography tree rendered with platform text primitives on every host.
    #[default]
    Native,
    /// Compact structured layout emitting explicit SVG-aligned spacing and vector-ready metrics.
    ///
    /// For raw vector SVG markup (radicals, stretchy delimiters, fraction bars), call
    /// [`crate::render_math_svg`] or [`crate::math_svg_string`].
    Compact,
}

/// Programmatic configuration struct for [`math_view`].
#[derive(Debug, Clone, PartialEq)]
pub struct MathViewProps {
    /// LaTeX math expression string.
    pub tex: String,
    /// Display (block) or inline presentation mode.
    pub display: MathDisplayMode,
    /// Base font size in logical points (default `18.0`).
    pub font_size: f32,
    /// Optional explicit foreground color; inherits theme/parent text color when `None`.
    pub color: Option<ColorRgba>,
    /// Optional explicit screen-reader label override; defaults to spoken English when `None`.
    pub aria_label: Option<String>,
    /// Optional `test_id` attached to the root math container node.
    pub test_id: Option<String>,
    /// Layout rendering mode.
    pub mode: MathRenderMode,
}

impl MathViewProps {
    /// Creates props for a display-mode equation with default `18.0` pt typography.
    #[must_use]
    pub fn new(tex: impl Into<String>) -> Self {
        Self {
            tex: tex.into(),
            display: MathDisplayMode::Display,
            font_size: 18.0,
            color: None,
            aria_label: None,
            test_id: None,
            mode: MathRenderMode::Native,
        }
    }

    /// Sets [`MathDisplayMode`] (`Display` or `Inline`).
    #[must_use]
    pub const fn display(mut self, display: MathDisplayMode) -> Self {
        self.display = display;
        self
    }

    /// Sets the base font size in logical points.
    #[must_use]
    pub const fn font_size(mut self, font_size: f32) -> Self {
        self.font_size = font_size;
        self
    }

    /// Sets an explicit foreground color.
    #[must_use]
    pub const fn color(mut self, color: ColorRgba) -> Self {
        self.color = Some(color);
        self
    }

    /// Overrides the generated spoken-text screen-reader label.
    #[must_use]
    pub fn aria_label(mut self, label: impl Into<String>) -> Self {
        self.aria_label = Some(label.into());
        self
    }

    /// Attaches a `test_id` to the root equation container.
    #[must_use]
    pub fn test_id(mut self, id: impl Into<String>) -> Self {
        self.test_id = Some(id.into());
        self
    }

    /// Selects the [`MathRenderMode`].
    #[must_use]
    pub const fn mode(mut self, mode: MathRenderMode) -> Self {
        self.mode = mode;
        self
    }
}

/// Constructs a [`MathView`] from a [`MathViewProps`] configuration struct.
pub fn math_view(props: MathViewProps) -> impl View {
    MathView::builder()
        .tex(props.tex)
        .display(props.display)
        .font_size(props.font_size)
        .color(props.color)
        .aria_label(props.aria_label)
        .test_id(props.test_id)
        .mode(props.mode)
        .build()
}

/// Declarative NativeView LaTeX math component usable inside `view!` or via `MathView::new(...)`.
///
/// Renders equations natively with zero WebViews across Skia, Web, Apple/SwiftUI, Android/Compose,
/// GTK4, Qt 6, Windows, and Flutter, while attaching an accessible spoken-text screen-reader label
/// (`AriaRole::Image`) that updates reactively whenever `tex` changes.
#[component]
pub fn MathView(
    /// LaTeX math expression (static string or reactive signal/closure).
    tex: TextProp,
    /// Presentation mode (`Display` or `Inline`).
    #[prop(default)]
    display: MathDisplayMode,
    /// Base font size in logical points (`>= 6.0`, default `18.0`).
    #[prop(default = 18.0)]
    font_size: f32,
    /// Optional explicit foreground color (inherits theme color when `None`).
    #[prop(default)]
    color: Option<ColorRgba>,
    /// Optional screen-reader label override (defaults to `math_to_spoken_text`).
    #[prop(default)]
    aria_label: Option<String>,
    /// Optional `test_id` attached to the root math container node.
    #[prop(default)]
    test_id: Option<String>,
    /// Rendering layout mode.
    #[prop(default)]
    mode: MathRenderMode,
) -> impl View {
    let tex = Rc::new(tex);
    let tex_for_aria = Rc::clone(&tex);
    let tex_for_body = Rc::clone(&tex);
    let aria_override = aria_label;
    let base_size = if font_size.is_finite() {
        font_size.clamp(6.0, 256.0)
    } else {
        18.0
    };

    let mut root_style = TypedStyle::row()
        .align_items(FlexAlign::Center)
        .font_size(base_size)
        .white_space(WhiteSpace::NoWrap);
    if display == MathDisplayMode::Display {
        root_style = root_style
            .justify_content(FlexJustify::Center)
            .padding_y(base_size * 0.25);
    }
    if let Some(c) = color {
        root_style = root_style.color(c);
    }

    let aria = AriaProps::new().role(AriaRole::Image).label(move || {
        if let Some(ref explicit) = aria_override {
            return Some(explicit.clone());
        }
        let parsed = parse_math(&tex_for_aria.get());
        Some(math_to_spoken_text(&parsed.ast))
    });

    Node::new()
        .test_id(test_id)
        .aria(aria)
        .style(root_style)
        .child(Match::new(
            move || tex_for_body.get(),
            move |source: &Cow<'static, str>| {
                let parsed = parse_math(source);
                let ctx = ViewCtx {
                    font_size: base_size,
                    min_font_size: (base_size * 0.5).max(8.0),
                    display,
                    font_style: None,
                    color,
                    compact: mode == MathRenderMode::Compact,
                };
                render_node(&parsed.ast, &ctx)
            },
        ))
}

#[derive(Clone, Copy)]
struct ViewCtx {
    font_size: f32,
    min_font_size: f32,
    display: MathDisplayMode,
    font_style: Option<MathFontStyle>,
    color: Option<ColorRgba>,
    compact: bool,
}

impl ViewCtx {
    fn script(self) -> Self {
        Self {
            font_size: (self.font_size * 0.72).max(self.min_font_size),
            display: MathDisplayMode::Inline,
            ..self
        }
    }

    fn frac_child(self, mode: MathDisplayMode) -> Self {
        let scale = if mode == MathDisplayMode::Display && !self.compact {
            0.90
        } else {
            0.78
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
                MathFontStyle::Roman | MathFontStyle::BlackboardBold | MathFontStyle::Calligraphic,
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

fn render_node(node: &MathNode, ctx: &ViewCtx) -> AnyView {
    match node {
        MathNode::Row(items) => {
            let children: Vec<AnyView> = items.iter().map(|n| render_node(n, ctx)).collect();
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
            AnyView::new(Text(rendered).style(ctx.text_style(true)))
        }
        MathNode::Text(text) => {
            let rendered = ctx
                .font_style
                .map_or_else(|| text.clone(), |st| apply_unicode_math_alphabet(text, st));
            AnyView::new(Text(rendered).style(ctx.text_style(false)))
        }
        MathNode::Operator(op) => {
            let pad = match op.as_str() {
                "=" | "≠" | "<" | ">" | "≤" | "≥" | "≈" | "≡" | "→" | "←" | "⇒" | "⇐" | "⇔"
                | "⟹" | "⟺" | "∈" | "∉" | "⊂" | "⊃" | "⊆" | "⊇" => ctx.font_size * 0.20,
                "+" | "−" | "-" | "±" | "∓" | "×" | "÷" | "·" | "∪" | "∩" => {
                    ctx.font_size * 0.14
                }
                _ => 0.0,
            };
            let mut st = ctx.text_style(false);
            if pad > 0.0 {
                st = st.padding_x(pad);
            }
            AnyView::new(Text(op.clone()).style(st))
        }
        MathNode::Space(sp) => {
            let px = (sp.em_width() * ctx.font_size).max(0.0);
            AnyView::new(Node::new().style(TypedStyle::new().width_px(px).height_px(1.0)))
        }
        MathNode::Frac {
            num,
            den,
            display_override,
            has_rule,
        } => {
            let mode = display_override.unwrap_or(ctx.display);
            let child_ctx = ctx.frac_child(mode);
            let mut children = vec![render_node(num, &child_ctx)];
            if *has_rule {
                let rule_h = (ctx.font_size * 0.06).max(1.0);
                children.push(AnyView::new(
                    Node::new().style(
                        TypedStyle::new()
                            .width_pct(100.0)
                            .height_px(rule_h)
                            .margin_y(ctx.font_size * 0.08)
                            .bg(ctx.rule_color()),
                    ),
                ));
            }
            children.push(render_node(den, &child_ctx));
            AnyView::new(
                Node::new()
                    .style(
                        TypedStyle::col()
                            .align_items(FlexAlign::Center)
                            .padding_x(ctx.font_size * 0.12),
                    )
                    .children(children),
            )
        }
        MathNode::Sqrt { index, radicand } => {
            let rule_h = (ctx.font_size * 0.06).max(1.0);
            let mut parts: Vec<AnyView> = Vec::with_capacity(3);
            if let Some(idx) = index {
                let mut idx_ctx = ctx.script();
                idx_ctx.font_size = (ctx.font_size * 0.58).max(ctx.min_font_size);
                parts.push(AnyView::new(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .align_self(nativeview_tables::tables::AlignSelf::FlexStart)
                                .padding_right(ctx.font_size * 0.04),
                        )
                        .child(render_node(idx, &idx_ctx)),
                ));
            }
            parts.push(AnyView::new(
                Text("√").style(ctx.text_style(false).font_size(ctx.font_size * 1.12)),
            ));
            let overbar = Node::new().style(
                TypedStyle::new()
                    .width_pct(100.0)
                    .height_px(rule_h)
                    .bg(ctx.rule_color()),
            );
            parts.push(AnyView::new(
                Node::new()
                    .style(TypedStyle::col().align_items(FlexAlign::Stretch))
                    .children(vec![AnyView::new(overbar), render_node(radicand, ctx)]),
            ));
            AnyView::new(
                Node::new()
                    .style(TypedStyle::row().align_items(FlexAlign::Center))
                    .children(parts),
            )
        }
        MathNode::Script { base, sup, sub } => {
            let sc = ctx.script();
            let mut scripts: Vec<AnyView> = Vec::with_capacity(2);
            if let Some(s) = sup {
                scripts.push(AnyView::new(
                    Node::new()
                        .style(TypedStyle::new().margin_bottom(ctx.font_size * 0.22))
                        .child(render_node(s, &sc)),
                ));
            }
            if let Some(s) = sub {
                scripts.push(AnyView::new(
                    Node::new()
                        .style(TypedStyle::new().margin_top(ctx.font_size * 0.22))
                        .child(render_node(s, &sc)),
                ));
            }
            let script_col = Node::new()
                .style(
                    TypedStyle::col()
                        .align_items(FlexAlign::FlexStart)
                        .padding_left(ctx.font_size * 0.03),
                )
                .children(scripts);
            AnyView::new(
                Node::new()
                    .style(TypedStyle::row().align_items(FlexAlign::Center))
                    .children(vec![render_node(base, ctx), AnyView::new(script_col)]),
            )
        }
        MathNode::BigOp {
            symbol,
            lower,
            upper,
            limits,
            ..
        } => {
            let is_word = symbol.chars().all(|c| c.is_ascii_alphabetic() || c == ' ');
            let op_size = if is_word {
                ctx.font_size
            } else if ctx.display == MathDisplayMode::Display {
                ctx.font_size * 1.45
            } else {
                ctx.font_size * 1.15
            };
            let op_view = AnyView::new(
                Text(symbol.clone()).style(ctx.text_style(false).font_size(op_size)),
            );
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
                AnyView::new(
                    Node::new()
                        .style(
                            TypedStyle::col()
                                .align_items(FlexAlign::Center)
                                .padding_x(ctx.font_size * 0.14),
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
                AnyView::new(
                    Node::new()
                        .style(
                            TypedStyle::row()
                                .align_items(FlexAlign::Center)
                                .padding_right(ctx.font_size * 0.12),
                        )
                        .children(row_children),
                )
            }
        }
        MathNode::Delimited { left, right, body } => {
            let mut parts = Vec::with_capacity(3);
            if !left.is_empty() {
                parts.push(AnyView::new(
                    Text(left.clone()).style(ctx.text_style(false).font_size(ctx.font_size * 1.15)),
                ));
            }
            parts.push(render_node(body, ctx));
            if !right.is_empty() {
                parts.push(AnyView::new(
                    Text(right.clone()).style(ctx.text_style(false).font_size(ctx.font_size * 1.15)),
                ));
            }
            AnyView::new(
                Node::new()
                    .style(TypedStyle::row().align_items(FlexAlign::Center))
                    .children(parts),
            )
        }
        MathNode::Accent { kind, body } => {
            let rule_h = (ctx.font_size * 0.06).max(1.0);
            let body_view = render_node(body, ctx);
            let children = match kind {
                AccentKind::Underline => vec![
                    body_view,
                    AnyView::new(Node::new().style(
                        TypedStyle::new().width_pct(100.0).height_px(rule_h).bg(ctx.rule_color()),
                    )),
                ],
                AccentKind::Bar | AccentKind::Overline => vec![
                    AnyView::new(Node::new().style(
                        TypedStyle::new().width_pct(100.0).height_px(rule_h).bg(ctx.rule_color()),
                    )),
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
                    vec![
                        AnyView::new(
                            Text(mark).style(ctx.text_style(false).font_size(ctx.font_size * 0.72)),
                        ),
                        body_view,
                    ]
                }
            };
            AnyView::new(
                Node::new()
                    .style(TypedStyle::col().align_items(FlexAlign::Center))
                    .children(children),
            )
        }
        MathNode::Matrix { env, rows } => {
            let row_views: Vec<AnyView> = rows
                .iter()
                .map(|row| {
                    let cells: Vec<AnyView> = row
                        .iter()
                        .map(|cell| {
                            AnyView::new(
                                Node::new()
                                    .style(TypedStyle::new().padding_x(ctx.font_size * 0.25))
                                    .child(render_node(cell, ctx)),
                            )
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
                    .style(TypedStyle::col().align_items(align).gap(ctx.font_size * 0.18))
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
        MathNode::Styled { style, body } => {
            let mut next = *ctx;
            next.font_style = Some(*style);
            render_node(body, &next)
        }
        MathNode::Colored { color, body } => {
            let mut next = *ctx;
            if let Some((r, g, b, a)) = parse_color_rgba(color) {
                next.color = Some(ColorRgba::rgba(r, g, b, a));
            }
            render_node(body, &next)
        }
    }
}
