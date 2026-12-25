//! The values of the selected node that stand in the source, to type over.

use nativeview_abi::{FlexAlign, InteractionEvent};
use nativeview_reactive::{untrack, ReadSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, CursorKind};
use nativeview_ui::Input;
use nativeview_view::{view, For, Node, Show, Text, View};

use super::link::place_link;
use super::value::Value;
use crate::palette::DevToolsPalette;
use crate::pressable::pressable;
use crate::state::DevToolsState;
use crate::MONO_FONT;

/// The section "Source". It is there while the node has a value that is written in the source of the
/// app, and stays while the node is read again: somebody may go from one field to the next.
pub(crate) fn source_pane_view<P: Fn() -> DevToolsPalette + Copy + 'static>(
    state: &DevToolsState,
    pal: P,
) -> impl View + use<P> {
    let (shown, state) = (state.clone(), state.clone());
    Show::new(
        move || shown.source_values().with(|values| !values.is_empty()),
        move || {
            Node::new()
                .test_id("nv-dt-source")
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .flex_col()
                        .gap(8.0)
                        .padding(8.0)
                        .border_radius(6.0)
                        .border_width(1.0)
                        .border_color(p.border)
                        .bg(p.bg_subtle)
                })
                .child(header(&state, pal))
                .child(group(&state, pal, true))
                .child(group(&state, pal, false))
        },
    )
}

/// The values that one use of the component is given (`inputs`), or those that all uses share.
fn group<P: Fn() -> DevToolsPalette + Copy + 'static>(
    state: &DevToolsState,
    pal: P,
    inputs: bool,
) -> impl View + use<P> {
    let (listed, state) = (state.clone(), state.clone());
    let values = move || {
        let values = listed.source_values().get();
        values.into_iter().filter(|value| value.is_input() == inputs).collect::<Vec<_>>()
    };
    let any = values.clone();
    Show::new(
        move || !any().is_empty(),
        move || {
            let (values, scope, row_state) = (values.clone(), state.clone(), state.clone());
            Node::new()
                .style(TypedStyle::new().flex_col().gap(6.0))
                .child(
                    Node::new()
                        .test_id(if inputs { "nv-dt-source-this-use" } else { "nv-dt-source-all-uses" })
                        .style(move || TypedStyle::new().font_size(10.5).text_color(pal().text_muted))
                        .child(Text(move || scope_of(&scope, inputs))),
                )
                .child(For::new(values, Value::key, move |value| row(&row_state, pal, value)))
        },
    )
}

/// What changes with a value: this use of the component, or every one.
fn scope_of(state: &DevToolsState, inputs: bool) -> String {
    let name = state.detail.with(|d| d.as_ref().and_then(|d| Some(d.components.last()?.name.clone())));
    let Some(name) = name else { return "On this element".to_owned() };
    if inputs {
        return format!("This {name}");
    }
    // A component shows its name at its first node.
    let uses = state.tree.with(|tree| {
        let nodes = tree.iter().flat_map(|t| &t.nodes);
        nodes.filter(|n| n.component.as_ref() == Some(&name)).count()
    });
    match uses {
        0 | 1 => format!("Every {name}"),
        uses => format!("Every {name}: {uses} on screen"),
    }
}

fn header<P: Fn() -> DevToolsPalette + Copy + 'static>(state: &DevToolsState, pal: P) -> impl View + use<P> {
    let (undo, redo) = (state.clone(), state.clone());
    let (can_undo, can_redo) = (state.clone(), state.clone());
    Node::new()
        .style(TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(6.0))
        .child(
            Node::new()
                .style(move || {
                    TypedStyle::new().flex_grow(1.0).font_size(11.0).font_weight(700).text_color(pal().text_muted)
                })
                .child(Text("Source")),
        )
        .child(step(pal, "nv-dt-source-undo", "Undo", move || can_undo.source_steps().0, move || undo.undo_source()))
        .child(step(pal, "nv-dt-source-redo", "Redo", move || can_redo.source_steps().1, move || redo.redo_source()))
}

/// A button that is there while there is something to do.
fn step<P: Fn() -> DevToolsPalette + Copy + 'static>(
    pal: P,
    test_id: &'static str,
    label: &'static str,
    offered: impl Fn() -> bool + 'static,
    run: impl Fn() + Clone + 'static,
) -> impl View {
    Show::new(offered, move || {
        let button = Node::new().test_id(test_id).style(move || {
            let p = pal();
            TypedStyle::new()
                .cursor(CursorKind::Pointer)
                .padding_xy(7.0, 2.0)
                .border_radius(4.0)
                .border_width(1.0)
                .border_color(p.border)
                .bg(p.bg_elevated)
                .font_size(10.5)
                .text_color(p.text)
        });
        pressable(button, AriaRole::Button, label, run.clone()).child(Text(label))
    })
}

/// The name and the place of a value, and the value below them, which can be long. Typing shows the
/// change, Enter or leaving saves it, Escape takes it back.
fn row<P: Fn() -> DevToolsPalette + Copy + 'static>(
    state: &DevToolsState,
    pal: P,
    value: ReadSignal<Value>,
) -> impl View + use<P> {
    let now = move || untrack(|| value.get());
    let Value { name, place, .. } = now();
    let file = place.file.rsplit(['/', '\\']).next().unwrap_or_default();
    let test_id = format!("nv-dt-source-{name}-{file}-{}-{}", place.line, place.col);
    let label = format!("{name}, {} line {}", place.file, place.line);
    let (typed, entered, left, escaped, answered) =
        (state.clone(), state.clone(), state.clone(), state.clone(), state.clone());
    Node::new()
        .style(TypedStyle::new().flex_col().gap(3.0))
        .child(
            Node::new()
                .style(TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(8.0))
                .child(
                    Node::new()
                        .style(move || {
                            TypedStyle::new()
                                .flex_grow(1.0)
                                .flex_shrink(1.0)
                                .min_width_px(0.0)
                                .max_lines(1)
                                .font_family(MONO_FONT)
                                .font_size(10.5)
                                .text_color(pal().attr)
                        })
                        .child(Text(name)),
                )
                .child(place_link(state, pal, &place, 0)),
        )
        .child(
            Node::new()
                .on_key(InteractionEvent::KeyDown, move |cx| {
                    if cx.event().key() == "Escape" {
                        cx.prevent_default();
                        escaped.cancel_source();
                    }
                })
                .child(view! {
                    Input(
                        test_id: test_id,
                        accessibility_label: label,
                        value: move || value.with(|value| value.text.clone()),
                        value_gen: move || answered.source_answers(),
                        on_change: move |text: String| typed.preview_source(&now(), &text),
                        on_submit: move |text: String| entered.save_source(&now(), &text),
                        on_blur: move |()| left.leave_source(&now()),
                    )
                }),
        )
}
