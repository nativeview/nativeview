//! NativeView `view!` tab surface and node-attached `Elements` inspector section for `nv.gestures`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use nativeview_abi::{ColorRgba, FlexAlign};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_view::control::{For, Show};
use nativeview_view::devtools::PluginUiContext;
use nativeview_view::devtools::kit::{
    DtPalette, dt_badge, dt_button, dt_chip, dt_empty, dt_kv, dt_scroll_pane, dt_section,
    dt_toolbar,
};
use nativeview_view::{AnyView, IntoAnyView, Node, Text, View};

use super::{
    GestureDevToolsRecorder, GestureLogState, GestureNodeSnapshot, GestureTransitionEntry,
};

fn state_colors(state: GestureLogState, p: DtPalette) -> (ColorRgba, ColorRgba) {
    match state {
        GestureLogState::Possible => (p.text_muted, p.bg_elevated),
        GestureLogState::Began => (p.warn, p.warn_bg),
        GestureLogState::Changed => (p.tag, p.bg_selected),
        GestureLogState::Recognized => (p.success, p.success_bg),
        GestureLogState::Ended => (p.accent_fg, p.accent),
        GestureLogState::Cancelled => (p.warn, p.warn_bg),
        GestureLogState::Failed => (p.error, p.error_bg),
    }
}

fn render_node_row(
    snap: GestureNodeSnapshot,
    pal: impl Fn() -> DtPalette + Copy + 'static,
) -> impl View {
    let p_now = pal();
    let label = match &snap.test_id {
        Some(tid) => format!("#{} ({tid})", snap.node_id.raw()),
        None => format!("#{}", snap.node_id.raw()),
    };
    let kinds: String = snap
        .leaves
        .iter()
        .map(|l| l.kind)
        .collect::<Vec<_>>()
        .join(", ");
    let summary = format!(
        "{} leaf(s) [{}] · {} group(s) · {} rel(s)",
        snap.leaves.len(),
        kinds,
        snap.groups.len(),
        snap.relations.len()
    );
    Node::new()
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .gap(6.0)
                .padding_xy(6.0, 4.0)
                .border_radius(4.0)
                .bg(p.bg_elevated)
        })
        .child(dt_badge(label, p_now.tag, p_now.bg_subtle))
        .child(dt_badge(
            format!("touch-action: {}", snap.touch_action),
            p_now.text_muted,
            p_now.bg_subtle,
        ))
        .child(
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .flex_grow(1.0)
                        .min_width_px(0.0)
                        .text_color(p.text)
                        .font_size(11.0)
                })
                .child(Text(summary)),
        )
}

fn render_transition_row(
    entry: GestureTransitionEntry,
    pal: impl Fn() -> DtPalette + Copy + 'static,
) -> impl View {
    let p_now = pal();
    let (from_fg, from_bg) = state_colors(entry.from_state, p_now);
    let (to_fg, to_bg) = state_colors(entry.to_state, p_now);
    let mut meta = format!("#{} {} ptr={}", entry.node_id.raw(), entry.recognizer_kind, entry.pointer_id);
    if !entry.detail.is_empty() {
        meta.push_str(" · ");
        meta.push_str(&entry.detail);
    }
    Node::new()
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .gap(6.0)
                .padding_xy(6.0, 4.0)
                .border_radius(4.0)
                .bg(p.bg_elevated)
        })
        .child(dt_badge(entry.from_state.as_str(), from_fg, from_bg))
        .child(
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new().text_color(p.text_muted).font_size(10.0)
                })
                .child(Text("->")),
        )
        .child(dt_badge(entry.to_state.as_str(), to_fg, to_bg))
        .child(
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .flex_grow(1.0)
                        .min_width_px(0.0)
                        .text_color(p.text)
                        .font_size(11.0)
                })
                .child(Text(meta)),
        )
}

pub(super) fn build_gestures_tab(
    ctx: PluginUiContext,
    recorder: Arc<GestureDevToolsRecorder>,
    active_only: Rc<Cell<bool>>,
    nodes_cache: Rc<RefCell<Vec<GestureNodeSnapshot>>>,
) -> AnyView {
    let pal = move || ctx.palette();
    let ui_rev = LocalSignal::new(0u64);
    let active_sig = LocalSignal::new(active_only.get());

    let toggle_shared_all = Rc::clone(&active_only);
    let toggle_shared_act = Rc::clone(&active_only);
    let clear_rec = Arc::clone(&recorder);

    let toolbar = dt_toolbar(
        pal,
        vec![
            dt_chip(
                "gestures-filter-all",
                "All",
                move || {
                    let _ = ctx.refresh_tick.get();
                    !active_sig.get()
                },
                pal,
                move || {
                    toggle_shared_all.set(false);
                    active_sig.set(false);
                    ui_rev.set(ui_rev.with_untracked(|v| v.wrapping_add(1)));
                },
            ),
            dt_chip(
                "gestures-filter-active",
                "Active Only",
                move || {
                    let _ = ctx.refresh_tick.get();
                    active_sig.get()
                },
                pal,
                move || {
                    toggle_shared_act.set(true);
                    active_sig.set(true);
                    ui_rev.set(ui_rev.with_untracked(|v| v.wrapping_add(1)));
                },
            ),
            dt_button("gestures-clear-log", "Clear Log", pal, move || {
                clear_rec.clear();
                ui_rev.set(ui_rev.with_untracked(|v| v.wrapping_add(1)));
            }),
        ],
    )
    .into_any_view();

    let nodes_for_show = Rc::clone(&nodes_cache);
    let nodes_for_for = Rc::clone(&nodes_cache);
    let nodes_section = dt_section(
        "Attached Gesture Nodes",
        pal,
        vec![Show::new(
            move || {
                let _ = ctx.refresh_tick.get();
                !nodes_for_show.borrow().is_empty()
            },
            move || {
                let nc = Rc::clone(&nodes_for_for);
                For::new(
                    move || {
                        let _ = ctx.refresh_tick.get();
                        nc.borrow().clone()
                    },
                    |n| n.node_id.raw(),
                    move |item| render_node_row(item.get(), pal),
                )
            },
        )
        .fallback(move || dt_empty("No nodes carrying nv.gesture in the live scene.", pal))
        .into_any_view()],
    )
    .into_any_view();

    let log_show_rec = Arc::clone(&recorder);
    let log_for_rec = Arc::clone(&recorder);
    let transitions_section = dt_section(
        "Recognizer State Transitions",
        pal,
        vec![Show::new(
            move || {
                let _ = ctx.refresh_tick.get();
                let _ = ui_rev.get();
                !log_show_rec.entries_filtered(active_sig.get()).is_empty()
            },
            move || {
                let rec = Arc::clone(&log_for_rec);
                For::new(
                    move || {
                        let _ = ctx.refresh_tick.get();
                        let _ = ui_rev.get();
                        rec.entries_filtered(active_sig.get())
                    },
                    |e| e.seq,
                    move |item| render_transition_row(item.get(), pal),
                )
            },
        )
        .fallback(move || dt_empty("No gesture transitions recorded.", pal))
        .into_any_view()],
    )
    .into_any_view();

    dt_scroll_pane(pal, vec![toolbar, nodes_section, transitions_section]).into_any_view()
}

pub(super) fn build_gesture_node_section(
    snap: GestureNodeSnapshot,
    ctx: PluginUiContext,
) -> AnyView {
    let pal = move || ctx.palette();
    let mut rows: Vec<AnyView> = Vec::new();
    rows.push(dt_kv("touch-action", snap.touch_action, pal));
    rows.push(dt_kv("leaves", snap.leaves.len().to_string(), pal));
    rows.push(dt_kv("groups", snap.groups.len().to_string(), pal));
    rows.push(dt_kv("relations", snap.relations.len().to_string(), pal));

    for leaf in &snap.leaves {
        let mut val = format!("{} ({}) [{}]", leaf.kind, leaf.summary, leaf.priority);
        if let Some(h) = leaf.handle {
            val.push_str(&format!(" handle=0x{h:x}"));
        }
        rows.push(dt_kv(format!("leaf[{}]", leaf.slot), val, pal));
    }

    for group in &snap.groups {
        let kind = if group.implicit { "implicit" } else { "explicit" };
        let parent = group
            .parent
            .map_or_else(|| "root".to_owned(), |p| format!("group[{p}]"));
        rows.push(dt_kv(
            format!("group[{}]", group.index),
            format!("{} ({kind}, parent={parent})", group.op),
            pal,
        ));
    }

    for (idx, rel) in snap.relations.iter().enumerate() {
        rows.push(dt_kv(
            format!("rel[{idx}]"),
            format!(
                "leaf[{}] {} handle=0x{:x}",
                rel.source_leaf, rel.kind, rel.target_handle
            ),
            pal,
        ));
    }

    dt_section("Gestures (nv.gesture)", pal, rows).into_any_view()
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    use std::sync::Arc;

    use nativeview_abi::{EventBatchBuf, FrameId, NodeId, SurfaceId, TimestampUs};
    use nativeview_engine::Viewport;
    use nativeview_engine::devtools::{
        DevToolsPlugin, PluginInspectContext, PluginSurfaceFrame, PluginUiEvent, PluginValue,
    };
    use nativeview_reactive::{LocalSignal, ScopeId};
    use nativeview_store::{ChangeSet, NodeStore};
    use nativeview_tables::tables::{DebugId, TextContent};
    use nativeview_view::ReactiveSurface;
    use nativeview_view::devtools::PluginSurfaceView;

    use super::super::*;
    use crate::{GestureHandle, GestureSpec, NodeGestures, PanConfig, TapConfig};

    fn collect_texts(store: &NodeStore) -> Vec<String> {
        store
            .live_nodes()
            .filter_map(|id| store.try_row::<TextContent>(id).map(|t| t.text().to_owned()))
            .collect()
    }

    fn build_sample_store() -> (NodeStore, NodeId, NodeId) {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let gesture_node = tx.create();
        let plain_node = tx.create();
        tx.set_children(NodeId::ROOT, &[gesture_node, plain_node]);
        tx.edit::<DebugId>(gesture_node).test_id("swipe-card");

        let external = GestureHandle::from_raw(0xBEEF);
        let compiled = NodeGestures::new()
            .gesture(GestureSpec::exclusive([
                GestureSpec::tap(TapConfig::new().count(2)),
                GestureSpec::tap(TapConfig::new()).require_to_fail(external),
            ]))
            .simultaneous_gesture(PanConfig::horizontal())
            .compile()
            .expect("compile gestures");
        compiled.write(&mut tx, gesture_node);
        tx.commit_into(&mut ChangeSet::default());
        (store, gesture_node, plain_node)
    }

    #[test]
    fn gestures_plugin_inspects_store_and_node_section() {
        let (store, gesture_node, plain_node) = build_sample_store();
        let rec = GestureDevToolsRecorder::shared();
        let mut plugin = gestures_devtools_plugin(Arc::clone(&rec));

        let meta = plugin.meta();
        assert_eq!(meta.id, "nv.gestures");
        assert_eq!(meta.title, "Gestures");
        assert_eq!(meta.category, "input");
        assert!(meta.has_ui);
        assert!(meta.has_node_inspector);
        assert_eq!(meta.actions.len(), 3);

        let pctx = PluginInspectContext {
            store: &store,
            viewport: Viewport::default(),
            selected_node: Some(gesture_node),
            dark_mode: true,
        };

        // Headless list_nodes & record_transition
        let listed = plugin.invoke("list_nodes", &[], &pctx).expect("list_nodes");
        assert_eq!(listed.get("count").and_then(PluginValue::as_i64), Some(1));

        let rec_res = plugin
            .invoke(
                "record_transition",
                &[
                    ("node_id".into(), PluginValue::Int(i64::from(gesture_node.raw()))),
                    ("recognizer_kind".into(), PluginValue::str("Pan")),
                    ("from_state".into(), PluginValue::str("Possible")),
                    ("to_state".into(), PluginValue::str("Began")),
                    ("pointer_id".into(), PluginValue::Int(1)),
                    ("detail".into(), PluginValue::str("dx=12.0")),
                ],
                &pctx,
            )
            .expect("record_transition");
        assert_eq!(rec_res.get("seq").and_then(PluginValue::as_i64), Some(1));

        // Node-attached inspector section: returns None for plain node, Some for gesture node.
        assert!(plugin.render_node_section(plain_node, &pctx).is_none());
        let sec_frame = plugin
            .render_node_section(gesture_node, &pctx)
            .expect("gesture node section");
        assert!(sec_frame.reset);
        assert!(!sec_frame.nv02_bytes.is_empty());

        // Mirror node section into a host surface and verify leaves/groups/relations text.
        let mut host = ReactiveSurface::new(SurfaceId::from_raw_or_null(2), move || {
            let sig = LocalSignal::new_in_scope(ScopeId::ROOT, Some(sec_frame));
            PluginSurfaceView::new("gesture-node-sec", sig, |_| {}).inline_section()
        });
        host.reconcile(FrameId(1));
        let sec_texts = collect_texts(host.store());
        assert!(sec_texts.iter().any(|t| t == "Gestures (nv.gesture)"));
        assert!(sec_texts.iter().any(|t| t.contains("Tap")));
        assert!(sec_texts.iter().any(|t| t.contains("Exclusive")));
        assert!(sec_texts.iter().any(|t| t.contains("RequireToFail")));
    }

    #[test]
    fn gestures_plugin_ui_roundtrip_filter_and_clear() {
        let (store, gesture_node, _) = build_sample_store();
        let rec = GestureDevToolsRecorder::shared();
        rec.record(
            gesture_node.raw(),
            "Pan",
            GestureLogState::Possible,
            GestureLogState::Began,
            1,
            "active-drag",
            100,
        );
        rec.record(
            gesture_node.raw(),
            "Tap",
            GestureLogState::Began,
            GestureLogState::Failed,
            2,
            "failed-tap",
            120,
        );

        let mut plugin = gestures_devtools_plugin(Arc::clone(&rec));
        let pctx = PluginInspectContext {
            store: &store,
            viewport: Viewport::default(),
            selected_node: None,
            dark_mode: true,
        };
        let frame0 = plugin.mount_ui(&pctx).expect("mount_ui");

        let pending_ev: Rc<RefCell<Option<PluginUiEvent>>> = Rc::new(RefCell::new(None));
        let ev_sink = Rc::clone(&pending_ev);
        let frame_slot: Rc<Cell<Option<LocalSignal<Option<PluginSurfaceFrame>>>>> =
            Rc::new(Cell::new(None));
        let frame_slot_init = Rc::clone(&frame_slot);

        let mut host = ReactiveSurface::new(SurfaceId::from_raw_or_null(1), move || {
            let sig = LocalSignal::new_in_scope(ScopeId::ROOT, Some(frame0));
            frame_slot_init.set(Some(sig));
            PluginSurfaceView::new("gestures-host", sig, move |ev| {
                *ev_sink.borrow_mut() = Some(ev);
            })
        });
        host.reconcile(FrameId(1));

        let initial_texts = collect_texts(host.store());
        assert!(initial_texts.iter().any(|t| t.contains("swipe-card")));
        assert!(initial_texts.iter().any(|t| t.contains("active-drag")));
        assert!(initial_texts.iter().any(|t| t.contains("failed-tap")));

        // Click "Active Only" filter chip.
        let active_btn = host
            .store()
            .live_nodes()
            .find(|&id| {
                host.store()
                    .try_row::<DebugId>(id)
                    .is_some_and(|d| d.test_id() == "gestures-filter-active")
            })
            .expect("gestures-filter-active");
        let mut batch = EventBatchBuf::new();
        batch.push_press(SurfaceId::from_raw_or_null(1), active_btn, TimestampUs(1), 5.0, 5.0);
        host.dispatch_events(batch.as_validated());

        let ev = pending_ev.borrow_mut().take().expect("forwarded active toggle");
        let delta = plugin.dispatch_ui_event(&ev, &pctx).expect("delta");
        host.run_in_runtime(|| frame_slot.get().unwrap().set(Some(delta)));
        host.reconcile(FrameId(2));

        let filtered_texts = collect_texts(host.store());
        assert!(filtered_texts.iter().any(|t| t.contains("active-drag")));
        assert!(!filtered_texts.iter().any(|t| t.contains("failed-tap")));

        // Click "Clear Log" button.
        let clear_btn = host
            .store()
            .live_nodes()
            .find(|&id| {
                host.store()
                    .try_row::<DebugId>(id)
                    .is_some_and(|d| d.test_id() == "gestures-clear-log")
            })
            .expect("gestures-clear-log");
        let mut batch2 = EventBatchBuf::new();
        batch2.push_press(SurfaceId::from_raw_or_null(1), clear_btn, TimestampUs(2), 5.0, 5.0);
        host.dispatch_events(batch2.as_validated());

        let ev2 = pending_ev.borrow_mut().take().expect("forwarded clear");
        let delta2 = plugin.dispatch_ui_event(&ev2, &pctx).expect("delta2");
        assert!(rec.is_empty());
        host.run_in_runtime(|| frame_slot.get().unwrap().set(Some(delta2)));
        host.reconcile(FrameId(3));

        let cleared_texts = collect_texts(host.store());
        assert!(cleared_texts
            .iter()
            .any(|t| t.contains("No gesture transitions recorded")));
    }

    #[test]
    fn gestures_recorder_ring_buffer_and_state_conversions() {
        use nativeview_abi::NvGesturePhase;
        use nativeview_engine::ext::gesture::GestureState;

        assert_eq!(GestureLogState::from(GestureState::Undetermined), GestureLogState::Possible);
        assert_eq!(GestureLogState::from(GestureState::Active), GestureLogState::Recognized);
        assert_eq!(GestureLogState::from(NvGesturePhase::Update), GestureLogState::Changed);
        assert!(GestureLogState::Began.is_active());
        assert!(GestureLogState::Changed.is_active());
        assert!(GestureLogState::Recognized.is_active());
        assert!(!GestureLogState::Failed.is_active());

        let rec = GestureDevToolsRecorder::with_capacity(2);
        rec.record(1, "Tap", GestureLogState::Possible, GestureLogState::Began, 1, "", 1);
        rec.record(1, "Tap", GestureLogState::Began, GestureLogState::Recognized, 1, "", 2);
        rec.record(1, "Tap", GestureLogState::Recognized, GestureLogState::Ended, 1, "", 3);
        assert_eq!(rec.len(), 2);
        let entries = rec.entries_filtered(false);
        assert_eq!(entries[0].seq, 2);
        assert_eq!(entries[1].seq, 3);
    }
}
