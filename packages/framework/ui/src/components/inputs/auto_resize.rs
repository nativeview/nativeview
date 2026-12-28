//! [`AutoResizeTextarea`]: a text field that is exactly as tall as what it holds.

use std::borrow::Cow;

use nativeview_reactive::{Callback, LocalSignal, create_effect, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{Overflow, OverflowWrap, TextContent, WhiteSpace};
use nativeview_text_input::clamp_span_to_text;
use nativeview_view::{
    AnyView, AriaProps, EventListener, KeyedRemount, ModifierList, Node, OptProp, OptTextProp,
    Prop, Text, TextProp, View, component, table_fn,
};

use crate::components::inputs::text::{
    NativeTextInput, TextInputSpans, TextRectQuery, TextSelection, TextSelectionRect,
};
use crate::theme::{FontStack, Theme, use_theme};

/// Resolves `(min_height_px, max_height_px)` for [`AutoResizeTextarea`] from `(min_rows, max_rows)`,
/// the optional authored `text_style`, and the active Dynamic Type [`Theme`].
///
/// - `min_rows == Some(0)` clamps to `1` row so an empty field never collapses to zero height.
/// - `max_rows` smaller than `min_rows` clamps up to `min_rows` so bounds never invert.
pub(crate) fn resolve_row_bounds(
    min_rows: Option<u16>,
    max_rows: Option<u16>,
    text_style: Option<&TypedStyle>,
    theme: &Theme,
) -> (Option<f32>, Option<f32>) {
    let min_r = min_rows.map(|r| r.max(1));
    let max_r = max_rows.map(|r| {
        let clamped = r.max(1);
        min_r.map_or(clamped, |m| clamped.max(m))
    });
    if min_r.is_none() && max_r.is_none() {
        return (None, None);
    }
    let body = theme.typography.body;
    let line_h = text_style
        .map(|s| s.resolved_line_height_px(body.size, body.line_height))
        .unwrap_or_else(|| body.line_height_px());
    (
        min_r.map(|r| f32::from(r) * line_h),
        max_r.map(|r| f32::from(r) * line_h),
    )
}

/// The text a field needs room for. A trailing line break opens a line that a text run alone would
/// not show, and an empty field is still one line tall.
fn measured(value: &str, placeholder: &str) -> String {
    let shown = if value.is_empty() { placeholder } else { value };
    if shown.is_empty() || shown.ends_with('\n') {
        format!("{shown}\u{200B}")
    } else {
        shown.to_owned()
    }
}

/// What of a styled run changes the room it takes. Colours and lines do not.
#[derive(Debug, Clone, PartialEq)]
struct Run {
    text: String,
    weight: u16,
    italic: bool,
    monospace: bool,
}

/// `text` cut at the edges of `spans`, each clamped to whole characters of the text as renderers do:
/// spans may belong to a text that was edited since.
fn runs(text: &str, spans: Option<&TextInputSpans>) -> Vec<Run> {
    let plain = |text: &str| Run {
        text: text.to_owned(),
        weight: 0,
        italic: false,
        monospace: false,
    };
    let mut out = Vec::new();
    let mut at = 0;
    for span in spans.map_or(&[][..], TextInputSpans::as_slice) {
        let Some((start, end)) = clamp_span_to_text(*span, text).filter(|(start, _)| *start >= at)
        else {
            continue;
        };
        let inside = &text[start..end];
        if at < start {
            out.push(plain(&text[at..start]));
        }
        out.push(Run {
            text: inside.to_owned(),
            weight: span.font_weight,
            italic: span.flags.italic(),
            monospace: span.flags.monospace(),
        });
        at = end;
    }
    if at < text.len() || out.is_empty() {
        out.push(plain(&text[at..]));
    }
    out
}

fn run(run: Run) -> AnyView {
    let mut style = TypedStyle::new();
    if run.weight != 0 {
        style = style.font_weight(run.weight);
    }
    if run.italic {
        style = style.italic();
    }
    if run.monospace {
        style = style.font_family(FontStack::Mono.css());
    }
    AnyView::new(Text(run.text).style(style))
}

/// Multi-line text field that grows and shrinks with its text.
///
/// It lies over an invisible copy of the text in the same type, so the layout engine finds the
/// height and no host has to measure an edited field. Give the type (`font_family`, `font_size`,
/// `line_height_ratio`, ...) in `text_style`: it holds for both. The field draws no border and no
/// background; put it into a container that does.
///
/// - **Unbounded** (`min_rows` and `max_rows` unset): grows without limit and keeps internal
///   vertical overflow `Overflow::Hidden` so the enclosing page scrolls instead.
/// - **Bounded** (`min_rows` / `max_rows`): clamps height to `rows * line_height_px` (scaling with
///   `text_style` and Dynamic Type; `min_rows = 0` clamps to `1`, and `max_rows < min_rows` clamps
///   up to `min_rows`). Once `max_rows` is set, the field switches to `Overflow::Auto` so excess
///   lines scroll internally.
/// - **Caret & selection rects**: pass `rect_query`, `rect_query_gen`, and `on_selection_rect` to
///   anchor slash/mention popovers or floating selection toolbars in surface coordinates.
///
/// # Examples
///
/// ```
/// use nativeview_style::TypedStyle;
/// use nativeview_ui::AutoResizeTextarea;
/// use nativeview_view::view;
///
/// let _field = view! {
///     AutoResizeTextarea(
///         value: "First line\nSecond line",
///         accessibility_label: "Comment",
///         text_style: TypedStyle::new().font_size(16.0),
///     )
/// };
/// ```
#[component]
#[allow(clippy::too_many_arguments)]
pub fn AutoResizeTextarea(
    #[prop(default)] value: TextProp,
    #[prop(default = 0)] value_gen: Prop<u32>,
    /// Styled runs. Their weight, slant, and family count for the height as well.
    #[prop(default)]
    spans: OptProp<TextInputSpans>,
    #[prop(default)] selection: OptProp<TextSelection>,
    #[prop(default = 0)] selection_gen: Prop<u32>,
    #[prop(optional, strip_option, into)] on_selection_change: Option<Callback<TextSelection>>,
    #[prop(default)] rect_query: OptProp<TextRectQuery>,
    #[prop(default = 0)] rect_query_gen: Prop<u32>,
    #[prop(optional, strip_option, into)] on_selection_rect: Option<Callback<TextSelectionRect>>,
    #[prop(optional, strip_option)] on_key_down: Option<EventListener>,
    #[prop(default)] placeholder: OptTextProp,
    #[prop(default = false)] read_only: Prop<bool>,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(optional, strip_option, into)] on_change: Option<Callback<String>>,
    #[prop(optional, strip_option, into)] on_focus: Option<Callback<()>>,
    #[prop(optional, strip_option, into)] on_blur: Option<Callback<()>>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] text_style: OptProp<TypedStyle>,
    /// Minimum visible rows (`Some(0)` clamps to `1`). Scales with Dynamic Type and `text_style`.
    #[prop(default)]
    min_rows: OptProp<u16>,
    /// Maximum visible rows before clamping height and enabling internal vertical scrolling.
    /// Clamped up to `min_rows` if smaller than `min_rows`.
    #[prop(default)]
    max_rows: OptProp<u16>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let value = value.into_copy();
    let placeholder = placeholder.into_copy();
    // `NativeTextInput` tells by a static `None` that the text never carries spans.
    let formatted = !matches!(spans, OptProp::Static(None));
    let spans = spans.into_copy();
    let text_style = text_style.into_copy();
    let min_rows = min_rows.into_copy();
    let max_rows = max_rows.into_copy();
    // What is typed counts at once, also when the owner of `value` answers later or not at all.
    let typed = LocalSignal::new(untrack(|| value.get()).into_owned());
    create_effect(move || {
        typed.set_if_changed(value.get().into_owned());
    });

    let type_of_text = move || {
        let body = use_theme().typography.body;
        TypedStyle::new()
            .font_size(body.size)
            .line_height_ratio(body.line_height)
            .white_space(WhiteSpace::PreWrap)
            .overflow_wrap(OverflowWrap::BreakWord)
            .merge_opt(text_style.get().as_ref())
    };
    let mut field = NativeTextInput::builder()
        .id(id)
        .test_id(test_id)
        .accessibility_label(accessibility_label)
        .multiline(true)
        .value(value)
        .value_gen(value_gen)
        .spans(if formatted {
            OptProp::Derived(Box::new(move || spans.get()))
        } else {
            OptProp::Static(None)
        })
        .selection(selection)
        .selection_gen(selection_gen)
        .rect_query(rect_query)
        .rect_query_gen(rect_query_gen)
        .placeholder(placeholder)
        .read_only(read_only)
        .disabled(disabled)
        .on_change(move |text: String| {
            typed.set_if_changed(text.clone());
            if let Some(on_change) = on_change {
                on_change.call(text);
            }
        })
        .nv_style(move || {
            let overflow_y = if max_rows.get().is_some() {
                Overflow::Auto
            } else {
                Overflow::Hidden
            };
            type_of_text()
                .position_absolute()
                .inset_top_px(0.0)
                .inset_left_px(0.0)
                .width_pct(100.0)
                .height_pct(100.0)
                .padding(0.0)
                .border_width(0.0)
                .overflow_y(overflow_y)
                .bg(nativeview_abi::ColorRgba::TRANSPARENT)
        })
        .with(with);
    if let Some(on_selection_change) = on_selection_change {
        field = field.on_selection_change(on_selection_change);
    }
    if let Some(on_selection_rect) = on_selection_rect {
        field = field.on_selection_rect(on_selection_rect);
    }
    if let Some(on_key_down) = on_key_down {
        field = field.on_key_down(on_key_down);
    }
    if let Some(on_focus) = on_focus {
        field = field.on_focus(on_focus);
    }
    if let Some(on_blur) = on_blur {
        field = field.on_blur(on_blur);
    }

    Node::new()
        .style(move || {
            let theme = use_theme();
            let ts = text_style.get();
            let (min_h, max_h) =
                resolve_row_bounds(min_rows.get(), max_rows.get(), ts.as_ref(), &theme);
            let mut st = TypedStyle::new()
                .position_relative()
                .flex_col()
                .width_pct(100.0)
                .min_width_px(0.0);
            if let Some(h) = min_h {
                st = st.min_height_px(h);
            }
            if let Some(h) = max_h {
                st = st.max_height_px(h).overflow_y(Overflow::Hidden);
            }
            st
        })
        .child(
            Node::new()
                .with(table_fn(|tx, node| {
                    tx.edit::<TextContent>(node).text("");
                }))
                .aria(AriaProps::new().hidden(true))
                .style(move || {
                    type_of_text()
                        .width_pct(100.0)
                        .padding(0.0)
                        .border_width(0.0)
                        .opacity(0.0)
                        .pointer_events_none()
                })
                .child(KeyedRemount::new(
                    move || {
                        let text = typed.with(|text| {
                            measured(text, &placeholder.get().unwrap_or(Cow::Borrowed("")))
                        });
                        (text, spans.get())
                    },
                    |(text, spans)| {
                        AnyView::new(
                            runs(text, spans.as_ref())
                                .into_iter()
                                .map(run)
                                .collect::<Vec<_>>(),
                        )
                    },
                )),
        )
        .child(field.build())
}

#[cfg(test)]
mod tests {
    use nativeview_text_input::TextInputSpan;

    use super::*;

    fn cut(text: &str, start: u32, end: u32) -> Vec<(String, u16)> {
        let spans =
            TextInputSpans::from_spans([TextInputSpan::new(start, end).with_font_weight(700)]);
        runs(text, Some(&spans))
            .into_iter()
            .map(|run| (run.text, run.weight))
            .collect()
    }

    #[test]
    fn runs_keep_every_character_and_the_weight_of_their_span() {
        assert_eq!(
            cut("a fat word", 2, 5),
            [("a ".into(), 0), ("fat".into(), 700), (" word".into(), 0)]
        );
        assert_eq!(cut("fat", 0, 3), [("fat".into(), 700)]);
        assert_eq!(runs("plain", None).len(), 1);
        assert_eq!(runs("", None).len(), 1);
    }

    #[test]
    fn spans_of_an_older_text_do_not_cut_through_a_character() {
        assert_eq!(cut("äb", 1, 3), [("ä".into(), 0), ("b".into(), 700)]);
        assert_eq!(cut("ab", 1, 9), [("a".into(), 0), ("b".into(), 700)]);
        assert_eq!(cut("ab", 7, 9), [("ab".into(), 0)]);
    }

    #[test]
    fn a_field_has_room_for_the_line_the_caret_stands_in() {
        assert_eq!(measured("a\nb", "hint"), "a\nb");
        assert_eq!(measured("a\n", "hint"), "a\n\u{200B}");
        assert_eq!(measured("", "hint"), "hint");
        assert_eq!(measured("", ""), "\u{200B}");
    }

    #[test]
    fn resolve_row_bounds_scales_and_clamps_inversions() {
        let light = Theme::LIGHT;
        assert_eq!(resolve_row_bounds(None, None, None, &light), (None, None));

        // min_rows=0 clamps to 1; max_rows < min_rows clamps up to min_rows.
        let ts = TypedStyle::new().font_size(20.0).line_height_px(24.0);
        assert_eq!(
            resolve_row_bounds(Some(0), Some(3), Some(&ts), &light),
            (Some(24.0), Some(72.0))
        );
        assert_eq!(
            resolve_row_bounds(Some(5), Some(2), Some(&ts), &light),
            (Some(120.0), Some(120.0))
        );

        // Ratio line-height multiplies explicit font_size.
        let ratio = TypedStyle::new().font_size(16.0).line_height_ratio(1.5);
        assert_eq!(
            resolve_row_bounds(Some(2), Some(4), Some(&ratio), &light),
            (Some(48.0), Some(96.0))
        );

        // Dynamic Type scales theme-driven line height when text_style leaves font_size unset.
        let scaled = light.apply_trait_text_scale(1.5);
        let (base_min, _) = resolve_row_bounds(Some(3), None, None, &light);
        let (scaled_min, _) = resolve_row_bounds(Some(3), None, None, &scaled);
        assert!(scaled_min.expect("scaled min_height") > base_min.expect("base min_height") * 1.15);
    }
}
