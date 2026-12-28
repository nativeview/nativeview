//! Declarative NativeView `view!` component (`MathView`, `MathViewProps`, `math_view`).
//!
//! Renders parsed LaTeX equations natively using standard `Node`, `Text`, `TypedStyle`, and
//! `AriaProps` primitives — zero WebViews, inherits ambient text styling across Skia, Web,
//! Apple/SwiftUI, Android/Compose, GTK4, Qt 6, Windows, and Flutter.

mod matrix;
mod render;

use std::borrow::Cow;
use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_style::TypedStyle;
use nativeview_tables::layout_ext::LayoutDirection;
use nativeview_tables::tables::{AriaRole, WhiteSpace};
use nativeview_view::{AnyView, AriaProps, Match, Node, TextProp, View, component};

use crate::ast::{MathDisplayMode, MathNode};
use crate::parser::parse_math;
use crate::speech::math_to_spoken_text;

use self::render::{ViewCtx, render_node};

/// Rendering density for [`MathView`] / [`math_view`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum MathRenderMode {
    /// Standard native flexbox and typography spacing rendered with platform text primitives.
    #[default]
    Native,
    /// Tighter native flexbox spacing, padding, and reduced script, fraction, and operator scales
    /// for dense layouts (tables, inline chips, narrow containers).
    ///
    /// For standalone vector SVG markup (radicals, stretchy delimiters, fraction bars), call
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
    /// Layout rendering density mode.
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

struct CachedParse {
    source: String,
    ast: Rc<MathNode>,
    spoken: String,
}

fn get_or_parse(cache: &RefCell<Option<CachedParse>>, source: &str) -> (Rc<MathNode>, String) {
    if let Some(entry) = cache.borrow().as_ref()
        && entry.source == source
    {
        return (Rc::clone(&entry.ast), entry.spoken.clone());
    }
    let parsed = parse_math(source);
    let spoken = math_to_spoken_text(&parsed.ast);
    let ast = Rc::new(parsed.ast);
    *cache.borrow_mut() = Some(CachedParse {
        source: source.to_owned(),
        ast: Rc::clone(&ast),
        spoken: spoken.clone(),
    });
    (ast, spoken)
}

/// Declarative NativeView LaTeX math component usable inside `view!` or via `MathView::new(...)`.
///
/// Renders equations natively with zero WebViews across Skia, Web, Apple/SwiftUI, Android/Compose,
/// GTK4, Qt 6, Windows, and Flutter, while attaching an accessible spoken-text screen-reader label
/// (`AriaRole::Image`) that updates reactively whenever `tex` changes. Decorative child glyph
/// nodes are wrapped in an `aria-hidden` subtree so screen readers announce only the outer label.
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
    /// Rendering density mode.
    #[prop(default)]
    mode: MathRenderMode,
) -> impl View {
    let base_size = if font_size.is_finite() {
        font_size.clamp(6.0, 256.0)
    } else {
        18.0
    };
    let compact = mode == MathRenderMode::Compact;

    let mut root_style = TypedStyle::row()
        .direction(LayoutDirection::Ltr)
        .align_items(FlexAlign::Center)
        .font_size(base_size)
        .white_space(WhiteSpace::NoWrap);
    if display == MathDisplayMode::Display {
        let pad_y = base_size * if compact { 0.10 } else { 0.25 };
        root_style = root_style
            .justify_content(FlexJustify::Center)
            .padding_y(pad_y);
    } else {
        root_style = root_style.padding_x(base_size * 0.08);
    }
    if let Some(c) = color {
        root_style = root_style.color(c);
    }

    let ctx = ViewCtx {
        font_size: base_size,
        min_font_size: (base_size * 0.5).max(8.0),
        display,
        font_style: None,
        color,
        base_color: color,
        compact,
    };

    let (aria, visual_body): (AriaProps, AnyView) = match tex {
        TextProp::Static(source) => {
            let parsed = parse_math(source.as_ref());
            let label = aria_label.unwrap_or_else(|| math_to_spoken_text(&parsed.ast));
            let aria = AriaProps::new().role(AriaRole::Image).label(label);
            let body = render_node(&parsed.ast, &ctx);
            (aria, body)
        }
        reactive_tex => {
            let tex_rc = Rc::new(reactive_tex);
            let cache: Rc<RefCell<Option<CachedParse>>> = Rc::new(RefCell::new(None));
            let aria = if let Some(explicit) = aria_label {
                AriaProps::new().role(AriaRole::Image).label(explicit)
            } else {
                let tex_for_aria = Rc::clone(&tex_rc);
                let cache_for_aria = Rc::clone(&cache);
                AriaProps::new().role(AriaRole::Image).label(move || {
                    let spoken = tex_for_aria.with_str(|src| get_or_parse(&cache_for_aria, src).1);
                    Some(spoken)
                })
            };
            let tex_for_body = Rc::clone(&tex_rc);
            let cache_for_body = Rc::clone(&cache);
            let body = AnyView::new(Match::new(
                move || tex_for_body.get(),
                move |source: &Cow<'static, str>| {
                    let (ast, _) = get_or_parse(&cache_for_body, source.as_ref());
                    render_node(&ast, &ctx)
                },
            ));
            (aria, body)
        }
    };

    let hidden_visual = Node::new()
        .aria(AriaProps::new().hidden(true))
        .style(TypedStyle::row().align_items(FlexAlign::Center))
        .child(visual_body);

    Node::new()
        .test_id(test_id)
        .aria(aria)
        .style(root_style)
        .child(hidden_visual)
}
