//! The values of the selected node that stand in the source, to type over.

use nativeview_abi::{FlexAlign, InteractionEvent};
use nativeview_engine::devtools::SourcePlace;
use nativeview_reactive::{untrack, ReadSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, CursorKind};
use nativeview_ui::Input;
use nativeview_view::{view, For, Node, Show, Text, View};

use super::component_page::component_page_controls_view;
use super::link::place_link;
use super::value::Value;
use crate::palette::DevToolsPalette;
use crate::pressable::pressable;
use crate::state::DevToolsState;
use crate::MONO_FONT;

/// Which scope group a [`Value`] belongs to in the Source pane.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ValueGroup {
    /// Props passed at the selected call site (`This <Comp>`).
    Inputs,
    /// Class literals inside the active `recipe!` variant arm (`<Comp> · <Variant>`).
    Variant,
    /// Values shared by every use of the component (`Every <Comp>`).
    Base,
}

/// The section "Source". It is there while the node has a value that is written in the source of the
/// app (or a component that can derive a variant), and stays while the node is read again: somebody
/// may go from one field to the next.
pub(crate) fn source_pane_view<P: Fn() -> DevToolsPalette + Copy + 'static>(
    state: &DevToolsState,
    pal: P,
) -> impl View + use<P> {
    let (shown, state) = (state.clone(), state.clone());
    Show::new(
        move || {
            shown.source_values().with(|values| !values.is_empty())
                || shown.can_add_variant()
                || shown.can_open_component_page()
        },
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
                .child(component_page_controls_view(&state, pal))
                .child(customized_badge(&state, pal))
                .child(variant_form(&state, pal))
                .child(group(&state, pal, ValueGroup::Inputs))
                .child(group(&state, pal, ValueGroup::Variant))
                .child(group(&state, pal, ValueGroup::Base))
                .child(shared_section(&state, pal))
        },
    )
}

/// Subtle badge displayed when the selected component or recipe is a local customized copy.
fn customized_badge<P: Fn() -> DevToolsPalette + Copy + 'static>(
    state: &DevToolsState,
    pal: P,
) -> impl View + use<P> {
    let (shown, text_state) = (state.clone(), state.clone());
    Show::new(
        move || shown.source_customized().is_some(),
        move || {
            let label = text_state.clone();
            Node::new()
                .test_id("nv-dt-source-customized")
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .padding_xy(6.0, 2.0)
                        .border_radius(4.0)
                        .border_width(1.0)
                        .border_color(p.border)
                        .bg(p.bg_elevated)
                        .font_size(10.0)
                        .text_color(p.text_muted)
                })
                .child(Text(move || label.source_customized().unwrap_or_default()))
        },
    )
}

/// Inline form for naming and creating a new variant (Enter creates, Escape cancels).
/// Locks inputs and displays a building status while the Tier-2 verification is in flight.
fn variant_form<P: Fn() -> DevToolsPalette + Copy + 'static>(
    state: &DevToolsState,
    pal: P,
) -> impl View + use<P> {
    let (open, state) = (state.clone(), state.clone());
    Show::new(
        move || open.adding_variant(),
        move || {
            let (
                draft_state,
                gen_state,
                disabled_state,
                typed,
                submitted,
                escaped,
                btn_submit,
                btn_cancel,
                can_submit,
                can_cancel,
                pending_state,
                err_state,
            ) = (
                state.clone(),
                state.clone(),
                state.clone(),
                state.clone(),
                state.clone(),
                state.clone(),
                state.clone(),
                state.clone(),
                state.clone(),
                state.clone(),
                state.clone(),
                state.clone(),
            );
            let err_shown = err_state.clone();
            Node::new()
                .test_id("nv-dt-variant-form")
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .flex_col()
                        .gap(6.0)
                        .padding(6.0)
                        .border_radius(5.0)
                        .border_width(1.0)
                        .border_color(p.border)
                        .bg(p.bg_elevated)
                })
                .child(
                    Node::new()
                        .style(TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(6.0))
                        .child(
                            Node::new()
                                .style(TypedStyle::new().flex_grow(1.0).min_width_px(0.0))
                                .on_key(InteractionEvent::KeyDown, move |cx| {
                                    if cx.event().key() == "Escape" {
                                        cx.prevent_default();
                                        escaped.cancel_add_variant();
                                    }
                                })
                                .child(view! {
                                    Input(
                                        test_id: "nv-dt-variant-name",
                                        placeholder: "Variant name (e.g. Compact)",
                                        accessibility_label: "New variant name",
                                        disabled: move || disabled_state.variant_submitting(),
                                        value: move || draft_state.variant_draft(),
                                        value_gen: move || gen_state.variant_gen(),
                                        on_change: move |text: String| typed.set_variant_draft(text),
                                        on_submit: move |text: String| submitted.submit_add_variant(Some(&text)),
                                    )
                                }),
                        )
                        .child(step(
                            pal,
                            "nv-dt-variant-submit",
                            "Create",
                            move || !can_submit.variant_submitting(),
                            move || btn_submit.submit_add_variant(None),
                        ))
                        .child(step(
                            pal,
                            "nv-dt-variant-cancel",
                            "Cancel",
                            move || !can_cancel.variant_submitting(),
                            move || btn_cancel.cancel_add_variant(),
                        )),
                )
                .child(Show::new(
                    move || pending_state.variant_submitting(),
                    move || {
                        Node::new()
                            .test_id("nv-dt-variant-pending")
                            .style(move || TypedStyle::new().font_size(10.5).text_color(pal().text_muted))
                            .child(Text("Building variant..."))
                    },
                ))
                .child(Show::new(
                    move || err_shown.variant_error().is_some(),
                    move || {
                        let err_text = err_state.clone();
                        Node::new()
                            .test_id("nv-dt-variant-error")
                            .style(move || TypedStyle::new().font_size(10.5).text_color(pal().error))
                            .child(Text(move || err_text.variant_error().unwrap_or_default()))
                    },
                ))
        },
    )
}

/// Non-intrusive readout listing builder/helper/`const` styles that remain shared across variants.
fn shared_section<P: Fn() -> DevToolsPalette + Copy + 'static>(
    state: &DevToolsState,
    pal: P,
) -> impl View + use<P> {
    let (has_shared, state) = (state.clone(), state.clone());
    Show::new(
        move || has_shared.source_shared().with(|list| !list.is_empty()),
        move || {
            let list_state = state.clone();
            let row_state = state.clone();
            let items = move || list_state.source_shared().get();
            Node::new()
                .test_id("nv-dt-source-shared")
                .style(TypedStyle::new().flex_col().gap(4.0))
                .child(
                    Node::new()
                        .style(move || TypedStyle::new().font_size(10.5).text_color(pal().text_muted))
                        .child(Text("Shared by all variants")),
                )
                .child(For::new(
                    items,
                    |p: &SourcePlace| (p.file.clone(), p.line, p.col),
                    move |place| shared_row(&row_state, pal, place),
                ))
        },
    )
}

fn shared_row<P: Fn() -> DevToolsPalette + Copy + 'static>(
    state: &DevToolsState,
    pal: P,
    place: ReadSignal<SourcePlace>,
) -> impl View + use<P> {
    let now = untrack(|| place.get());
    let code = now.code.clone().unwrap_or_default();
    Node::new()
        .style(TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(6.0))
        .child(
            Node::new()
                .style(move || {
                    TypedStyle::new()
                        .flex_grow(1.0)
                        .flex_shrink(1.0)
                        .min_width_px(0.0)
                        .max_lines(1)
                        .font_family(MONO_FONT)
                        .font_size(10.0)
                        .text_color(pal().text_muted)
                })
                .child(Text(code)),
        )
        .child(place_link(state, pal, &now, 0))
}

/// One grouped list of editable values: call-site inputs, active variant arm, or component base.
fn group<P: Fn() -> DevToolsPalette + Copy + 'static>(
    state: &DevToolsState,
    pal: P,
    kind: ValueGroup,
) -> impl View + use<P> {
    let (listed, state) = (state.clone(), state.clone());
    let values = move || {
        let values = listed.source_values().get();
        values
            .into_iter()
            .filter(|value| match kind {
                ValueGroup::Inputs => value.is_input(),
                ValueGroup::Variant => !value.is_input() && value.variant.is_some(),
                ValueGroup::Base => !value.is_input() && value.variant.is_none(),
            })
            .collect::<Vec<_>>()
    };
    let any = values.clone();
    Show::new(
        move || !any().is_empty(),
        move || {
            let (values, scope, row_state) = (values.clone(), state.clone(), state.clone());
            let test_id = match kind {
                ValueGroup::Inputs => "nv-dt-source-this-use",
                ValueGroup::Variant => "nv-dt-source-variant",
                ValueGroup::Base => "nv-dt-source-all-uses",
            };
            Node::new()
                .style(TypedStyle::new().flex_col().gap(6.0))
                .child(
                    Node::new()
                        .test_id(test_id)
                        .style(move || TypedStyle::new().font_size(10.5).text_color(pal().text_muted))
                        .child(Text(move || scope_of(&scope, kind))),
                )
                .child(For::new(values, Value::key, move |value| row(&row_state, pal, value)))
        },
    )
}

/// What changes with a value: this use of the component, the active variant, or every use.
fn scope_of(state: &DevToolsState, kind: ValueGroup) -> String {
    let name = state.detail.with(|d| d.as_ref().and_then(|d| Some(d.components.last()?.name.clone())));
    let Some(name) = name else { return "On this element".to_owned() };
    match kind {
        ValueGroup::Inputs => format!("This {name}"),
        ValueGroup::Variant => {
            let variant = state.source_values().with(|vals| {
                vals.iter()
                    .find(|v| !v.is_input() && v.variant.is_some())
                    .and_then(|v| v.variant.clone())
            });
            match variant {
                Some(v) => format!("{name} \u{00b7} {v}"),
                None => format!("{name} \u{00b7} Variant"),
            }
        }
        ValueGroup::Base => {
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
    }
}

fn header<P: Fn() -> DevToolsPalette + Copy + 'static>(state: &DevToolsState, pal: P) -> impl View + use<P> {
    let (undo, redo, new_var, cp_toggle) = (state.clone(), state.clone(), state.clone(), state.clone());
    let (can_undo, can_redo, can_new, can_cp, cp_is_open) = (
        state.clone(),
        state.clone(),
        state.clone(),
        state.clone(),
        state.clone(),
    );
    Node::new()
        .style(TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(6.0))
        .child(
            Node::new()
                .style(move || {
                    TypedStyle::new().flex_grow(1.0).font_size(11.0).font_weight(700).text_color(pal().text_muted)
                })
                .child(Text("Source")),
        )
        .child(Show::new(
            move || can_cp.can_open_component_page() || can_cp.component_page_open(),
            move || {
                let is_open_style = cp_is_open.clone();
                let is_open_lbl = cp_is_open.clone();
                let toggle = cp_toggle.clone();
                let button = Node::new()
                    .test_id("nv-dt-component-page-toggle")
                    .style(move || {
                        let p = pal();
                        let active = is_open_style.component_page_open();
                        TypedStyle::new()
                            .cursor(CursorKind::Pointer)
                            .padding_xy(7.0, 2.0)
                            .border_radius(4.0)
                            .border_width(1.0)
                            .border_color(if active { p.accent } else { p.border })
                            .bg(if active { p.accent } else { p.bg_elevated })
                            .font_size(10.5)
                            .text_color(if active { p.accent_fg } else { p.text })
                    });
                pressable(button, AriaRole::Button, "Open Component Page", move || {
                    toggle.toggle_component_page()
                })
                .child(Text(move || {
                    if is_open_lbl.component_page_open() {
                        "Close Page"
                    } else {
                        "Component Page"
                    }
                }))
            },
        ))
        .child(step(
            pal,
            "nv-dt-source-new-variant",
            "New variant",
            move || can_new.can_add_variant() && !can_new.adding_variant(),
            move || new_var.begin_add_variant(),
        ))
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
