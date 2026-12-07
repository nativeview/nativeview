//! Multi-run inline attributed text primitives: [`AttributedText`], interactive [`TextSpan`], and
//! redline [`DiffSpan`], backed directly by the engine's native `NvParagraphSpan` inline
//! formatting context (`TextContent` root + inline child runs).

use nativeview_abi::{ColorRgba, InteractionEvent};
use nativeview_reactive::Callback;
use nativeview_style::TypedStyle;
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::{
    AriaRole, CursorKind, FontStyle, OverflowWrap, TextAlign, TextContent, TextDecoration,
};
use nativeview_view::{
    component, table_fn, AnyView, AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, Text,
    TextProp, View,
};

use crate::components::actions::is_activation_key;
use crate::components::interactive::{active_bg, hover_bg, InteractionProps};
use crate::theme::{use_theme, FontStack, Theme};

/// Semantic foreground / highlight tone for an inline [`TextSpan`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextSpanTone {
    /// Inherit the enclosing paragraph's text color.
    #[default]
    Default,
    /// Secondary muted text (`theme.text.secondary`).
    Muted,
    /// Accent / interactive link color (`theme.text.link`).
    Accent,
    /// Positive / insertion text (`theme.status.success.text`).
    Success,
    /// Cautionary text (`theme.status.warning.text`).
    Warning,
    /// Destructive / deletion text (`theme.status.danger.text`).
    Danger,
    /// Informational text (`theme.status.info.text`).
    Info,
}

impl TextSpanTone {
    #[inline]
    fn text_color(self, theme: &Theme) -> Option<ColorRgba> {
        match self {
            Self::Default => None,
            Self::Muted => Some(theme.text.secondary),
            Self::Accent => Some(theme.text.link),
            Self::Success => Some(theme.status.success.text),
            Self::Warning => Some(theme.status.warning.text),
            Self::Danger => Some(theme.status.danger.text),
            Self::Info => Some(theme.status.info.text),
        }
    }

    #[inline]
    fn subtle_bg(self, theme: &Theme) -> ColorRgba {
        match self {
            Self::Default | Self::Muted => theme.surface.subtle,
            Self::Accent => theme.status.accent.subtle,
            Self::Success => theme.status.success.subtle,
            Self::Warning => theme.status.warning.subtle,
            Self::Danger => theme.status.danger.subtle,
            Self::Info => theme.status.info.subtle,
        }
    }
}

/// Visual affordance for an interactive inline [`TextSpan`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SpanIndicator {
    /// Automatically applies a subtle accent/underline indicator when `on_press` or `on_hover` is
    /// attached, and no extra decoration on static spans.
    #[default]
    Auto,
    /// Subtle tinted highlight background + `:hover` underline and background emphasis.
    Subtle,
    /// Persistent underline + accent link color + hover background tint.
    Underline,
    /// No automatic indicator decoration.
    None,
}

/// Semantic change kind for an inline [`DiffSpan`] redline run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DiffSpanKind {
    /// Unmodified text inheriting base paragraph styling.
    #[default]
    Unchanged,
    /// Added text: theme success subtle background, success text foreground, and underline.
    Inserted,
    /// Removed text: theme danger subtle background, danger text foreground, and strikethrough.
    Deleted,
}

/// Multi-run inline attributed paragraph container establishing a native `NvParagraphSpan` inline
/// formatting context for child [`TextSpan`], [`DiffSpan`], and [`Text`] runs.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn AttributedText(
    #[prop(default)] text_align: OptProp<TextAlign>,
    #[prop(default)] font_size: OptProp<f32>,
    #[prop(default)] font_family: OptTextProp,
    #[prop(default)] line_height_ratio: OptProp<f32>,
    #[prop(default)] letter_spacing: OptProp<f32>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let text_align = text_align.into_copy();
    let font_size = font_size.into_copy();
    let font_family = font_family.into_copy();
    let line_height_ratio = line_height_ratio.into_copy();
    let letter_spacing = letter_spacing.into_copy();
    let nv_style = nv_style.into_copy();

    let inline_root_mod = table_fn(|tx, node| {
        tx.edit::<TextContent>(node).text("");
    });

    Node::new()
        .test_id(test_id)
        .with(inline_root_mod)
        .with(with)
        .aria(AriaProps::new().role(AriaRole::Text))
        .style(move || {
            let theme = use_theme();
            let mut sb = TypedStyle::new()
                .color(theme.text.primary)
                .font_size(font_size.get().unwrap_or(theme.typography.body.size))
                .line_height_ratio(
                    line_height_ratio
                        .get()
                        .unwrap_or(theme.typography.body.line_height),
                )
                .font_weight(theme.typography.body.weight)
                .overflow_wrap(OverflowWrap::BreakWord);
            if let Some(ff) = font_family.get() {
                sb = sb.font_family(ff);
            }
            if let Some(ls) = letter_spacing.get() {
                sb = sb.letter_spacing(ls);
            }
            if let Some(align) = text_align.get() {
                sb = sb.text_align(align);
            }
            sb.merge_opt(nv_style.get().as_ref())
        })
        .child(children)
}

/// Styled and optionally interactive inline text run inside an [`AttributedText`] paragraph.
///
/// Supports semantic tones, weight/italic/underline/strikethrough/monospace, subtle background
/// highlights, declarative `:hover`/`:active`/`:focus-visible` state rules, pointer hover
/// callbacks (`on_hover`), and press/keyboard (`Enter`/`Space`) activation (`on_press`).
#[component]
#[allow(clippy::too_many_arguments)]
pub fn TextSpan(
    text: TextProp,
    #[prop(default)] tone: Prop<TextSpanTone>,
    #[prop(default = false)] bold: Prop<bool>,
    #[prop(default = false)] italic: Prop<bool>,
    #[prop(default = false)] underline: Prop<bool>,
    #[prop(default = false)] strikethrough: Prop<bool>,
    #[prop(default = false)] monospace: Prop<bool>,
    #[prop(default = false)] highlight: Prop<bool>,
    #[prop(default)] indicator: Prop<SpanIndicator>,
    #[prop(optional, strip_option, into)] on_press: Option<Callback<()>>,
    #[prop(optional, strip_option, into)] on_hover: Option<Callback<bool>>,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] anchor_id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let tone = tone.into_copy();
    let bold = bold.into_copy();
    let italic = italic.into_copy();
    let underline = underline.into_copy();
    let strikethrough = strikethrough.into_copy();
    let monospace = monospace.into_copy();
    let highlight = highlight.into_copy();
    let indicator = indicator.into_copy();
    let nv_style = nv_style.into_copy();

    let is_pressable = on_press.is_some();
    let is_interactive = is_pressable || on_hover.is_some();

    let mut view = Text(text)
        .debug_id(anchor_id)
        .test_id(test_id)
        .with(with)
        .aria(
            AriaProps::new()
                .role(if is_pressable {
                    AriaRole::Button
                } else {
                    AriaRole::Text
                })
                .label(accessibility_label),
        )
        .style(move || {
            let theme = use_theme();
            let t = tone.get();
            let effective_indicator = match indicator.get() {
                SpanIndicator::Auto if is_interactive => SpanIndicator::Subtle,
                SpanIndicator::Auto => SpanIndicator::None,
                other => other,
            };

            let mut sb = TypedStyle::new();

            // Color resolution: explicit tone, or accent link when interactive with an indicator.
            if let Some(c) = t.text_color(&theme) {
                sb = sb.color(c);
            } else if matches!(
                effective_indicator,
                SpanIndicator::Subtle | SpanIndicator::Underline
            ) {
                sb = sb.color(theme.text.link);
            }

            if bold.get() {
                sb = sb.font_weight(600);
            }
            if italic.get() {
                sb = sb.font_style(FontStyle::Italic);
            }
            if monospace.get() {
                sb = sb.font_family(FontStack::Mono.css());
            }

            let mut dec = TextDecoration::EMPTY;
            if underline.get() || effective_indicator == SpanIndicator::Underline {
                dec = dec.union(TextDecoration::UNDERLINE);
            }
            if strikethrough.get() {
                dec = dec.union(TextDecoration::LINE_THROUGH);
            }
            if !dec.is_empty() {
                sb = sb.text_decoration(dec);
            }

            let base_bg = if highlight.get() || effective_indicator == SpanIndicator::Subtle {
                let bg = if t == TextSpanTone::Default && is_interactive {
                    theme.status.accent.subtle
                } else {
                    t.subtle_bg(&theme)
                };
                sb = sb.bg(bg);
                bg
            } else {
                ColorRgba::TRANSPARENT
            };

            if is_interactive {
                let hover = hover_bg(&theme, base_bg);
                let active = active_bg(&theme, base_bg);
                let hover_dec = (effective_indicator != SpanIndicator::None)
                    .then(|| dec.union(TextDecoration::UNDERLINE));
                sb = sb
                    .cursor(CursorKind::Pointer)
                    .on_hover_with(|p| {
                        let p = p.bg(hover);
                        if let Some(hd) = hover_dec {
                            p.text_decoration(hd)
                        } else {
                            p
                        }
                    })
                    .on_active_with(|p| p.bg(active));
            }

            sb.merge_opt(nv_style.get().as_ref())
        });

    if is_pressable {
        view = view.with(InteractionProps::new().focusable(true).tab_index(0i16));
    }

    if let Some(press_cb) = on_press {
        view = view
            .on_press(move |_| {
                let _ = press_cb.try_call(());
            })
            .on_key(InteractionEvent::KeyDown, move |cx| {
                if is_activation_key(cx.event()) {
                    cx.stop_propagation();
                    let _ = press_cb.try_call(());
                }
            });
    }

    if let Some(hover_cb) = on_hover {
        view = view
            .on_pointer(InteractionEvent::PointerEnter, move |_| {
                let _ = hover_cb.try_call(true);
            })
            .on_pointer(InteractionEvent::PointerLeave, move |_| {
                let _ = hover_cb.try_call(false);
            });
    }

    view
}

/// Inline redline diff run inside an [`AttributedText`] paragraph, rendering theme-aware
/// insertion (`Inserted`: success subtle highlight + underline), deletion (`Deleted`: danger
/// subtle highlight + strikethrough), or unchanged runs with optional hover/press callbacks.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn DiffSpan(
    text: TextProp,
    kind: Prop<DiffSpanKind>,
    #[prop(default = true)] underline_inserted: Prop<bool>,
    #[prop(optional, strip_option, into)] on_press: Option<Callback<()>>,
    #[prop(optional, strip_option, into)] on_hover: Option<Callback<bool>>,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] anchor_id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let kind = kind.into_copy();
    let underline_inserted = underline_inserted.into_copy();
    let nv_style = nv_style.into_copy();
    let is_pressable = on_press.is_some();
    let is_interactive = is_pressable || on_hover.is_some();

    let data_mod = crate::components::html_tables::html_data_attrs_mod(move || {
        let tag = match kind.get() {
            DiffSpanKind::Unchanged => "unchanged",
            DiffSpanKind::Inserted => "inserted",
            DiffSpanKind::Deleted => "deleted",
        };
        vec![("diff".to_owned(), tag.to_owned())]
    });

    let mut view = Text(text)
        .debug_id(anchor_id)
        .test_id(test_id)
        .with(data_mod)
        .with(with)
        .aria(
            AriaProps::new()
                .role(if is_pressable {
                    AriaRole::Button
                } else {
                    AriaRole::Text
                })
                .label(accessibility_label),
        )
        .style(move || {
            let theme = use_theme();
            let mut sb = TypedStyle::new();
            let (base_bg, base_dec) = match kind.get() {
                DiffSpanKind::Unchanged => (ColorRgba::TRANSPARENT, TextDecoration::EMPTY),
                DiffSpanKind::Inserted => {
                    let bg = theme.status.success.subtle;
                    sb = sb.bg(bg).color(theme.status.success.text);
                    let d = if underline_inserted.get() {
                        sb = sb.text_decoration(TextDecoration::UNDERLINE);
                        TextDecoration::UNDERLINE
                    } else {
                        TextDecoration::EMPTY
                    };
                    (bg, d)
                }
                DiffSpanKind::Deleted => {
                    let bg = theme.status.danger.subtle;
                    sb = sb
                        .bg(bg)
                        .color(theme.status.danger.text)
                        .text_decoration(TextDecoration::LINE_THROUGH);
                    (bg, TextDecoration::LINE_THROUGH)
                }
            };

            if is_interactive {
                let hover = hover_bg(&theme, base_bg);
                let active = active_bg(&theme, base_bg);
                let hover_dec = base_dec.union(TextDecoration::UNDERLINE);
                sb = sb
                    .cursor(CursorKind::Pointer)
                    .on_hover_with(|p| p.bg(hover).text_decoration(hover_dec))
                    .on_active_with(|p| p.bg(active));
            }

            sb.merge_opt(nv_style.get().as_ref())
        });

    if is_pressable {
        view = view.with(InteractionProps::new().focusable(true).tab_index(0i16));
    }

    if let Some(press_cb) = on_press {
        view = view
            .on_press(move |_| {
                let _ = press_cb.try_call(());
            })
            .on_key(InteractionEvent::KeyDown, move |cx| {
                if is_activation_key(cx.event()) {
                    cx.stop_propagation();
                    let _ = press_cb.try_call(());
                }
            });
    }

    if let Some(hover_cb) = on_hover {
        view = view
            .on_pointer(InteractionEvent::PointerEnter, move |_| {
                let _ = hover_cb.try_call(true);
            })
            .on_pointer(InteractionEvent::PointerLeave, move |_| {
                let _ = hover_cb.try_call(false);
            });
    }

    view
}
