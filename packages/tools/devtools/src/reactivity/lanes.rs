//! Signal, Memo, and Effect DAG lane cards for the Reactive Graph Panel.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_engine::devtools::{
    ReactiveDepRefWire, ReactiveEffectWire, ReactiveGraphWire, ReactiveMemoWire,
    ReactiveSignalWire, TreeSnapshot,
};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::CursorKind;
use nativeview_view::{Node, Show, Text, View};

use crate::palette::DevToolsPalette;
use crate::reactivity::{
    bound_node_preview, flush_trigger_count, memo_state_label, signal_kind_label, ReactiveFilter,
    ReactiveNodeRef, ReactiveValueMap,
};
use crate::state::DevToolsState;
use crate::MONO_FONT;

pub(crate) fn lane_title<P: Fn() -> DevToolsPalette + Copy + 'static>(
    title: String,
    pal: P,
) -> impl View + use<P> {
    Node::new()
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .font_size(11.0)
                .font_weight(700)
                .text_color(p.text_muted)
        })
        .child(Text(title))
}

pub(crate) fn empty_note<P: Fn() -> DevToolsPalette + Copy + 'static>(
    msg: &'static str,
    pal: P,
) -> impl View + use<P> {
    Node::new()
        .style(move || {
            let p = pal();
            TypedStyle::new().font_size(10.5).text_color(p.text_muted)
        })
        .child(Text(msg))
}

fn lane_box<P: Fn() -> DevToolsPalette + Copy + 'static>(
    test_id: &'static str,
    title: String,
    pal: P,
) -> Node {
    Node::new()
        .test_id(test_id)
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .flex_col()
                .flex_grow(1.0)
                .flex_basis_px(220.0)
                .min_width_px(200.0)
                .gap(4.0)
                .padding(8.0)
                .border_radius(6.0)
                .border_width(1.0)
                .border_color(p.border)
                .bg(p.bg_subtle)
        })
        .child(lane_title(title, pal))
}

pub(crate) fn signals_lane<P: Fn() -> DevToolsPalette + Copy + 'static>(
    state: DevToolsState,
    pal: P,
    graph: &ReactiveGraphWire,
    values: &ReactiveValueMap,
    filter: ReactiveFilter,
    selected: Option<ReactiveNodeRef>,
) -> impl View + use<P> {
    let items: Vec<&ReactiveSignalWire> = graph
        .signals
        .iter()
        .filter(|s| {
            filter != ReactiveFilter::Dirty
                || s.version > 1
                || flush_trigger_count(
                    graph,
                    ReactiveDepRefWire {
                        kind: s.kind,
                        index: s.index,
                    },
                ) > 0
        })
        .collect();
    let mut box_node = lane_box(
        "nv-dt-react-signals",
        format!("Sources · Signals ({})", items.len()),
        pal,
    );
    if items.is_empty() {
        box_node = box_node.child(empty_note("No matching signal sources.", pal));
    }
    for sig in items {
        let node_ref = ReactiveNodeRef::Signal(sig.kind, sig.index);
        let is_sel = selected == Some(node_ref);
        let preview = values.get(sig.kind, sig.index);
        let name = match preview.and_then(|p| p.label.as_deref()) {
            Some(lbl) => format!("{} #{} ({lbl})", signal_kind_label(sig.kind), sig.index),
            None => format!("{} #{}", signal_kind_label(sig.kind), sig.index),
        };
        let inv = preview.and_then(|p| p.invalidations).unwrap_or(sig.version);
        let val_str = preview.map(|p| p.value.clone());
        let subs_str = format!("{} sub(s) · v{inv}", sig.subscribers.len());
        let s_clk = state.clone();

        box_node = box_node.child(
            Node::new()
                .test_id(format!("nv-dt-signal-{}-{}", sig.kind, sig.index))
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .cursor(CursorKind::Pointer)
                        .flex_col()
                        .gap(2.0)
                        .padding_xy(7.0, 5.0)
                        .border_radius(5.0)
                        .border_width(1.0)
                        .border_color(if is_sel { p.accent } else { p.border })
                        .bg(if is_sel { p.bg_selected } else { p.bg_elevated })
                })
                .on_press(move |_| s_clk.selected_reactive.set(Some(node_ref)))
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
                                        .font_size(10.5)
                                        .font_weight(600)
                                        .text_color(p.tag)
                                })
                                .child(Text(name)),
                        )
                        .child(
                            Node::new()
                                .style(move || {
                                    let p = pal();
                                    TypedStyle::new()
                                        .font_family(MONO_FONT)
                                        .font_size(9.5)
                                        .text_color(p.text_muted)
                                })
                                .child(Text(subs_str)),
                        ),
                )
                .child(Show::new(val_str.is_some(), move || {
                    let v = val_str.clone().unwrap_or_default();
                    Node::new()
                        .style(move || {
                            let p = pal();
                            TypedStyle::new()
                                .font_family(MONO_FONT)
                                .font_size(10.0)
                                .text_color(p.edited)
                        })
                        .child(Text(format!("= {v}")))
                })),
        );
    }
    box_node
}

pub(crate) fn memos_lane<P: Fn() -> DevToolsPalette + Copy + 'static>(
    state: DevToolsState,
    pal: P,
    graph: &ReactiveGraphWire,
    values: &ReactiveValueMap,
    filter: ReactiveFilter,
    selected: Option<ReactiveNodeRef>,
) -> impl View + use<P> {
    let items: Vec<&ReactiveMemoWire> = graph
        .memos
        .iter()
        .filter(|m| filter != ReactiveFilter::Dirty || m.state != 0)
        .collect();
    let mut box_node = lane_box(
        "nv-dt-react-memos",
        format!("Derived · Memos ({})", items.len()),
        pal,
    );
    if items.is_empty() {
        box_node = box_node.child(empty_note("No matching memos.", pal));
    }
    for memo in items {
        let node_ref = ReactiveNodeRef::Memo(memo.index);
        let is_sel = selected == Some(node_ref);
        let is_dirty = memo.state != 0;
        let preview = values.get(3, memo.index);
        let name = match preview.and_then(|p| p.label.as_deref()) {
            Some(lbl) => format!("Memo #{} ({lbl})", memo.index),
            None => format!("Memo #{}", memo.index),
        };
        let inv = preview.and_then(|p| p.invalidations).unwrap_or(memo.version);
        let val_str = preview.map(|p| p.value.clone());
        let state_lbl = memo_state_label(memo.state);
        let meta = format!(
            "{} deps → {} subs · v{inv}",
            memo.deps.len(),
            memo.subscribers.len()
        );
        let s_clk = state.clone();

        box_node = box_node.child(
            Node::new()
                .test_id(format!("nv-dt-memo-{}", memo.index))
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .cursor(CursorKind::Pointer)
                        .flex_col()
                        .gap(2.0)
                        .padding_xy(7.0, 5.0)
                        .border_radius(5.0)
                        .border_width(1.0)
                        .border_color(if is_sel { p.accent } else { p.border })
                        .bg(if is_sel { p.bg_selected } else { p.bg_elevated })
                })
                .on_press(move |_| s_clk.selected_reactive.set(Some(node_ref)))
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
                                        .font_size(10.5)
                                        .font_weight(600)
                                        .text_color(p.component)
                                })
                                .child(Text(name)),
                        )
                        .child(
                            Node::new()
                                .style(move || {
                                    let p = pal();
                                    TypedStyle::new()
                                        .padding_xy(4.0, 1.0)
                                        .border_radius(3.0)
                                        .bg(if is_dirty { p.warn_bg } else { p.edited_bg })
                                        .font_family(MONO_FONT)
                                        .font_size(9.0)
                                        .font_weight(700)
                                        .text_color(if is_dirty { p.warn } else { p.edited })
                                })
                                .child(Text(state_lbl)),
                        ),
                )
                .child(
                    Node::new()
                        .style(move || {
                            let p = pal();
                            TypedStyle::new()
                                .font_family(MONO_FONT)
                                .font_size(9.5)
                                .text_color(p.text_muted)
                        })
                        .child(Text(meta)),
                )
                .child(Show::new(val_str.is_some(), move || {
                    let v = val_str.clone().unwrap_or_default();
                    Node::new()
                        .style(move || {
                            let p = pal();
                            TypedStyle::new()
                                .font_family(MONO_FONT)
                                .font_size(10.0)
                                .text_color(p.edited)
                        })
                        .child(Text(format!("= {v}")))
                })),
        );
    }
    box_node
}

pub(crate) fn effects_lane<P: Fn() -> DevToolsPalette + Copy + 'static>(
    state: DevToolsState,
    pal: P,
    graph: &ReactiveGraphWire,
    tree: Option<&TreeSnapshot>,
    filter: ReactiveFilter,
    selected: Option<ReactiveNodeRef>,
) -> impl View + use<P> {
    let items: Vec<&ReactiveEffectWire> = graph
        .effects
        .iter()
        .filter(|e| filter != ReactiveFilter::Dirty || e.dirty)
        .collect();
    let mut box_node = lane_box(
        "nv-dt-react-effects",
        format!("Sinks · Effects ({})", items.len()),
        pal,
    );
    if items.is_empty() {
        box_node = box_node.child(empty_note("No matching effects.", pal));
    }
    for eff in items {
        let node_ref = ReactiveNodeRef::Effect(eff.index);
        let is_sel = selected == Some(node_ref);
        let dirty = eff.dirty;
        let title = format!("Effect #{}", eff.index);
        let runs = format!("{}× · {} dep(s)", eff.run_count, eff.deps.len());
        let bound_preview = eff
            .target_node
            .and_then(|nid| bound_node_preview(tree, nid).map(|p| (nid, p)));
        let s_clk = state.clone();
        let s_bound = state.clone();

        box_node = box_node.child(
            Node::new()
                .test_id(format!("nv-dt-react-effect-card-{}", eff.index))
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .cursor(CursorKind::Pointer)
                        .flex_col()
                        .gap(2.0)
                        .padding_xy(7.0, 5.0)
                        .border_radius(5.0)
                        .border_width(1.0)
                        .border_color(if is_sel { p.accent } else { p.border })
                        .bg(if is_sel { p.bg_selected } else { p.bg_elevated })
                })
                .on_press(move |_| s_clk.selected_reactive.set(Some(node_ref)))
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
                                        .font_size(10.5)
                                        .font_weight(600)
                                        .text_color(if dirty { p.warn } else { p.text })
                                })
                                .child(Text(title)),
                        )
                        .child(
                            Node::new()
                                .style(move || {
                                    let p = pal();
                                    TypedStyle::new()
                                        .font_family(MONO_FONT)
                                        .font_size(9.5)
                                        .text_color(p.text_muted)
                                })
                                .child(Text(runs)),
                        ),
                )
                .child(Show::new(bound_preview.is_some(), move || {
                    let (nid, preview_txt) = bound_preview
                        .clone()
                        .unwrap_or_else(|| (0, String::new()));
                    let s_j = s_bound.clone();
                    Node::new()
                        .style(move || {
                            let p = pal();
                            TypedStyle::new()
                                .cursor(CursorKind::Pointer)
                                .font_family(MONO_FONT)
                                .font_size(9.5)
                                .text_color(p.accent)
                        })
                        .on_press(move |cx| {
                            cx.stop_propagation();
                            s_j.jump_to_node(nid);
                        })
                        .child(Text(format!("→ #{nid} {preview_txt}")))
                })),
        );
    }
    box_node
}
