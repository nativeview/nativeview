//! NativeView `view!` tab surface for `nv.shortcuts`.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::FlexAlign;
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_view::control::{For, Show};
use nativeview_view::devtools::kit::{
    dt_badge, dt_button, dt_chip, dt_empty, dt_kv, dt_scroll_pane, dt_section, dt_toolbar,
    DtPalette,
};
use nativeview_view::devtools::PluginUiContext;
use nativeview_view::{AnyView, IntoAnyView, Node, Text, View};

use super::{
    snapshot_registry, ShortcutBindingInfo, ShortcutConflict, ShortcutRegistryAccess,
    ShortcutScopeInfo, ShortcutStoreNodeInfo, SimulatedKeyResult,
};

fn render_scope_row(
    scope: ShortcutScopeInfo,
    pal: impl Fn() -> DtPalette + Copy + 'static,
) -> impl View {
    let p_now = pal();
    let status_badge = if scope.active {
        dt_badge("ACTIVE", p_now.success, p_now.success_bg)
    } else {
        dt_badge("DISABLED", p_now.text_muted, p_now.bg_subtle)
    };
    let modal_badge = scope
        .blocks_lower_scopes
        .then(|| dt_badge("MODAL BARRIER", p_now.warn, p_now.warn_bg));
    let summary = format!(
        "Scope #{} · priority={} · {} binding(s)",
        scope.id, scope.priority, scope.binding_count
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
        .child(status_badge);
    if let Some(mb) = modal_badge {
        row = row.child(mb);
    }
    row.child(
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

fn render_binding_row(
    b: ShortcutBindingInfo,
    pal: impl Fn() -> DtPalette + Copy + 'static,
) -> impl View {
    let p_now = pal();
    let policy = if b.allow_in_input {
        "allow-in-input"
    } else {
        "block-in-input"
    };
    let detail = format!("id=#{} scope=#{} (p={}) · {policy}", b.id, b.scope_id.0, b.scope_priority);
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
        .child(dt_badge(b.apple_label, p_now.accent_fg, p_now.accent))
        .child(dt_badge(b.standard_label, p_now.tag, p_now.bg_subtle));
    if b.has_conflict {
        row = row.child(dt_badge("CONFLICT", p_now.error, p_now.error_bg));
    }
    row.child(
        Node::new()
            .style(move || {
                let p = pal();
                TypedStyle::new()
                    .flex_grow(1.0)
                    .min_width_px(0.0)
                    .text_color(p.text)
                    .font_size(11.0)
            })
            .child(Text(detail)),
    )
}

fn render_conflict_row(
    c: ShortcutConflict,
    pal: impl Fn() -> DtPalette + Copy + 'static,
) -> impl View {
    let p_now = pal();
    let kind = if c.same_scope { "SAME SCOPE" } else { "SHADOWED" };
    let msg = format!(
        "{} / {} — #{} (scope #{}, p={}) shadows #{} (scope #{}, p={})",
        c.apple_label,
        c.standard_label,
        c.winner_binding_id.0,
        c.winner_scope_id.0,
        c.winner_priority,
        c.shadowed_binding_id.0,
        c.shadowed_scope_id.0,
        c.shadowed_priority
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
        .child(dt_badge(kind, p_now.error, p_now.error_bg))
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
                .child(Text(msg)),
        )
}

fn render_store_node_row(
    node: ShortcutStoreNodeInfo,
    pal: impl Fn() -> DtPalette + Copy + 'static,
) -> impl View {
    let p_now = pal();
    let tag = match &node.test_id {
        Some(tid) => format!("#{} ({tid})", node.node_id.raw()),
        None => format!("#{}", node.node_id.raw()),
    };
    let summary = node
        .rules
        .iter()
        .map(|r| format!("{} / {}", r.apple_label, r.standard_label))
        .collect::<Vec<_>>()
        .join(", ");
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
        .child(dt_badge(tag, p_now.tag, p_now.bg_subtle))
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
                .child(Text(if summary.is_empty() {
                    "(0 rules)".to_owned()
                } else {
                    summary
                })),
        )
}

pub(super) fn build_shortcuts_tab<R: ShortcutRegistryAccess>(
    ctx: PluginUiContext,
    registry: R,
    store_nodes: Rc<RefCell<Vec<ShortcutStoreNodeInfo>>>,
    last_sim: Rc<RefCell<Option<SimulatedKeyResult>>>,
) -> AnyView {
    let pal = move || ctx.palette();
    let ui_rev = LocalSignal::new(0u64);
    let active_only = LocalSignal::new(false);

    let clear_sim = Rc::clone(&last_sim);
    let toolbar = dt_toolbar(
        pal,
        vec![
            dt_chip(
                "shortcuts-filter-all",
                "All Scopes",
                move || !active_only.get(),
                pal,
                move || {
                    active_only.set(false);
                    ui_rev.set(ui_rev.with_untracked(|v| v.wrapping_add(1)));
                },
            ),
            dt_chip(
                "shortcuts-filter-active",
                "Active Only",
                move || active_only.get(),
                pal,
                move || {
                    active_only.set(true);
                    ui_rev.set(ui_rev.with_untracked(|v| v.wrapping_add(1)));
                },
            ),
            dt_button("shortcuts-clear-sim", "Clear Sim", pal, move || {
                *clear_sim.borrow_mut() = None;
                ui_rev.set(ui_rev.with_untracked(|v| v.wrapping_add(1)));
            }),
        ],
    )
    .into_any_view();

    let scopes_show_reg = registry.clone();
    let scopes_for_reg = registry.clone();
    let scopes_section = dt_section(
        "Scopes",
        pal,
        vec![Show::new(
            move || {
                let _ = ctx.refresh_tick.get();
                let _ = ui_rev.get();
                let (scopes, _, _) = scopes_show_reg.with_registry(snapshot_registry);
                scopes
                    .iter()
                    .any(|s| !active_only.get() || s.active)
            },
            move || {
                let r = scopes_for_reg.clone();
                For::new(
                    move || {
                        let _ = ctx.refresh_tick.get();
                        let _ = ui_rev.get();
                        let (scopes, _, _) = r.with_registry(snapshot_registry);
                        scopes
                            .into_iter()
                            .filter(|s| !active_only.get() || s.active)
                            .collect::<Vec<_>>()
                    },
                    |s| s.id,
                    move |item| render_scope_row(item.get(), pal),
                )
            },
        )
        .fallback(move || dt_empty("No shortcut scopes registered.", pal))
        .into_any_view()],
    )
    .into_any_view();

    let bind_show_reg = registry.clone();
    let bind_for_reg = registry.clone();
    let bindings_section = dt_section(
        "Registered Shortcuts",
        pal,
        vec![Show::new(
            move || {
                let _ = ctx.refresh_tick.get();
                let _ = ui_rev.get();
                let (_, bindings, _) = bind_show_reg.with_registry(snapshot_registry);
                bindings
                    .iter()
                    .any(|b| !active_only.get() || b.scope_active)
            },
            move || {
                let r = bind_for_reg.clone();
                For::new(
                    move || {
                        let _ = ctx.refresh_tick.get();
                        let _ = ui_rev.get();
                        let (_, bindings, _) = r.with_registry(snapshot_registry);
                        bindings
                            .into_iter()
                            .filter(|b| !active_only.get() || b.scope_active)
                            .collect::<Vec<_>>()
                    },
                    |b| b.id,
                    move |item| render_binding_row(item.get(), pal),
                )
            },
        )
        .fallback(move || dt_empty("No shortcuts registered.", pal))
        .into_any_view()],
    )
    .into_any_view();

    let conf_show_reg = registry.clone();
    let conf_for_reg = registry;
    let conflicts_section = dt_section(
        "Conflict Detector",
        pal,
        vec![Show::new(
            move || {
                let _ = ctx.refresh_tick.get();
                let _ = ui_rev.get();
                let (_, _, conflicts) = conf_show_reg.with_registry(snapshot_registry);
                !conflicts.is_empty()
            },
            move || {
                let r = conf_for_reg.clone();
                For::new(
                    move || {
                        let _ = ctx.refresh_tick.get();
                        let _ = ui_rev.get();
                        let (_, _, conflicts) = r.with_registry(snapshot_registry);
                        conflicts
                    },
                    |c| (c.winner_binding_id.0, c.shadowed_binding_id.0),
                    move |item| render_conflict_row(item.get(), pal),
                )
            },
        )
        .fallback(move || dt_empty("No shortcut conflicts detected.", pal))
        .into_any_view()],
    )
    .into_any_view();

    let sn_show = Rc::clone(&store_nodes);
    let sn_for = Rc::clone(&store_nodes);
    let store_section = dt_section(
        "Live Store (nv.shortcuts)",
        pal,
        vec![Show::new(
            move || {
                let _ = ctx.refresh_tick.get();
                !sn_show.borrow().is_empty()
            },
            move || {
                let nodes = Rc::clone(&sn_for);
                For::new(
                    move || {
                        let _ = ctx.refresh_tick.get();
                        nodes.borrow().clone()
                    },
                    |n| n.node_id.raw(),
                    move |item| render_store_node_row(item.get(), pal),
                )
            },
        )
        .fallback(move || dt_empty("No nv.shortcuts table nodes in live scene.", pal))
        .into_any_view()],
    )
    .into_any_view();

    let sim_text = move || {
        let _ = ctx.refresh_tick.get();
        let _ = ui_rev.get();
        match last_sim.borrow().as_ref() {
            None => "Run `simulate_key` action to test shortcut resolution.".to_owned(),
            Some(res) => match res.matched_id {
                Some(id) => format!(
                    "{} ({}) -> matched #{} ({} / {}) preventDefault={}",
                    res.query,
                    res.platform,
                    id.0,
                    res.apple_label.as_deref().unwrap_or(""),
                    res.standard_label.as_deref().unwrap_or(""),
                    res.prevent_default
                ),
                None => format!(
                    "{} ({}) -> no match (preventDefault={})",
                    res.query, res.platform, res.prevent_default
                ),
            },
        }
    };
    let sim_section = dt_section(
        "Key Simulator",
        pal,
        vec![
            Node::new()
                .test_id("shortcuts-sim-result")
                .style(move || {
                    let p = pal();
                    TypedStyle::new().text_color(p.text).font_size(11.0)
                })
                .child(Text(sim_text))
                .into_any_view(),
            dt_kv("Action", "simulate_key(key, code?, primary?, shift?, alt?, in_text_input?)", pal),
        ],
    )
    .into_any_view();

    dt_scroll_pane(
        pal,
        vec![
            toolbar,
            scopes_section,
            bindings_section,
            conflicts_section,
            store_section,
            sim_section,
        ],
    )
    .into_any_view()
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    use std::sync::{Arc, Mutex};

    use nativeview_abi::{EventBatchBuf, FrameId, NodeId, SurfaceId, TimestampUs};
    use nativeview_engine::devtools::{
        DevToolsPlugin, PluginInspectContext, PluginSurfaceFrame, PluginUiEvent, PluginValue,
    };
    use nativeview_engine::Viewport;
    use nativeview_reactive::{LocalSignal, ScopeId};
    use nativeview_store::{ChangeSet, NodeStore};
    use nativeview_tables::tables::{DebugId, TextContent};
    use nativeview_view::devtools::PluginSurfaceView;
    use nativeview_view::ReactiveSurface;

    use super::super::*;
    use crate::{
        ModFlags, NamedShortcutKey, PhysicalKeyCode, ShortcutBindings, ShortcutRegistry,
        ShortcutSpec, Shortcuts,
    };

    fn collect_texts(store: &NodeStore) -> Vec<String> {
        store
            .live_nodes()
            .filter_map(|id| store.try_row::<TextContent>(id).map(|t| t.text().to_owned()))
            .collect()
    }

    #[test]
    fn conflict_detector_flags_overlapping_and_respects_modal_barrier() {
        let mut reg = ShortcutRegistry::new();
        let global = reg.push_scope(0, true, false);
        let panel = reg.push_scope(5, true, false);
        let disabled = reg.push_scope(8, false, false);

        let cmd_k = ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyK)
            .allow_in_text_input();
        let b1 = reg.register(global, cmd_k);
        let b2 = reg.register(panel, cmd_k);
        // Inactive scope should not trigger a conflict.
        let _b3 = reg.register(disabled, cmd_k);

        let conflicts = detect_shortcut_conflicts(&reg);
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0].winner_binding_id, b2);
        assert_eq!(conflicts[0].shadowed_binding_id, b1);
        assert_eq!(conflicts[0].apple_label, "⌘K");
        assert_eq!(conflicts[0].standard_label, "Ctrl+K");
        assert!(!conflicts[0].same_scope);

        // Adding a modal barrier between panel and global isolates global from panel.
        let _ = reg.update_scope(panel, 5, true, true);
        let conflicts_after_barrier = detect_shortcut_conflicts(&reg);
        assert!(conflicts_after_barrier.is_empty());

        // Duplicate binding within the exact same active scope is flagged with same_scope=true.
        let b4 = reg.register(panel, cmd_k);
        let same_scope_conflicts = detect_shortcut_conflicts(&reg);
        assert_eq!(same_scope_conflicts.len(), 1);
        assert!(same_scope_conflicts[0].same_scope);
        assert_eq!(same_scope_conflicts[0].winner_binding_id, b4);
        assert_eq!(same_scope_conflicts[0].shadowed_binding_id, b2);
    }

    #[test]
    fn shortcuts_plugin_headless_simulate_and_store_inspection() {
        let reg = Arc::new(Mutex::new(ShortcutRegistry::new()));
        let cmd_k = ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyK)
            .allow_in_text_input();
        let esc = ShortcutSpec::named(ModFlags::EMPTY, NamedShortcutKey::Escape);
        let (k_id, dup_id) = {
            let mut g = reg.lock().unwrap();
            let s1 = g.push_scope(0, true, false);
            let s2 = g.push_scope(10, true, false);
            let id1 = g.register(s1, cmd_k);
            let id2 = g.register(s2, cmd_k);
            let _ = g.register(s1, esc);
            (id1, id2)
        };

        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let root_node = tx.create();
        tx.set_children(NodeId::ROOT, &[root_node]);
        tx.edit::<DebugId>(root_node).test_id("shortcut-provider");
        tx.set_resource(
            root_node,
            Shortcuts::BINDINGS,
            Some(&ShortcutBindings::new(vec![cmd_k.pack(), esc.pack()])),
        );
        tx.commit_into(&mut ChangeSet::default());

        let mut plugin = shortcuts_devtools_plugin(Arc::clone(&reg));
        let meta = plugin.meta();
        assert_eq!(meta.id, "nv.shortcuts");
        assert_eq!(meta.title, "Shortcuts");
        assert_eq!(meta.category, "input");
        assert!(meta.has_ui);
        assert_eq!(meta.actions.len(), 3);

        let pctx = PluginInspectContext {
            store: &store,
            viewport: Viewport::default(),
            selected_node: None,
            dark_mode: true,
        };

        let conf = plugin.invoke("detect_conflicts", &[], &pctx).expect("detect_conflicts");
        assert_eq!(conf.get("count").and_then(PluginValue::as_i64), Some(1));

        let sim = plugin
            .invoke(
                "simulate_key",
                &[
                    ("key".into(), PluginValue::str("k")),
                    ("code".into(), PluginValue::str("KeyK")),
                    ("primary".into(), PluginValue::Bool(true)),
                    ("in_text_input".into(), PluginValue::Bool(true)),
                ],
                &pctx,
            )
            .expect("simulate_key");
        assert_eq!(sim.get("matched").and_then(PluginValue::as_bool), Some(true));
        assert_eq!(
            sim.get("shortcut_id").and_then(PluginValue::as_i64),
            Some(i64::from(dup_id.0))
        );
        assert_eq!(sim.get("apple_label").and_then(PluginValue::as_str), Some("⌘K"));
        assert_eq!(
            sim.get("standard_label").and_then(PluginValue::as_str),
            Some("Ctrl+K")
        );
        assert_ne!(k_id, dup_id);

        let snap = plugin.snapshot(&pctx);
        assert_eq!(snap.get("conflict_count").and_then(PluginValue::as_i64), Some(1));
        let PluginValue::List(store_nodes) = snap.get("store_nodes").unwrap() else {
            panic!("expected store_nodes list");
        };
        assert_eq!(store_nodes.len(), 1);
    }

    #[test]
    fn shortcuts_plugin_ui_roundtrip_rc_refcell_and_buttons() {
        let reg = Rc::new(RefCell::new(ShortcutRegistry::new()));
        {
            let mut g = reg.borrow_mut();
            let active_scope = g.push_scope(10, true, false);
            let inactive_scope = g.push_scope(0, false, false);
            g.register(
                active_scope,
                ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyK),
            );
            g.register(
                inactive_scope,
                ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyS),
            );
        }

        let mut plugin = shortcuts_devtools_plugin(Rc::clone(&reg));
        let store = NodeStore::new();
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
            PluginSurfaceView::new("shortcuts-host", sig, move |ev| {
                *ev_sink.borrow_mut() = Some(ev);
            })
        });
        host.reconcile(FrameId(1));

        let texts = collect_texts(host.store());
        assert!(texts.iter().any(|t| t == "⌘K"));
        assert!(texts.iter().any(|t| t == "Ctrl+K"));
        assert!(texts.iter().any(|t| t == "⌘S"));

        // Click "Active Only" filter chip via mirrored PluginSurfaceView.
        let active_btn = host
            .store()
            .live_nodes()
            .find(|&id| {
                host.store()
                    .try_row::<DebugId>(id)
                    .is_some_and(|d| d.test_id() == "shortcuts-filter-active")
            })
            .expect("shortcuts-filter-active");
        let mut batch = EventBatchBuf::new();
        batch.push_press(SurfaceId::from_raw_or_null(1), active_btn, TimestampUs(1), 5.0, 5.0);
        host.dispatch_events(batch.as_validated());

        let ev = pending_ev.borrow_mut().take().expect("forwarded active filter");
        let delta = plugin.dispatch_ui_event(&ev, &pctx).expect("delta");
        host.run_in_runtime(|| frame_slot.get().unwrap().set(Some(delta)));
        host.reconcile(FrameId(2));

        let texts2 = collect_texts(host.store());
        assert!(texts2.iter().any(|t| t == "⌘K"));
        assert!(!texts2.iter().any(|t| t == "⌘S"));
    }
}
