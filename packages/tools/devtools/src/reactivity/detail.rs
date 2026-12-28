//! Selected reactive node detail card, causality chains, and flush trace rows.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_engine::devtools::{
    FlushTraceWire, ReactiveDepRefWire, ReactiveEffectWire, ReactiveGraphWire, TreeSnapshot,
};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{CursorKind, FlexWrap};
use nativeview_view::{Node, Show, Text, View};

use crate::palette::DevToolsPalette;
use crate::reactivity::{
    bound_node_preview, flush_trigger_count, memo_state_label, signal_kind_label, ReactiveNodeRef,
    ReactiveValueMap,
};
use crate::state::DevToolsState;
use crate::MONO_FONT;

pub(crate) fn selected_reactive_card<P: Fn() -> DevToolsPalette + Copy + 'static>(
    state: DevToolsState,
    pal: P,
    selected: ReactiveNodeRef,
    graph: &ReactiveGraphWire,
    values: &ReactiveValueMap,
    tree: Option<&TreeSnapshot>,
) -> impl View + use<P> {
    let (title, summary, edges_in, edges_out, value_line, jump_node) = match selected {
        ReactiveNodeRef::Signal(kind, idx) => {
            let sig = graph
                .signals
                .iter()
                .find(|s| s.kind == kind && s.index == idx);
            let prev = values.get(kind, idx);
            let title = format!("{} #{idx}", signal_kind_label(kind));
            let triggers = flush_trigger_count(graph, ReactiveDepRefWire { kind, index: idx });
            let summary = sig.map_or_else(
                || "disposed".to_owned(),
                |s| format!("scope #{} · version {} · triggered {triggers} flush(es)", s.owner_scope, s.version),
            );
            let out: Vec<String> = sig
                .map(|s| {
                    s.subscribers
                        .iter()
                        .map(|sub| {
                            if sub.is_memo {
                                format!("Memo #{}", sub.index)
                            } else {
                                format!("Effect #{}", sub.index)
                            }
                        })
                        .collect()
                })
                .unwrap_or_default();
            let val = prev.map(|p| match p.type_name {
                Some(ref ty) => format!("{}: {ty} = {}", p.label.as_deref().unwrap_or("value"), p.value),
                None => format!("value = {}", p.value),
            });
            (title, summary, Vec::new(), out, val, None)
        }
        ReactiveNodeRef::Memo(idx) => {
            let memo = graph.memos.iter().find(|m| m.index == idx);
            let prev = values.get(3, idx);
            let title = format!("Memo #{idx}");
            let summary = memo.map_or_else(
                || "disposed".to_owned(),
                |m| {
                    format!(
                        "state={} · scope #{} · version {}",
                        memo_state_label(m.state),
                        m.owner_scope,
                        m.version
                    )
                },
            );
            let ins: Vec<String> = memo
                .map(|m| m.deps.iter().map(|d| d.display_label()).collect())
                .unwrap_or_default();
            let out: Vec<String> = memo
                .map(|m| {
                    m.subscribers
                        .iter()
                        .map(|sub| {
                            if sub.is_memo {
                                format!("Memo #{}", sub.index)
                            } else {
                                format!("Effect #{}", sub.index)
                            }
                        })
                        .collect()
                })
                .unwrap_or_default();
            let val = prev.map(|p| match p.type_name {
                Some(ref ty) => format!("{}: {ty} = {}", p.label.as_deref().unwrap_or("value"), p.value),
                None => format!("value = {}", p.value),
            });
            (title, summary, ins, out, val, None)
        }
        ReactiveNodeRef::Effect(idx) => {
            let eff = graph.effects.iter().find(|e| e.index == idx);
            let title = format!("Effect #{idx}");
            let summary = eff.map_or_else(
                || "disposed".to_owned(),
                |e| {
                    format!(
                        "runs={}× · dirty={} · scope #{} (depth {})",
                        e.run_count, e.dirty, e.owner_scope, e.scope_depth
                    )
                },
            );
            let ins: Vec<String> = eff
                .map(|e| e.deps.iter().map(|d| d.display_label()).collect())
                .unwrap_or_default();
            let nid = eff.and_then(|e| e.target_node);
            let val = nid.and_then(|id| bound_node_preview(tree, id).map(|p| format!("target #{id} {p}")));
            let out = nid.map(|id| vec![format!("Node #{id}")]).unwrap_or_default();
            (title, summary, ins, out, val, nid)
        }
    };

    let in_str = if edges_in.is_empty() { "none".to_owned() } else { edges_in.join(", ") };
    let out_str = if edges_out.is_empty() { "none".to_owned() } else { edges_out.join(", ") };

    Node::new()
        .test_id("nv-dt-react-detail")
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .flex_col()
                .gap(4.0)
                .padding(8.0)
                .border_radius(6.0)
                .border_width(1.0)
                .border_color(p.accent)
                .bg(p.bg_subtle)
        })
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .gap(6.0),
                )
                .child(
                    Node::new()
                        .style(move || {
                            let p = pal();
                            TypedStyle::new()
                                .font_family(MONO_FONT)
                                .font_size(11.0)
                                .font_weight(700)
                                .text_color(p.accent)
                        })
                        .child(Text(format!("Inspector · {title}"))),
                )
                .child(Show::new(jump_node.is_some(), move || {
                    let nid = jump_node.unwrap_or(0);
                    let s = state.clone();
                    Node::new()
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
                        .child(Text(format!("Inspect Node #{nid}")))
                })),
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
                .child(Text(summary)),
        )
        .child(
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .font_family(MONO_FONT)
                        .font_size(10.0)
                        .text_color(p.text)
                })
                .child(Text(format!("Upstream deps: {in_str}   |   Subscribers: {out_str}"))),
        )
        .child(Show::new(value_line.is_some(), move || {
            let v = value_line.clone().unwrap_or_default();
            Node::new()
                .test_id("nv-dt-react-detail-value")
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .padding_xy(6.0, 3.0)
                        .border_radius(4.0)
                        .bg(p.edited_bg)
                        .font_family(MONO_FONT)
                        .font_size(10.5)
                        .text_color(p.edited)
                })
                .child(Text(v))
        }))
}

pub(crate) fn effect_chain_row<P: Fn() -> DevToolsPalette + Copy + 'static>(
    state: DevToolsState,
    pal: P,
    eff: &ReactiveEffectWire,
    graph: &ReactiveGraphWire,
    values: &ReactiveValueMap,
) -> impl View + use<P> {
    let mut chain_parts: Vec<String> = Vec::new();
    for d in &eff.deps {
        if d.kind == 3
            && let Some(memo) = graph.memos.iter().find(|m| m.index == d.index)
            && !memo.deps.is_empty()
        {
            let upstream: Vec<String> = memo.deps.iter().map(|u| u.display_label()).collect();
            let mval = values
                .get(3, memo.index)
                .map(|p| format!("={}", p.value))
                .unwrap_or_default();
            chain_parts.push(format!("[{}] → Memo #{}{mval}", upstream.join(", "), memo.index));
        } else {
            let sval = values
                .get(d.kind, d.index)
                .map(|p| format!("={}", p.value))
                .unwrap_or_default();
            chain_parts.push(format!("{}{sval}", d.display_label()));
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

pub(crate) fn flush_row_view<P: Fn() -> DevToolsPalette + Copy + 'static>(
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
                .bg(if cycle { p.error_bg } else { ColorRgba::TRANSPARENT })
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
