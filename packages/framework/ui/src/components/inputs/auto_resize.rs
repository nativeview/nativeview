//! [`AutoResizeTextarea`]: a text field that is exactly as tall as what it holds.

use std::borrow::Cow;

use nativeview_reactive::{create_effect, untrack, Callback, LocalSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{OverflowWrap, TextContent, WhiteSpace};
use nativeview_text_input::clamp_span_to_text;
use nativeview_view::{
    component, table_fn, AnyView, AriaProps, KeyedRemount, ModifierList, Node, OptProp,
    OptTextProp, Prop, Text, TextProp, View,
};

use crate::components::inputs::text::{NativeTextInput, TextInputSpans, TextSelection};
use crate::theme::FontStack;

/// The text a field needs room for. A trailing line break opens a line that a text run alone would
/// not show, and an empty field is still one line tall.
fn measured(value: &str, placeholder: &str) -> String {
    let shown = if value.is_empty() { placeholder } else { value };
    if shown.is_empty() || shown.ends_with('\n') { format!("{shown}\u{200B}") } else { shown.to_owned() }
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
    let plain = |text: &str| Run { text: text.to_owned(), weight: 0, italic: false, monospace: false };
    let mut out = Vec::new();
    let mut at = 0;
    for span in spans.map_or(&[][..], TextInputSpans::as_slice) {
        let Some((start, end)) = clamp_span_to_text(*span, text).filter(|(start, _)| *start >= at) else {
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

/// Multi-line text field that grows and shrinks with its text, without a scrollbar of its own.
///
/// It lies over an invisible copy of the text in the same type, so the layout engine finds the
/// height and no host has to measure an edited field. Give the type (`font_family`, `font_size`,
/// `line_height_ratio`, ...) in `text_style`: it holds for both. The field draws no border and no
/// background; put it into a container that does.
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
    #[prop(default)] spans: OptProp<TextInputSpans>,
    #[prop(default)] selection: OptProp<TextSelection>,
    #[prop(default = 0)] selection_gen: Prop<u32>,
    #[prop(optional, strip_option, into)] on_selection_change: Option<Callback<TextSelection>>,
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
    #[prop(default)] with: ModifierList,
) -> impl View {
    let value = value.into_copy();
    let placeholder = placeholder.into_copy();
    // `NativeTextInput` tells by a static `None` that the text never carries spans.
    let formatted = !matches!(spans, OptProp::Static(None));
    let spans = spans.into_copy();
    let text_style = text_style.into_copy();
    // What is typed counts at once, also when the owner of `value` answers later or not at all.
    let typed = LocalSignal::new(untrack(|| value.get()).into_owned());
    create_effect(move || {
        typed.set_if_changed(value.get().into_owned());
    });

    let type_of_text = move || {
        TypedStyle::new()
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
            type_of_text()
                .position_absolute()
                .inset_top_px(0.0)
                .inset_left_px(0.0)
                .width_pct(100.0)
                .height_pct(100.0)
                .padding(0.0)
                .border_width(0.0)
                .bg(nativeview_abi::ColorRgba::TRANSPARENT)
        })
        .with(with);
    if let Some(on_selection_change) = on_selection_change {
        field = field.on_selection_change(on_selection_change);
    }
    if let Some(on_focus) = on_focus {
        field = field.on_focus(on_focus);
    }
    if let Some(on_blur) = on_blur {
        field = field.on_blur(on_blur);
    }

    Node::new()
        .style(TypedStyle::new().position_relative().flex_col().width_pct(100.0).min_width_px(0.0))
        .child(
            Node::new()
                .with(table_fn(|tx, node| {
                    tx.edit::<TextContent>(node).text("");
                }))
                .aria(AriaProps::new().hidden(true))
                .style(move || type_of_text().width_pct(100.0).opacity(0.0).pointer_events_none())
                .child(KeyedRemount::new(
                    move || {
                        let text = typed.with(|text| measured(text, &placeholder.get().unwrap_or(Cow::Borrowed(""))));
                        (text, spans.get())
                    },
                    |(text, spans)| AnyView::new(runs(text, spans.as_ref()).into_iter().map(run).collect::<Vec<_>>()),
                )),
        )
        .child(field.build())
}

#[cfg(test)]
mod tests {
    use nativeview_text_input::TextInputSpan;

    use super::*;

    fn cut(text: &str, start: u32, end: u32) -> Vec<(String, u16)> {
        let spans = TextInputSpans::from_spans([TextInputSpan::new(start, end).with_font_weight(700)]);
        runs(text, Some(&spans)).into_iter().map(|run| (run.text, run.weight)).collect()
    }

    #[test]
    fn runs_keep_every_character_and_the_weight_of_their_span() {
        assert_eq!(cut("a fat word", 2, 5), [("a ".into(), 0), ("fat".into(), 700), (" word".into(), 0)]);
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
}
