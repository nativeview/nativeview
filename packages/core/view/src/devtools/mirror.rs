//! [`PluginSurfaceView`]: mounts an `NV02` [`PluginSurfaceFrame`] stream inside any NativeView
//! parent container via [`SubtreeMirror`] and bubbles user interactions back to the plugin.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{InteractionEvent, NodeId};
use nativeview_engine::devtools::{PluginSurfaceFrame, PluginUiEvent, PluginUiEventKind};
use nativeview_reactive::{LocalSignal, create_effect_with_payload_in_scope, current_scope_id};
use nativeview_store::wire::SubtreeMirror;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{DebugId, Interaction, Overflow};

use crate::context::{ChildTarget, MountCx, with_mount_cx};
use crate::events::EventListener;
use crate::view::View;

type SharedMirrorSlot = Rc<RefCell<Option<(NodeId, Rc<RefCell<SubtreeMirror>>)>>>;

/// Read-only shared handle to a mounted [`PluginSurfaceView`]'s `remote <-> local` [`NodeId`] map.
#[derive(Clone, Default)]
pub struct PluginSurfaceMirrorHandle {
    inner: SharedMirrorSlot,
}

impl PluginSurfaceMirrorHandle {
    /// Creates an unbound handle; pass it to [`PluginSurfaceView::with_mirror_handle`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Maps a remote plugin [`NodeId`] to its mirrored host [`NodeId`] (`NodeId::ROOT` maps to the
    /// mounted preview anchor).
    pub fn remote_to_local(&self, remote: NodeId) -> Option<NodeId> {
        let guard = self.inner.borrow();
        let (anchor, mirror) = guard.as_ref()?;
        if remote == NodeId::ROOT {
            Some(*anchor)
        } else {
            mirror.borrow().remote_to_local(remote)
        }
    }

    /// Maps a mirrored host [`NodeId`] back to its remote plugin [`NodeId`].
    pub fn local_to_remote(&self, local: NodeId) -> Option<NodeId> {
        let guard = self.inner.borrow();
        let (anchor, mirror) = guard.as_ref()?;
        if local == *anchor {
            Some(NodeId::ROOT)
        } else {
            mirror.borrow().local_to_remote(local)
        }
    }
}

/// NativeView [`View`] that mirrors an isolated plugin's `NV02` [`PluginSurfaceFrame`] stream
/// directly into the host `NodeStore` and forwards bubbling input events via `on_event`.
pub struct PluginSurfaceView {
    test_id: String,
    frame: LocalSignal<Option<PluginSurfaceFrame>>,
    on_event: Rc<dyn Fn(PluginUiEvent)>,
    fill_available: bool,
    mirror_handle: Option<PluginSurfaceMirrorHandle>,
}

impl PluginSurfaceView {
    /// Creates a flex-growing plugin tab host bound to reactive `frame` updates.
    pub fn new(
        test_id: impl Into<String>,
        frame: LocalSignal<Option<PluginSurfaceFrame>>,
        on_event: impl Fn(PluginUiEvent) + 'static,
    ) -> Self {
        Self {
            test_id: test_id.into(),
            frame,
            on_event: Rc::new(on_event),
            fill_available: true,
            mirror_handle: None,
        }
    }

    /// Binds a [`PluginSurfaceMirrorHandle`] to inspect this view's `remote <-> local` node mapping.
    pub fn with_mirror_handle(mut self, handle: PluginSurfaceMirrorHandle) -> Self {
        self.mirror_handle = Some(handle);
        self
    }

    /// Configures this surface host as an intrinsic-height inline section (e.g. inside `Elements`).
    pub fn inline_section(mut self) -> Self {
        self.fill_available = false;
        self
    }
}

impl View for PluginSurfaceView {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let scope = current_scope_id();
        let anchor = cx.tx.create();
        cx.node_scopes.insert(anchor, scope);
        if !self.test_id.is_empty() {
            cx.tx.edit::<DebugId>(anchor).test_id(&self.test_id);
        }
        let base_style = if self.fill_available {
            TypedStyle::new()
                .flex_col()
                .flex_grow(1.0)
                .flex_shrink(1.0)
                .flex_basis_px(0.0)
                .min_height_px(0.0)
                .min_width_px(0.0)
                .width_pct(100.0)
                .overflow(Overflow::Hidden)
        } else {
            TypedStyle::new()
                .flex_col()
                .width_pct(100.0)
                .flex_shrink(0.0)
        };
        base_style.apply_to_tx(&mut cx.tx, anchor);
        target.push_node(cx, anchor);

        let mirror: Rc<RefCell<SubtreeMirror>> = Rc::new(RefCell::new(SubtreeMirror::new()));
        if let Some(handle) = self.mirror_handle {
            *handle.inner.borrow_mut() = Some((anchor, Rc::clone(&mirror)));
        }

        // Forward bubbling events from any mirrored child node back to the plugin's ReactiveSurface.
        {
            let m = Rc::clone(&mirror);
            let cb = Rc::clone(&self.on_event);
            let handler: EventListener = Rc::new(move |ev| {
                if let Some(remote) = m.borrow().local_to_remote(ev.target()) {
                    cb(PluginUiEvent {
                        node_id: remote,
                        kind: PluginUiEventKind::Press,
                    });
                }
            });
            cx.events.add_typed_listener::<Interaction>(
                &mut cx.tx,
                anchor,
                InteractionEvent::Press,
                handler,
                scope,
            );
        }
        {
            let m = Rc::clone(&mirror);
            let cb = Rc::clone(&self.on_event);
            let handler: EventListener = Rc::new(move |ev| {
                if let Some(remote) = m.borrow().local_to_remote(ev.target()) {
                    let (x, y) = (ev.event().x(), ev.event().y());
                    cb(PluginUiEvent {
                        node_id: remote,
                        kind: PluginUiEventKind::PointerDown {
                            x,
                            y,
                            button: ev.event().pointer_button(),
                        },
                    });
                }
            });
            cx.events.add_typed_listener::<Interaction>(
                &mut cx.tx,
                anchor,
                InteractionEvent::PointerDown,
                handler,
                scope,
            );
        }
        {
            let m = Rc::clone(&mirror);
            let cb = Rc::clone(&self.on_event);
            let handler: EventListener = Rc::new(move |ev| {
                if let Some(remote) = m.borrow().local_to_remote(ev.target()) {
                    let (x, y) = (ev.event().x(), ev.event().y());
                    cb(PluginUiEvent {
                        node_id: remote,
                        kind: PluginUiEventKind::PointerUp {
                            x,
                            y,
                            button: ev.event().pointer_button(),
                        },
                    });
                }
            });
            cx.events.add_typed_listener::<Interaction>(
                &mut cx.tx,
                anchor,
                InteractionEvent::PointerUp,
                handler,
                scope,
            );
        }
        {
            let m = Rc::clone(&mirror);
            let cb = Rc::clone(&self.on_event);
            let handler: EventListener = Rc::new(move |ev| {
                if let Some(remote) = m.borrow().local_to_remote(ev.target()) {
                    let mut mods = 0u8;
                    if ev.event().shift() {
                        mods |= 1;
                    }
                    if ev.event().ctrl() {
                        mods |= 2;
                    }
                    if ev.event().alt() {
                        mods |= 4;
                    }
                    if ev.event().meta() {
                        mods |= 8;
                    }
                    let key = ev.event().key().to_owned();
                    cb(PluginUiEvent {
                        node_id: remote,
                        kind: PluginUiEventKind::KeyDown {
                            key,
                            modifiers: mods,
                        },
                    });
                }
            });
            cx.events.add_typed_listener::<Interaction>(
                &mut cx.tx,
                anchor,
                InteractionEvent::KeyDown,
                handler,
                scope,
            );
        }
        {
            let m = Rc::clone(&mirror);
            let cb = Rc::clone(&self.on_event);
            let handler: EventListener = Rc::new(move |ev| {
                if let Some(remote) = m.borrow().local_to_remote(ev.target()) {
                    let (dx, dy) = (ev.event().delta_x(), ev.event().delta_y());
                    cb(PluginUiEvent {
                        node_id: remote,
                        kind: PluginUiEventKind::Scroll { dx, dy },
                    });
                }
            });
            cx.events.add_typed_listener::<Interaction>(
                &mut cx.tx,
                anchor,
                InteractionEvent::Wheel,
                handler,
                scope,
            );
        }

        let apply_frame = move |mcx: &mut MountCx<'_>,
                                mirror: &Rc<RefCell<SubtreeMirror>>,
                                maybe_frame: Option<PluginSurfaceFrame>| {
            let mut m = mirror.borrow_mut();
            match maybe_frame {
                None => m.reset(&mut mcx.tx, anchor),
                Some(frame) => {
                    if frame.reset {
                        m.reset(&mut mcx.tx, anchor);
                    }
                    if !frame.nv02_bytes.is_empty() {
                        let _ = m.apply_nv02(&frame.nv02_bytes, &mut mcx.tx, anchor);
                    }
                }
            }
        };

        // Apply initial frame synchronously if already present.
        let initial = self.frame.with_untracked(Clone::clone);
        if initial.is_some() {
            apply_frame(cx, &mirror, initial);
        }

        // Subscribe to subsequent `NV02` frame updates.
        let frame_sig = self.frame;
        let m_eff = Rc::clone(&mirror);
        let skip_first = Rc::new(core::cell::Cell::new(true));
        create_effect_with_payload_in_scope(scope, move |payload| {
            let next = frame_sig.get();
            if skip_first.replace(false) {
                return;
            }
            let _ = with_mount_cx(payload, |mcx| {
                apply_frame(mcx, &m_eff, next.clone());
            });
        });
    }
}

/// Reusable headless harness mounting a [`nativeview_engine::devtools::DevToolsPlugin`] into a
/// [`PluginSurfaceView`] inside an isolated [`crate::ReactiveSurface`] to verify `NV02` streaming
/// and mirrored button interactions.
pub struct PluginTestHost {
    host: crate::ReactiveSurface,
    frame_slot: LocalSignal<Option<PluginSurfaceFrame>>,
    pending_ev: Rc<RefCell<Option<PluginUiEvent>>>,
    frame_seq: u64,
}

impl PluginTestHost {
    /// Mounts `plugin`'s UI surface via `mount_ui`, grafts its Frame-0 `NV02` payload into a
    /// [`PluginSurfaceView`], and reconciles Frame 1.
    pub fn mount(
        plugin: &mut dyn nativeview_engine::devtools::DevToolsPlugin,
        ctx: &nativeview_engine::devtools::PluginInspectContext<'_>,
    ) -> Self {
        let frame0 = plugin.mount_ui(ctx).expect("plugin.mount_ui returned None");
        assert!(frame0.reset && !frame0.nv02_bytes.is_empty());

        let pending_ev: Rc<RefCell<Option<PluginUiEvent>>> = Rc::new(RefCell::new(None));
        let ev_sink = Rc::clone(&pending_ev);
        let slot_cell: Rc<core::cell::Cell<Option<LocalSignal<Option<PluginSurfaceFrame>>>>> =
            Rc::new(core::cell::Cell::new(None));
        let slot_init = Rc::clone(&slot_cell);

        let mut host = crate::ReactiveSurface::new(
            nativeview_abi::SurfaceId::from_raw_or_null(1),
            move || {
                let sig =
                    LocalSignal::new_in_scope(nativeview_reactive::ScopeId::ROOT, Some(frame0));
                slot_init.set(Some(sig));
                PluginSurfaceView::new("plugin-test-host", sig, move |ev| {
                    *ev_sink.borrow_mut() = Some(ev);
                })
            },
        );
        host.reconcile(nativeview_abi::FrameId(1));
        Self {
            host,
            frame_slot: slot_cell.get().expect("frame_slot initialized"),
            pending_ev,
            frame_seq: 1,
        }
    }

    /// Finds the mirrored node with `test_id`, simulates a press, forwards the resulting
    /// [`PluginUiEvent`] to `plugin.dispatch_ui_event`, and applies the incremental `NV02` delta.
    pub fn press(
        &mut self,
        test_id: &str,
        plugin: &mut dyn nativeview_engine::devtools::DevToolsPlugin,
        ctx: &nativeview_engine::devtools::PluginInspectContext<'_>,
    ) {
        let btn = self
            .host
            .store()
            .live_nodes()
            .find(|&n| {
                self.host
                    .store()
                    .try_row::<nativeview_tables::tables::DebugId>(n)
                    .is_some_and(|d| d.test_id() == test_id)
            })
            .expect("mirrored node with requested test_id not found");
        let mut batch = nativeview_abi::EventBatchBuf::new();
        batch.push_press(
            nativeview_abi::SurfaceId::from_raw_or_null(1),
            btn,
            nativeview_abi::TimestampUs(self.frame_seq),
            4.0,
            4.0,
        );
        self.host.dispatch_events(batch.as_validated());
        let ev = self
            .pending_ev
            .borrow_mut()
            .take()
            .expect("expected forwarded PluginUiEvent");
        let delta = plugin
            .dispatch_ui_event(&ev, ctx)
            .expect("plugin.dispatch_ui_event returned None");
        self.frame_seq += 1;
        let seq = self.frame_seq;
        let slot = self.frame_slot;
        self.host.run_in_runtime(move || slot.set(Some(delta)));
        self.host.reconcile(nativeview_abi::FrameId(seq));
    }

    /// Returns `true` if any live mirrored node has exact [`nativeview_tables::tables::TextContent`] `exact`.
    pub fn has_text(&self, exact: &str) -> bool {
        self.host.store().live_nodes().any(|n| {
            self.host
                .store()
                .try_row::<nativeview_tables::tables::TextContent>(n)
                .is_some_and(|t| t.text() == exact)
        })
    }

    /// Returns `true` if any live mirrored node's text contains `needle`.
    pub fn contains_text(&self, needle: &str) -> bool {
        self.host.store().live_nodes().any(|n| {
            self.host
                .store()
                .try_row::<nativeview_tables::tables::TextContent>(n)
                .is_some_and(|t| t.text().contains(needle))
        })
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, TimestampUs};
    use nativeview_engine::Viewport;
    use nativeview_engine::devtools::{DevToolsPlugin, DevToolsPluginMeta, PluginInspectContext};
    use nativeview_reactive::{LocalSignal, ScopeId};
    use nativeview_store::NodeStore;
    use nativeview_tables::tables::TextContent;

    use super::*;
    use crate::devtools::ViewDevToolsPlugin;
    use crate::devtools::kit::{dt_button, dt_scroll_pane, dt_section};
    use crate::{IntoAnyView, ReactiveSurface, Text};

    #[test]
    fn view_plugin_streams_nv02_and_handles_mirrored_button_press() {
        let count_out = Rc::new(Cell::new(0u32));
        let count_cb = Rc::clone(&count_out);
        let mut plugin = ViewDevToolsPlugin::new(
            DevToolsPluginMeta {
                id: "test.counter".into(),
                title: "Counter".into(),
                category: "test".into(),
                has_ui: true,
                has_node_inspector: false,
                actions: vec![],
            },
            move |ctx| {
                let count = LocalSignal::new(0u32);
                let out = Rc::clone(&count_cb);
                let pal = move || ctx.palette();
                dt_scroll_pane(
                    pal,
                    vec![
                        dt_section(
                            "Counter Plugin",
                            pal,
                            vec![
                                Text(move || format!("Count: {}", count.get())).into_any_view(),
                                dt_button("inc-btn", "+1", pal, move || {
                                    let n = count.get() + 1;
                                    count.set(n);
                                    out.set(n);
                                }),
                            ],
                        )
                        .into_any_view(),
                    ],
                )
                .into_any_view()
            },
        );

        let inspected = NodeStore::new();
        let pctx = PluginInspectContext {
            store: &inspected,
            viewport: Viewport::default(),
            selected_node: None,
            dark_mode: true,
        };
        let frame0 = plugin.mount_ui(&pctx).expect("mount_ui");
        assert!(frame0.reset);
        assert!(!frame0.nv02_bytes.is_empty());

        let pending_ev: Rc<RefCell<Option<PluginUiEvent>>> = Rc::new(RefCell::new(None));
        let ev_sink = Rc::clone(&pending_ev);
        let frame_slot: Rc<Cell<Option<LocalSignal<Option<PluginSurfaceFrame>>>>> =
            Rc::new(Cell::new(None));
        let frame_slot_init = Rc::clone(&frame_slot);

        let mirror_handle = PluginSurfaceMirrorHandle::new();
        let mirror_handle_view = mirror_handle.clone();
        let mut host = ReactiveSurface::new(SurfaceId::from_raw_or_null(1), move || {
            let sig = LocalSignal::new_in_scope(ScopeId::ROOT, Some(frame0));
            frame_slot_init.set(Some(sig));
            PluginSurfaceView::new("plugin-host", sig, move |ev| {
                *ev_sink.borrow_mut() = Some(ev);
            })
            .with_mirror_handle(mirror_handle_view)
        });
        host.reconcile(FrameId(1));

        let anchor = mirror_handle
            .remote_to_local(NodeId::ROOT)
            .expect("root maps to anchor");
        assert_eq!(mirror_handle.local_to_remote(anchor), Some(NodeId::ROOT));

        // Verify mirrored text and button exist in host NodeStore.
        let has_zero = host.store().live_nodes().any(|id| {
            host.store()
                .try_row::<TextContent>(id)
                .is_some_and(|t| t.text() == "Count: 0")
        });
        assert!(has_zero, "initial mirrored plugin text must be Count: 0");

        let btn_local = host
            .store()
            .live_nodes()
            .find(|&id| {
                host.store()
                    .try_row::<DebugId>(id)
                    .is_some_and(|d| d.test_id() == "inc-btn")
            })
            .expect("mirrored inc-btn");
        let btn_remote = mirror_handle
            .local_to_remote(btn_local)
            .expect("btn local->remote");
        assert_eq!(mirror_handle.remote_to_local(btn_remote), Some(btn_local));

        // Simulate clicking the mirrored button in the host DevTools surface.
        let mut batch = EventBatchBuf::new();
        batch.push_press(
            SurfaceId::from_raw_or_null(1),
            btn_local,
            TimestampUs(1),
            5.0,
            5.0,
        );
        host.dispatch_events(batch.as_validated());

        let forwarded = pending_ev
            .borrow_mut()
            .take()
            .expect("forwarded PluginUiEvent");
        let delta = plugin
            .dispatch_ui_event(&forwarded, &pctx)
            .expect("delta frame");
        assert!(!delta.reset);
        assert!(!delta.nv02_bytes.is_empty());
        assert_eq!(count_out.get(), 1);

        // Apply the incremental NV02 delta back into the host surface.
        host.run_in_runtime(|| {
            frame_slot.get().unwrap().set(Some(delta));
        });
        host.reconcile(FrameId(2));

        let has_one = host.store().live_nodes().any(|id| {
            host.store()
                .try_row::<TextContent>(id)
                .is_some_and(|t| t.text() == "Count: 1")
        });
        assert!(
            has_one,
            "mirrored plugin text must update to Count: 1 after click"
        );
    }
}
