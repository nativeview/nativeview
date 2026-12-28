//! NativeView `view!` tab surface for `nv.tv` (D-Pad simulator, focusable summary, history log).

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use nativeview_abi::{ColorRgba, FlexAlign};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_view::control::{For, Show};
use nativeview_view::devtools::PluginUiContext;
use nativeview_view::devtools::kit::{
    DtPalette, dt_badge, dt_button, dt_empty, dt_kv, dt_scroll_pane, dt_section, dt_toolbar,
};
use nativeview_view::{AnyView, IntoAnyView, Node, Text, View};

use super::{
    TvDevToolsRecorder, TvDpadAction, TvFocusLogEntry, TvFocusableNodeInfo, TvStoreFocusSummary,
};

fn action_colors(action: TvDpadAction, p: DtPalette) -> (ColorRgba, ColorRgba) {
    match action {
        TvDpadAction::Up | TvDpadAction::Down | TvDpadAction::Left | TvDpadAction::Right => {
            (p.accent_fg, p.accent)
        }
        TvDpadAction::Select => (p.success, p.success_bg),
        TvDpadAction::Back => (p.warn, p.warn_bg),
    }
}

fn fmt_opt_node(id: Option<u32>) -> String {
    match id {
        Some(n) => format!("#{n}"),
        None => "none".to_owned(),
    }
}

fn render_focusable_row(
    node: TvFocusableNodeInfo,
    focused: Option<u32>,
    pal: impl Fn() -> DtPalette + Copy + 'static,
) -> impl View {
    let p_now = pal();
    let is_focused = focused == Some(node.node_id.raw());
    let label = match &node.test_id {
        Some(tid) => format!("#{} ({tid})", node.node_id.raw()),
        None => format!("#{}", node.node_id.raw()),
    };
    let mut details = Vec::new();
    if let Some(ref role) = node.role {
        details.push(format!("role={role}"));
    }
    if let Some(ti) = node.tab_index {
        details.push(format!("tabIndex={ti}"));
    }
    if node.captures_text_keys {
        details.push("text-input".to_owned());
    }
    let detail_str = details.join(" · ");

    let mut row = Node::new()
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .gap(6.0)
                .padding_xy(6.0, 4.0)
                .border_radius(4.0)
                .bg(if is_focused {
                    p.bg_selected
                } else {
                    p.bg_elevated
                })
        })
        .child(dt_badge(label, p_now.tag, p_now.bg_subtle));

    if is_focused {
        row = row.child(dt_badge("FOCUSED", p_now.success, p_now.success_bg));
    }
    if node.roving_focus_group {
        row = row.child(dt_badge("FOCUS GUIDE", p_now.accent_fg, p_now.accent));
    }
    if node.autofocus {
        row = row.child(dt_badge("AUTOFOCUS", p_now.tag, p_now.bg_subtle));
    }
    if node.disabled {
        row = row.child(dt_badge("DISABLED", p_now.error, p_now.error_bg));
    }
    row.child(
        Node::new()
            .style(move || {
                let p = pal();
                TypedStyle::new()
                    .flex_grow(1.0)
                    .min_width_px(0.0)
                    .text_color(p.text_muted)
                    .font_size(10.0)
            })
            .child(Text(detail_str)),
    )
}

fn render_history_row(
    entry: TvFocusLogEntry,
    pal: impl Fn() -> DtPalette + Copy + 'static,
) -> impl View {
    let p_now = pal();
    let (fg, bg) = action_colors(entry.action, p_now);
    let transition = format!(
        "{} -> {}",
        fmt_opt_node(entry.from_node),
        fmt_opt_node(entry.to_node)
    );
    let mut row = Node::new()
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
        .child(dt_badge(entry.action.as_str(), fg, bg))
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
                .child(Text(transition)),
        );
    if entry.wrapped {
        row = row.child(dt_badge("WRAPPED", p_now.warn, p_now.warn_bg));
    }
    if entry.trapped {
        row = row.child(dt_badge("TRAPPED", p_now.error, p_now.error_bg));
    }
    row
}

pub(super) fn build_tv_tab(
    ctx: PluginUiContext,
    recorder: Arc<TvDevToolsRecorder>,
    store_summary: Rc<RefCell<TvStoreFocusSummary>>,
) -> AnyView {
    let pal = move || ctx.palette();
    let ui_rev = LocalSignal::new(0u64);

    let make_dpad_btn = |test_id: &'static str, label: &'static str, action: TvDpadAction| {
        let rec = Arc::clone(&recorder);
        let summary = Rc::clone(&store_summary);
        dt_button(test_id, label, pal, move || {
            let nodes = summary.borrow().nodes.clone();
            let _ = rec.dispatch_dpad(action, &nodes);
            ui_rev.set(ui_rev.with_untracked(|v| v.wrapping_add(1)));
        })
    };

    let clear_rec = Arc::clone(&recorder);
    let dpad_toolbar = dt_toolbar(
        pal,
        vec![
            make_dpad_btn("tv-dpad-up", "Up", TvDpadAction::Up),
            make_dpad_btn("tv-dpad-down", "Down", TvDpadAction::Down),
            make_dpad_btn("tv-dpad-left", "Left", TvDpadAction::Left),
            make_dpad_btn("tv-dpad-right", "Right", TvDpadAction::Right),
            make_dpad_btn("tv-dpad-select", "Select", TvDpadAction::Select),
            make_dpad_btn("tv-dpad-back", "Back", TvDpadAction::Back),
            dt_button("tv-clear-log", "Clear Log", pal, move || {
                clear_rec.clear();
                ui_rev.set(ui_rev.with_untracked(|v| v.wrapping_add(1)));
            }),
        ],
    )
    .into_any_view();

    let sum_rec = Arc::clone(&recorder);
    let sum_store = Rc::clone(&store_summary);
    let summary_text = move || {
        let _ = ctx.refresh_tick.get();
        let _ = ui_rev.get();
        let s = sum_store.borrow();
        format!(
            "Focused: {}  Focusables: {}  Focus Guides: {}  Modal Traps: {}",
            fmt_opt_node(sum_rec.current_focus()),
            s.focusable_count,
            s.focus_guide_count,
            s.modal_trap_nodes.len()
        )
    };
    let overview_section = dt_section(
        "Spatial Focus Overview",
        pal,
        vec![
            Node::new()
                .test_id("tv-focus-overview")
                .style(move || {
                    let p = pal();
                    TypedStyle::new().text_color(p.text).font_size(11.0)
                })
                .child(Text(summary_text))
                .into_any_view(),
            dt_kv("Actions", "send_dpad(direction), clear_log()", pal),
        ],
    )
    .into_any_view();

    let nodes_show = Rc::clone(&store_summary);
    let nodes_for = Rc::clone(&store_summary);
    let nodes_rec = Arc::clone(&recorder);
    let focusables_section = dt_section(
        "Focusable & Focus-Guide Nodes",
        pal,
        vec![Show::new(
            move || {
                let _ = ctx.refresh_tick.get();
                !nodes_show.borrow().nodes.is_empty()
            },
            move || {
                let ns = Rc::clone(&nodes_for);
                let r = Arc::clone(&nodes_rec);
                For::new(
                    move || {
                        let _ = ctx.refresh_tick.get();
                        let _ = ui_rev.get();
                        let focused = r.current_focus();
                        ns.borrow()
                            .nodes
                            .iter()
                            .cloned()
                            .map(|n| (n, focused))
                            .collect::<Vec<_>>()
                    },
                    |(n, _)| n.node_id,
                    move |item| {
                        let (node, focused) = item.get();
                        render_focusable_row(node, focused, pal)
                    },
                )
            },
        )
        .fallback(move || dt_empty("No focusable or focus-guide nodes in the live scene.", pal))
        .into_any_view()],
    )
    .into_any_view();

    let hist_show = Arc::clone(&recorder);
    let hist_for = Arc::clone(&recorder);
    let history_section = dt_section(
        "Focus History Log",
        pal,
        vec![Show::new(
            move || {
                let _ = ctx.refresh_tick.get();
                let _ = ui_rev.get();
                !hist_show.is_empty()
            },
            move || {
                let r = Arc::clone(&hist_for);
                For::new(
                    move || {
                        let _ = ctx.refresh_tick.get();
                        let _ = ui_rev.get();
                        r.entries()
                    },
                    |e| e.seq,
                    move |item| render_history_row(item.get(), pal),
                )
            },
        )
        .fallback(move || dt_empty("No D-Pad or focus transitions recorded.", pal))
        .into_any_view()],
    )
    .into_any_view();

    dt_scroll_pane(
        pal,
        vec![
            dpad_toolbar,
            overview_section,
            focusables_section,
            history_section,
        ],
    )
    .into_any_view()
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
    use nativeview_tables::tables::{
        DebugId, Interaction, Overlay, OverlayFlags, OverlayLayer, TextContent,
    };
    use nativeview_view::ReactiveSurface;
    use nativeview_view::devtools::PluginSurfaceView;

    use super::super::*;

    fn collect_texts(store: &NodeStore) -> Vec<String> {
        store
            .live_nodes()
            .filter_map(|id| store.try_row::<TextContent>(id).map(|t| t.text().to_owned()))
            .collect()
    }

    fn build_tv_store() -> (NodeStore, NodeId, NodeId, NodeId) {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let shelf = tx.create();
        let card_a = tx.create();
        let card_b = tx.create();
        let modal = tx.create();
        tx.set_children(NodeId::ROOT, &[shelf, modal]);
        tx.set_children(shelf, &[card_a, card_b]);

        tx.edit::<DebugId>(shelf).test_id("hero-shelf");
        tx.edit::<Interaction>(shelf).roving_focus_group(true);

        tx.edit::<DebugId>(card_a).test_id("tile-1");
        tx.edit::<Interaction>(card_a)
            .focusable(true)
            .autofocus(true);

        tx.edit::<DebugId>(card_b).test_id("tile-2");
        tx.edit::<Interaction>(card_b).focusable(true);

        tx.edit::<Overlay>(modal)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::OPEN);

        tx.commit_into(&mut ChangeSet::default());
        (store, card_a, card_b, shelf)
    }

    #[test]
    fn tv_plugin_headless_snapshot_and_send_dpad() {
        let (store, card_a, card_b, _shelf) = build_tv_store();
        let rec = TvDevToolsRecorder::shared();
        let mut plugin = tv_devtools_plugin(Arc::clone(&rec));

        let meta = plugin.meta();
        assert_eq!(meta.id, "nv.tv");
        assert_eq!(meta.title, "Focus & TV");
        assert_eq!(meta.category, "input");
        assert!(meta.has_ui);
        assert_eq!(meta.actions.len(), 2);

        let pctx = PluginInspectContext {
            store: &store,
            viewport: Viewport::default(),
            selected_node: None,
            dark_mode: true,
        };

        let snap0 = plugin.snapshot(&pctx);
        assert_eq!(snap0.get("focusable_count").and_then(PluginValue::as_i64), Some(2));
        assert_eq!(snap0.get("focus_guide_count").and_then(PluginValue::as_i64), Some(1));
        assert_eq!(snap0.get("modal_trap_count").and_then(PluginValue::as_i64), Some(1));

        // First Right focuses card_a, second Right moves card_a -> card_b.
        let r1 = plugin
            .invoke(
                "send_dpad",
                &[("direction".into(), PluginValue::str("Right"))],
                &pctx,
            )
            .expect("send_dpad Right #1");
        assert_eq!(
            r1.get("to_node").and_then(PluginValue::as_i64),
            Some(i64::from(card_a.raw()))
        );

        let r2 = plugin
            .invoke(
                "send_dpad",
                &[("direction".into(), PluginValue::str("Right"))],
                &pctx,
            )
            .expect("send_dpad Right #2");
        assert_eq!(
            r2.get("from_node").and_then(PluginValue::as_i64),
            Some(i64::from(card_a.raw()))
        );
        assert_eq!(
            r2.get("to_node").and_then(PluginValue::as_i64),
            Some(i64::from(card_b.raw()))
        );

        plugin.invoke("clear_log", &[], &pctx).expect("clear_log");
        assert!(rec.is_empty());
    }

    #[test]
    fn tv_plugin_ui_roundtrip_dpad_buttons_and_clear() {
        let (store, card_a, card_b, _shelf) = build_tv_store();
        let rec = TvDevToolsRecorder::shared();
        let mut plugin = tv_devtools_plugin(Arc::clone(&rec));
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
            PluginSurfaceView::new("tv-host", sig, move |ev| {
                *ev_sink.borrow_mut() = Some(ev);
            })
        });
        host.reconcile(FrameId(1));

        let texts0 = collect_texts(host.store());
        assert!(texts0.iter().any(|t| t.contains("tile-1")));
        assert!(texts0.iter().any(|t| t.contains("tile-2")));
        assert!(texts0.iter().any(|t| t.contains("hero-shelf")));

        // Click "Right" D-Pad button twice via mirrored PluginSurfaceView.
        let click_test_id = |host: &mut ReactiveSurface,
                             plugin: &mut ViewDevToolsPlugin,
                             pending_ev: &Rc<RefCell<Option<PluginUiEvent>>>,
                             frame_slot: &Rc<Cell<Option<LocalSignal<Option<PluginSurfaceFrame>>>>>,
                             tid: &str,
                             frame: u64| {
            let btn = host
                .store()
                .live_nodes()
                .find(|&id| {
                    host.store()
                        .try_row::<DebugId>(id)
                        .is_some_and(|d| d.test_id() == tid)
                })
                .unwrap_or_else(|| panic!("missing mirrored button `{tid}`"));
            let mut batch = EventBatchBuf::new();
            batch.push_press(SurfaceId::from_raw_or_null(1), btn, TimestampUs(frame), 5.0, 5.0);
            host.dispatch_events(batch.as_validated());
            let ev = pending_ev.borrow_mut().take().expect("forwarded event");
            let delta = plugin.dispatch_ui_event(&ev, &pctx).expect("delta");
            host.run_in_runtime(|| frame_slot.get().unwrap().set(Some(delta)));
            host.reconcile(FrameId(frame));
        };

        click_test_id(&mut host, &mut plugin, &pending_ev, &frame_slot, "tv-dpad-right", 2);
        assert_eq!(rec.current_focus(), Some(card_a.raw()));

        click_test_id(&mut host, &mut plugin, &pending_ev, &frame_slot, "tv-dpad-right", 3);
        assert_eq!(rec.current_focus(), Some(card_b.raw()));

        let texts_after = collect_texts(host.store());
        let expected_move = format!("#{} -> #{}", card_a.raw(), card_b.raw());
        assert!(texts_after.iter().any(|t| t == &expected_move));

        click_test_id(&mut host, &mut plugin, &pending_ev, &frame_slot, "tv-clear-log", 4);
        assert!(rec.is_empty());
        let texts_cleared = collect_texts(host.store());
        assert!(texts_cleared
            .iter()
            .any(|t| t.contains("No D-Pad or focus transitions recorded")));
    }

    #[test]
    fn tv_recorder_custom_handler_wrap_and_invalid_direction() {
        let (store, card_a, card_b, _shelf) = build_tv_store();
        let rec = TvDevToolsRecorder::shared();
        let mut plugin = tv_devtools_plugin(Arc::clone(&rec));
        let pctx = PluginInspectContext {
            store: &store,
            viewport: Viewport::default(),
            selected_node: None,
            dark_mode: true,
        };

        // Invalid direction returns error.
        assert!(plugin
            .invoke(
                "send_dpad",
                &[("direction".into(), PluginValue::str("Diagonal"))],
                &pctx,
            )
            .is_err());

        // Right x3 wraps card_b -> card_a; Back clears focus.
        let _ = plugin.invoke("send_dpad", &[("direction".into(), PluginValue::str("Right"))], &pctx).unwrap();
        let _ = plugin.invoke("send_dpad", &[("direction".into(), PluginValue::str("Right"))], &pctx).unwrap();
        let wrapped = plugin
            .invoke("send_dpad", &[("direction".into(), PluginValue::str("Right"))], &pctx)
            .unwrap();
        assert_eq!(wrapped.get("wrapped").and_then(PluginValue::as_bool), Some(true));
        assert_eq!(wrapped.get("to_node").and_then(PluginValue::as_i64), Some(i64::from(card_a.raw())));

        let back = plugin
            .invoke("send_dpad", &[("direction".into(), PluginValue::str("Back"))], &pctx)
            .unwrap();
        assert_eq!(back.get("to_node"), Some(&PluginValue::Null));

        // Custom host D-Pad handler takes precedence and logs trapped flag.
        rec.set_dpad_handler(move |_| TvDpadOutcome {
            from_node: Some(card_a.raw()),
            to_node: Some(card_b.raw()),
            wrapped: false,
            trapped: true,
        });
        let custom = plugin
            .invoke("send_dpad", &[("direction".into(), PluginValue::str("Select"))], &pctx)
            .unwrap();
        assert_eq!(custom.get("trapped").and_then(PluginValue::as_bool), Some(true));
        assert_eq!(rec.current_focus(), Some(card_b.raw()));
    }
}
