//! Reactivity causality graph (`Signal -> Memo -> Effect -> Node`) and recent flush inspector pane.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_engine::devtools::{FlushTraceWire, ReactiveEffectWire, ReactiveGraphWire};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{CursorKind, FlexWrap, Overflow};
use nativeview_view::{IntoAnyView, Match, Node, Show, Text, View};

use crate::palette::DevToolsPalette;
use crate::state::DevToolsState;

const MONO_FONT: &str = "ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace";

/// Renders the live `Signal -> Memo -> Effect -> Node` causality inspector tab.
pub(crate) fn reactivity_pane_view(
    state: DevToolsState,
    pal: impl Fn() -> DevToolsPalette + Copy + 'static,
) -> impl View {
    let s_graph = state.clone();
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
            move || s_graph.reactivity.get(),
            move |graph: &ReactiveGraphWire| {
                reactivity_body_view(state.clone(), pal, graph.clone()).into_any_view()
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
                        .font_size(11.5)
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
) -> impl View + use<P> {
    let mut root = Node::new()
        .style(TypedStyle::new().flex_col().gap(8.0))
        .child(
            // Summary metrics bar
            Node::new()
                .test_id("nv-dt-react-summary")
                .style(
                    TypedStyle::new()
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(6.0),
                )
                .child(stat_pill("Signals", graph.signals.len().to_string(), pal))
                .child(stat_pill("Memos", graph.memos.len().to_string(), pal))
                .child(stat_pill("Effects", graph.effects.len().to_string(), pal))
                .child(stat_pill("Flushes", graph.total_flushes.to_string(), pal)),
        );

    // Causality chains (`deps -> Effect -> #Node`)
    let mut chains = Node::new()
        .test_id("nv-dt-react-chains")
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .flex_col()
                .gap(5.0)
                .padding(8.0)
                .border_radius(6.0)
                .border_width(1.0)
                .border_color(p.border)
                .bg(p.bg_subtle)
        })
        .child(
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .font_size(11.0)
                        .font_weight(700)
                        .text_color(p.text_muted)
                })
                .child(Text(format!("Causality Chains ({} effects)", graph.effects.len()))),
        );

    if graph.effects.is_empty() {
        chains = chains.child(
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new().font_size(11.0).text_color(p.text_muted)
                })
                .child(Text("No live reactive effects recorded on this surface.")),
        );
    } else {
        for eff in &graph.effects {
            chains = chains.child(effect_chain_row(state.clone(), pal, eff, &graph));
        }
    }
    root = root.child(chains);

    // Recent Flushes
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
        .child(
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .font_size(11.0)
                        .font_weight(700)
                        .text_color(p.text_muted)
                })
                .child(Text(format!("Recent Flushes ({})", graph.flushes.len()))),
        );

    if graph.flushes.is_empty() {
        flushes_card = flushes_card.child(
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new().font_size(11.0).text_color(p.text_muted)
                })
                .child(Text("No reactive flushes recorded yet.")),
        );
    } else {
        for flush in graph.flushes.iter().rev().take(16) {
            flushes_card = flushes_card.child(flush_row_view(pal, flush));
        }
    }
    root = root.child(flushes_card);
    root
}

fn effect_chain_row<P: Fn() -> DevToolsPalette + Copy + 'static>(
    state: DevToolsState,
    pal: P,
    eff: &ReactiveEffectWire,
    graph: &ReactiveGraphWire,
) -> impl View + use<P> {
    let mut chain_parts: Vec<String> = Vec::new();
    for d in &eff.deps {
        if d.kind == 3
            && let Some(memo) = graph.memos.iter().find(|m| m.index == d.index)
            && !memo.deps.is_empty()
        {
            let upstream: Vec<String> = memo.deps.iter().map(|u| u.display_label()).collect();
            chain_parts.push(format!("[{}] → Memo #{}", upstream.join(", "), memo.index));
        } else {
            chain_parts.push(d.display_label());
        }
    }
    let dep_str = if chain_parts.is_empty() {
        "(static)".to_owned()
    } else {
        chain_parts.join(" + ")
    };
    let eff_label = format!("Effect #{} ({}×)", eff.index, eff.run_count);
    let target_node = eff.target_node;
    let dirty = eff.dirty;

    Node::new()
        .test_id(format!("nv-dt-effect-{}", eff.index))
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .flex_row()
                .flex_wrap(FlexWrap::Wrap)
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .gap(6.0)
                .padding_xy(6.0, 4.0)
                .border_radius(4.0)
                .bg(p.bg_elevated)
        })
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .gap(5.0),
                )
                .child(
                    Node::new()
                        .style(move || {
                            let p = pal();
                            TypedStyle::new()
                                .font_family(MONO_FONT)
                                .font_size(10.5)
                                .text_color(p.component)
                        })
                        .child(Text(dep_str)),
                )
                .child(
                    Node::new()
                        .style(move || {
                            let p = pal();
                            TypedStyle::new()
                                .font_family(MONO_FONT)
                                .font_size(10.5)
                                .font_weight(600)
                                .text_color(if dirty { p.warn } else { p.text })
                        })
                        .child(Text(format!("→ {eff_label}"))),
                ),
        )
        .child(Show::new(target_node.is_some(), move || {
            let nid = target_node.unwrap_or(0);
            let s = state.clone();
            Node::new()
                .test_id(format!("nv-dt-effect-node-{nid}"))
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .cursor(CursorKind::Pointer)
                        .padding_xy(6.0, 2.0)
                        .border_radius(4.0)
                        .bg(p.accent)
                        .font_family(MONO_FONT)
                        .font_size(10.0)
                        .font_weight(600)
                        .text_color(p.accent_fg)
                })
                .on_press(move |_| s.jump_to_node(nid))
                .child(Text(format!("→ Node #{nid}")))
        }))
}

fn flush_row_view<P: Fn() -> DevToolsPalette + Copy + 'static>(
    pal: P,
    flush: &FlushTraceWire,
) -> impl View + use<P> {
    let causes = if flush.triggered_by.is_empty() {
        "mount".to_owned()
    } else {
        flush
            .triggered_by
            .iter()
            .map(|d| d.display_label())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let meta = format!(
        "#{} · {} effects · {} pass · {} µs",
        flush.seq, flush.effects_run, flush.passes, flush.duration_us
    );
    let cycle = flush.cycle_detected;

    Node::new()
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .flex_row()
                .flex_wrap(FlexWrap::Wrap)
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .gap(6.0)
                .padding_xy(6.0, 3.0)
                .border_radius(4.0)
                .bg(if cycle { p.error_bg } else { p.bg_elevated })
        })
        .child(
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .font_family(MONO_FONT)
                        .font_size(10.5)
                        .text_color(if cycle { p.error } else { p.text })
                })
                .child(Text(meta)),
        )
        .child(
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .font_family(MONO_FONT)
                        .font_size(10.0)
                        .text_color(p.text_muted)
                })
                .child(Text(format!("by {causes}"))),
        )
}
