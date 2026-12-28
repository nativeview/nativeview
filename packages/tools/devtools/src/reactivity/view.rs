//! Top-level Reactive Graph Panel layout composing summary KPIs, filter chips, 3-lane DAG,
//! selected node inspector, causality chains, and recent flushes.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_engine::devtools::{ReactiveGraphWire, TreeSnapshot};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{CursorKind, FlexWrap, Overflow};
use nativeview_view::{IntoAnyView, Match, Node, Text, View};

use crate::palette::DevToolsPalette;
use crate::reactivity::detail::{effect_chain_row, flush_row_view, selected_reactive_card};
use crate::reactivity::lanes::{effects_lane, empty_note, lane_title, memos_lane, signals_lane};
use crate::reactivity::{total_edge_count, ReactiveFilter, ReactiveNodeRef, ReactiveValueMap};
use crate::state::DevToolsState;
use crate::MONO_FONT;

const FILTER_OPTIONS: [(&str, &str, ReactiveFilter); 5] = [
    ("nv-dt-react-filter-all", "All", ReactiveFilter::All),
    ("nv-dt-react-filter-signals", "Signals", ReactiveFilter::Signals),
    ("nv-dt-react-filter-memos", "Memos", ReactiveFilter::Memos),
    ("nv-dt-react-filter-effects", "Effects", ReactiveFilter::Effects),
    ("nv-dt-react-filter-dirty", "Dirty", ReactiveFilter::Dirty),
];

/// Renders the live `Signal -> Memo -> Effect -> Node` Reactive Graph Panel.
pub(crate) fn reactivity_pane_view(
    state: DevToolsState,
    pal: impl Fn() -> DevToolsPalette + Copy + 'static,
) -> impl View {
    let s_snap = state.clone();
    Node::new()
        .test_id("nv-devtools-reactivity-pane")
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .flex_col()
                .flex_grow(1.0)
                .flex_shrink(1.0)
                .flex_basis_px(0.0)
                .min_height_px(0.0)
                .overflow_x(Overflow::Hidden)
                .overflow_y(Overflow::Auto)
                .padding(8.0)
                .gap(8.0)
                .bg(p.bg)
        })
        .child(Match::new(
            move || {
                (
                    s_snap.reactivity.get(),
                    s_snap.reactive_values.get(),
                    s_snap.reactive_filter.get(),
                    s_snap.selected_reactive.get(),
                    s_snap.tree.get(),
                )
            },
            move |(graph, values, filter, selected, tree): &(
                ReactiveGraphWire,
                ReactiveValueMap,
                ReactiveFilter,
                Option<ReactiveNodeRef>,
                Option<TreeSnapshot>,
            )| {
                reactivity_body_view(
                    state.clone(),
                    pal,
                    graph.clone(),
                    values.clone(),
                    *filter,
                    *selected,
                    tree.clone(),
                )
                .into_any_view()
            },
        ))
}

fn stat_pill(
    label: &'static str,
    value: String,
    pal: impl Fn() -> DevToolsPalette + Copy + 'static,
) -> impl View {
    Node::new()
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .gap(5.0)
                .padding_xy(8.0, 4.0)
                .border_radius(5.0)
                .border_width(1.0)
                .border_color(p.border)
                .bg(p.bg_subtle)
        })
        .child(
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new().font_size(10.5).text_color(p.text_muted)
                })
                .child(Text(label)),
        )
        .child(
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .font_family(MONO_FONT)
                        .font_size(11.0)
                        .font_weight(700)
                        .text_color(p.text)
                })
                .child(Text(value)),
        )
}

fn reactivity_body_view<P: Fn() -> DevToolsPalette + Copy + 'static>(
    state: DevToolsState,
    pal: P,
    graph: ReactiveGraphWire,
    values: ReactiveValueMap,
    filter: ReactiveFilter,
    selected: Option<ReactiveNodeRef>,
    tree: Option<TreeSnapshot>,
) -> impl View + use<P> {
    let edges = total_edge_count(&graph);

    let mut filter_bar = Node::new().style(
        TypedStyle::new()
            .flex_row()
            .flex_wrap(FlexWrap::Wrap)
            .align_items(FlexAlign::Center)
            .gap(4.0),
    );
    for (tid, label, f_val) in FILTER_OPTIONS {
        let active = filter == f_val;
        let s = state.clone();
        filter_bar = filter_bar.child(
            Node::new()
                .test_id(tid)
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .cursor(CursorKind::Pointer)
                        .padding_xy(7.0, 3.0)
                        .border_radius(4.0)
                        .border_width(1.0)
                        .border_color(if active { p.accent } else { p.border })
                        .bg(if active { p.accent } else { p.bg_elevated })
                        .font_size(10.5)
                        .font_weight(if active { 600 } else { 500 })
                        .text_color(if active { p.accent_fg } else { p.text })
                })
                .on_press(move |_| s.reactive_filter.set(f_val))
                .child(Text(label)),
        );
    }

    let mut root = Node::new()
        .style(TypedStyle::new().flex_col().gap(8.0))
        .child(
            Node::new()
                .test_id("nv-dt-react-summary")
                .style(
                    TypedStyle::new()
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .gap(6.0),
                )
                .child(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .flex_row()
                                .flex_wrap(FlexWrap::Wrap)
                                .gap(6.0),
                        )
                        .child(stat_pill("Signals", graph.signals.len().to_string(), pal))
                        .child(stat_pill("Memos", graph.memos.len().to_string(), pal))
                        .child(stat_pill("Effects", graph.effects.len().to_string(), pal))
                        .child(stat_pill("Edges", edges.to_string(), pal))
                        .child(stat_pill("Flushes", graph.total_flushes.to_string(), pal)),
                )
                .child(filter_bar),
        );

    let show_signals = matches!(
        filter,
        ReactiveFilter::All | ReactiveFilter::Signals | ReactiveFilter::Dirty
    );
    let show_memos = matches!(
        filter,
        ReactiveFilter::All | ReactiveFilter::Memos | ReactiveFilter::Dirty
    );
    let show_effects = matches!(
        filter,
        ReactiveFilter::All | ReactiveFilter::Effects | ReactiveFilter::Dirty
    );

    let mut lanes = Node::new()
        .test_id("nv-dt-react-dag")
        .style(
            TypedStyle::new()
                .flex_row()
                .flex_wrap(FlexWrap::Wrap)
                .gap(8.0),
        );
    if show_signals {
        lanes = lanes.child(signals_lane(state.clone(), pal, &graph, &values, filter, selected));
    }
    if show_memos {
        lanes = lanes.child(memos_lane(state.clone(), pal, &graph, &values, filter, selected));
    }
    if show_effects {
        lanes = lanes.child(effects_lane(
            state.clone(),
            pal,
            &graph,
            tree.as_ref(),
            filter,
            selected,
        ));
    }
    root = root.child(lanes);

    if let Some(sel) = selected {
        root = root.child(selected_reactive_card(
            state.clone(),
            pal,
            sel,
            &graph,
            &values,
            tree.as_ref(),
        ));
    }

    let mut chains = Node::new()
        .test_id("nv-dt-react-chains")
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .flex_col()
                .gap(4.0)
                .padding(8.0)
                .border_radius(6.0)
                .border_width(1.0)
                .border_color(p.border)
                .bg(p.bg_subtle)
        })
        .child(lane_title(
            format!("Causality Chains ({} effects)", graph.effects.len()),
            pal,
        ));
    if graph.effects.is_empty() {
        chains = chains.child(empty_note("No live reactive effects recorded.", pal));
    } else {
        for eff in &graph.effects {
            chains = chains.child(effect_chain_row(state.clone(), pal, eff, &graph, &values));
        }
    }
    root = root.child(chains);

    let mut flushes_card = Node::new()
        .test_id("nv-dt-react-flushes")
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .flex_col()
                .gap(4.0)
                .padding(8.0)
                .border_radius(6.0)
                .border_width(1.0)
                .border_color(p.border)
                .bg(p.bg_subtle)
        })
        .child(lane_title(
            format!("Recent Flushes ({})", graph.flushes.len()),
            pal,
        ));
    if graph.flushes.is_empty() {
        flushes_card = flushes_card.child(empty_note("No reactive flushes recorded yet.", pal));
    } else {
        for flush in graph.flushes.iter().rev().take(16) {
            flushes_card = flushes_card.child(flush_row_view(pal, flush));
        }
    }
    root.child(flushes_card)
}
