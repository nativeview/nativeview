//! Layer 1 closed-form morph geometry helpers, 60 Hz animation loop, `SheetPresenter` sync,
//! config synchronization, and bidirectional drag-up / minimize coordination for [`super::Sheet`].

use std::borrow::Cow;

use crate::theme::SpringSpec;
use nativeview_abi::Dimension;
use nativeview_interop::traits::{ContainerSize, HostToolkit, ReducedMotion, use_trait};
use nativeview_primitives::sheet::{
    SheetDetent, SheetDockRect, SheetEdge, SheetGeometryStyle, SheetMorphFrame,
    SheetPresenterContext, SheetSide, SheetSnapOutcome, SheetState, SheetToken,
};
use nativeview_reactive::{
    Callback, CopyProp, LocalSignal, StoredValue, Task, create_effect, on_cleanup, untrack,
};
use nativeview_style::TypedStyle;
use nativeview_tables::shape::{CornerKind, CornerSpec};
use nativeview_tables::tables::{
    HeroTransitionMode, Overflow, PointerEvents, SharedTransition, SharedTransitionRole, Visibility,
};
use nativeview_tables::{LayoutDirection, PositionMode};
use nativeview_view::{AriaProps, ChildrenFn, Modifier, Node, Prop, table_effect};

use super::super::floating::resolve_floating_geometry;
use super::super::parts::{live_viewport_extent, resolve_detents, resolve_layout_dir};
use super::{DockDragEvent, SheetDockHandle};
use crate::components::pan::PanPhase;

/// Writes `SharedTransition { tag, mode: Native, role: SheetDestination }` onto the sheet root
/// while native iOS modal bottom docked-sheet presentation is active, detaching it otherwise
/// (including when `modal` is `false` or toggles while open).
pub(in super::super) fn sheet_destination_mod(
    dock: Option<SheetDockHandle>,
    edge_copy: CopyProp<SheetEdge>,
    modal_copy: CopyProp<bool>,
    mode_copy: CopyProp<HeroTransitionMode>,
) -> impl Modifier {
    let prop = Prop::Derived(Box::new(move || {
        if !modal_copy.get() || edge_copy.get() != SheetEdge::Bottom {
            return None;
        }
        let m = mode_copy.get();
        dock.and_then(|d| {
            if d.uses_native_transition(m) {
                let tag = d.tag();
                (!tag.is_empty()).then_some((tag, m))
            } else {
                None
            }
        })
    }));
    table_effect(
        prop,
        |tx, node, val: &Option<(Cow<'static, str>, HeroTransitionMode)>| {
            if let Some((tag, mode)) = val {
                tx.edit::<SharedTransition>(node)
                    .tag(tag.as_ref())
                    .mode(*mode)
                    .role(SharedTransitionRole::SheetDestination);
            } else if tx.store().has::<SharedTransition>(node) {
                tx.detach::<SharedTransition>(node);
            }
        },
    )
}

/// Cache key invalidating `settled_open_rect` across viewport resize, orientation change, edge,
/// layout-direction, or floating inset changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in super::super) struct SettledOpenKey {
    pub(in super::super) vp_w_q: i32,
    pub(in super::super) vp_h_q: i32,
    pub(in super::super) edge: SheetEdge,
    pub(in super::super) dir: LayoutDirection,
    pub(in super::super) floating_inset_q: i32,
}

impl SettledOpenKey {
    #[inline]
    pub(in super::super) fn from_env(
        cs: ContainerSize,
        edge: SheetEdge,
        dir: LayoutDirection,
        geom: SheetGeometryStyle,
    ) -> Self {
        let w = if cs.width.is_finite() && cs.width > 1.0 {
            cs.width.round() as i32
        } else {
            0
        };
        let h = if cs.height.is_finite() && cs.height > 1.0 {
            cs.height.round() as i32
        } else {
            0
        };
        let fi = if geom.is_floating() {
            geom.edge_inset_px().round() as i32
        } else {
            -1
        };
        Self {
            vp_w_q: w,
            vp_h_q: h,
            edge,
            dir,
            floating_inset_q: fi,
        }
    }
}

/// Measured open-sheet rect tagged with the viewport/edge/direction under which it was measured.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in super::super) struct KeyedSettledRect {
    pub(in super::super) key: SettledOpenKey,
    pub(in super::super) rect: SheetDockRect,
}

/// Resolved Layer 1 morph frame plus corner curvature kinds and exact surface viewport extents
/// used to anchor edge-relative CSS insets without embedded-shell viewport offset drift.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in super::super) struct ResolvedSheetMorph {
    pub(in super::super) frame: SheetMorphFrame,
    pub(in super::super) corner_kinds: [CornerKind; 4],
    pub(in super::super) vp_w: f32,
    pub(in super::super) vp_h: f32,
}

/// Evaluates the active Layer 1 [`ResolvedSheetMorph`] for `state` when morphing to/from `dock`.
#[allow(clippy::too_many_arguments)]
pub(in super::super) fn eval_sheet_morph(
    state: LocalSignal<SheetState>,
    dock: Option<SheetDockHandle>,
    native_docked: bool,
    edge: SheetEdge,
    dir: LayoutDirection,
    geom: SheetGeometryStyle,
    inner_radius: f32,
    open_corners: [CornerSpec; 4],
    settled_open: Option<KeyedSettledRect>,
) -> Option<ResolvedSheetMorph> {
    if native_docked {
        return None;
    }
    let d = dock?;
    let dock_rect = d.rect()?;
    let cs = use_trait::<ContainerSize>();
    if !(cs.width.is_finite() && cs.width > 1.0 && cs.height.is_finite() && cs.height > 1.0) {
        return None;
    }
    let cur_key = SettledOpenKey::from_env(cs, edge, dir, geom);
    let (base_w, base_h) = (cs.width, cs.height);
    let side = edge.resolve(dir);
    let corner_kinds = [
        open_corners[0].kind,
        open_corners[1].kind,
        open_corners[2].kind,
        open_corners[3].kind,
    ];
    state.with(|s| {
        let vp_w = base_w.max(dock_rect.x + dock_rect.width);
        let vp_h = base_h.max(dock_rect.y + dock_rect.height);
        let open_rect = if let Some(entry) = settled_open
            && entry.key == cur_key
            && entry.rect.is_valid()
        {
            let mut measured = entry.rect;
            measured.corner_radius = inner_radius;
            measured
        } else {
            let cap = if edge.is_vertical() {
                vp_h * 0.92
            } else {
                vp_w * 0.88
            };
            SheetDockRect::for_open_floating_edge(
                side,
                vp_w,
                vp_h,
                s.extent_px().min(cap),
                geom.edge_inset_px(),
                inner_radius,
            )
        };
        let open_min = open_rect.width.min(open_rect.height).max(0.0);
        let open_radii = [
            open_corners[0].radius.resolve(open_min).max(0.0),
            open_corners[1].radius.resolve(open_min).max(0.0),
            open_corners[2].radius.resolve(open_min).max(0.0),
            open_corners[3].radius.resolve(open_min).max(0.0),
        ];
        let eff_w = vp_w.max(open_rect.x + open_rect.width);
        let eff_h = vp_h.max(open_rect.y + open_rect.height);
        let frame = s.morph_frame_with_open_radii(dir, open_rect, dock_rect, open_radii)?;
        Some(ResolvedSheetMorph {
            frame,
            corner_kinds,
            vp_w: eff_w,
            vp_h: eff_h,
        })
    })
}

/// Applies interpolated morph bounds, `overflow: hidden`, and 4 per-corner radii/curvature specs.
/// Anchors `Bottom` / `Right` sheets to their bottom / right viewport edges so embedded web shells
/// with top/left chrome bars stay pixel-flush throughout flight.
pub(in super::super) fn apply_morph_style(
    base: TypedStyle,
    side: SheetSide,
    resolved: ResolvedSheetMorph,
) -> TypedStyle {
    let frame = resolved.frame;
    let r = frame.corner_radii;
    let k = resolved.corner_kinds;
    let s = base
        .position(PositionMode::Fixed)
        .width_px(frame.width)
        .height_px(frame.height)
        .max_width_pct(100.0)
        .max_height_pct(100.0)
        .overflow(Overflow::Hidden)
        .corners(
            CornerSpec::new(r[0], k[0]),
            CornerSpec::new(r[1], k[1]),
            CornerSpec::new(r[2], k[2]),
            CornerSpec::new(r[3], k[3]),
        );
    match side {
        SheetSide::Bottom => s
            .inset_left_px(frame.x)
            .inset_right(Dimension::Auto)
            .inset_top(Dimension::Auto)
            .inset_bottom_px((resolved.vp_h - (frame.y + frame.height)).max(0.0)),
        SheetSide::Right => s
            .inset_top_px(frame.y)
            .inset_bottom(Dimension::Auto)
            .inset_left(Dimension::Auto)
            .inset_right_px((resolved.vp_w - (frame.x + frame.width)).max(0.0)),
        SheetSide::Top | SheetSide::Left => s
            .inset_left_px(frame.x)
            .inset_top_px(frame.y)
            .inset_right(Dimension::Auto)
            .inset_bottom(Dimension::Auto),
    }
}

/// Builds the cross-fading docked-preview overlay layer rendered inside the morphing sheet shell.
pub(in super::super) fn build_dock_preview_layer(
    dock_preview: Option<ChildrenFn>,
    opacity: impl Fn() -> f32 + Copy + 'static,
) -> Option<Node> {
    let preview_fn = dock_preview?;
    let style_fn = move || {
        let op = opacity();
        let mut s = TypedStyle::new()
            .position(PositionMode::Absolute)
            .inset_top_px(0.0)
            .inset_right_px(0.0)
            .inset_bottom_px(0.0)
            .inset_left_px(0.0)
            .pointer_events(PointerEvents::None)
            .opacity(op);
        if op <= 0.001 {
            s = s.visibility(Visibility::Hidden);
        }
        s
    };
    Some(
        Node::new()
            .data_slot("sheet-dock-preview")
            .aria(AriaProps::new().hidden(true))
            .style(style_fn)
            .child(preview_fn.call()),
    )
}

/// Spawns (if not already running) the 60 Hz closed-form spring loop for `state`.
pub(in super::super) fn spawn_sheet_anim_loop(
    state: LocalSignal<SheetState>,
    anim_task: StoredValue<Option<Task>>,
    sync_presenter: impl Fn() + Copy + 'static,
) {
    if untrack(|| use_trait::<HostToolkit>() == HostToolkit::Headless) {
        return;
    }
    if anim_task.try_with(|t| t.is_some()).unwrap_or(false) {
        return;
    }
    let task = nativeview_reactive::spawn(async move {
        let mut last_ms = crate::parts::now_ms();
        loop {
            crate::parts::sleep_ms(16).await;
            let now = crate::parts::now_ms();
            let dt_s = ((now - last_ms) / 1000.0).clamp(0.001, 0.1) as f32;
            last_ms = now;
            let mut more = false;
            if state.try_write(|s| more = s.step(dt_s)).is_err() {
                break;
            }
            sync_presenter();
            if !more {
                break;
            }
        }
        let _ = anim_task.try_write(|slot| slot.take());
    });
    let _ = anim_task.try_write(|slot| *slot = task);
}

/// Synchronizes `dock` source visibility, optional `SheetPresenter` card transform, and `on_progress`.
#[allow(clippy::too_many_arguments)]
pub(in super::super) fn sync_sheet_presenter(
    state: LocalSignal<SheetState>,
    dock: Option<SheetDockHandle>,
    native_dk: bool,
    presenter: Option<SheetPresenterContext>,
    presenter_token: StoredValue<Option<SheetToken>>,
    side: nativeview_tables::tables::Side,
    eff: Option<nativeview_primitives::sheet::PresenterEffectConfig>,
    on_progress: Option<Callback<f32>>,
) {
    let (prog, mounted) = state.with_untracked(|s| (s.progress(), s.is_mounted()));
    if let Some(dk) = dock {
        dk.set_source_hidden(!native_dk && mounted);
    }
    if let Some(p) = presenter {
        if mounted && !native_dk {
            if let Some(tok) = presenter_token.get() {
                p.update(tok, side, prog, eff);
            } else {
                let tok = p.register(side, prog, eff);
                presenter_token.set(Some(tok));
            }
        } else if let Some(tok) = presenter_token.get() {
            presenter_token.set(None);
            p.unregister(tok, false);
        }
    }
    if let Some(cb) = on_progress {
        let _ = cb.try_call(prog);
    }
}

/// Subscribes to `dock.minimize()` requests while `open_copy` is `true`, starting the Layer 1
/// spring morph (when not native) and firing `trigger_dock`.
pub(in super::super) fn watch_dock_minimize(
    dock: Option<SheetDockHandle>,
    open_copy: CopyProp<bool>,
    state: LocalSignal<SheetState>,
    use_native_docked: impl Fn() -> bool + Copy + 'static,
    sync_presenter: impl Fn() + Copy + 'static,
    ensure_anim_loop: impl Fn() + Copy + 'static,
    trigger_dock: Callback<()>,
) {
    let Some(dk) = dock else { return };
    let last_nonce = StoredValue::new(untrack(|| dk.minimize_nonce()));
    create_effect(move || {
        let n = dk.minimize_nonce();
        if n == last_nonce.get() {
            return;
        }
        last_nonce.set(n);
        if untrack(|| open_copy.get()) {
            let is_live = untrack(|| use_trait::<HostToolkit>() != HostToolkit::Headless);
            let animate = is_live && !untrack(use_native_docked);
            state.with_mut(|s| s.dock(animate, 0.0));
            sync_presenter();
            if animate {
                ensure_anim_loop();
            }
            let _ = trigger_dock.try_call(());
        }
    });
}

/// Synchronizes reactive sheet props, live measured open/dock geometry, reduced motion, and dock
/// edge/direction metadata into `state` without interrupting an active drag or animation.
#[allow(clippy::too_many_arguments)]
pub(in super::super) fn watch_sheet_config_sync(
    edge_copy: CopyProp<SheetEdge>,
    dir_copy: CopyProp<Option<LayoutDirection>>,
    floating_copy: CopyProp<bool>,
    inset_copy: CopyProp<Option<f32>>,
    width_copy: CopyProp<f32>,
    vp_override_copy: CopyProp<Option<f32>>,
    dismissible_copy: CopyProp<bool>,
    spring_copy: CopyProp<Option<SpringSpec>>,
    mode_copy: CopyProp<HeroTransitionMode>,
    open_copy: CopyProp<bool>,
    detents_copy: CopyProp<Vec<SheetDetent>>,
    dock: Option<SheetDockHandle>,
    panel_rect: nativeview_reactive::ReadSignal<Option<crate::parts::LayoutRect>>,
    settled_open_rect: LocalSignal<Option<KeyedSettledRect>>,
    state: LocalSignal<SheetState>,
    use_native_docked: impl Fn() -> bool + Copy + 'static,
) {
    create_effect(move || {
        let e = edge_copy.get();
        let w = width_copy.get();
        let vp = live_viewport_extent(e, vp_override_copy.get());
        let cs = use_trait::<ContainerSize>();
        let dis = dismissible_copy.get();
        let sp = spring_copy.get();
        let geom = resolve_floating_geometry(floating_copy.get(), inset_copy.get());
        let edge_inset = geom.edge_inset_px();
        let reduced = use_trait::<ReducedMotion>();
        let mode = mode_copy.get();
        let dir = resolve_layout_dir(dir_copy.get());
        let cur_key = SettledOpenKey::from_env(cs, e, dir, geom);
        if let Some(prev) = untrack(|| settled_open_rect.get())
            && prev.key != cur_key
        {
            settled_open_rect.set(None);
        }
        let dock_extent = dock
            .and_then(|dk| dk.rect())
            .map_or(0.0, |r| if e.is_vertical() { r.height } else { r.width });
        let dockable = dock.is_some_and(|dk| {
            dk.set_transition_mode(mode);
            dk.set_edge_and_direction(e, dir);
            dk.is_mounted()
        });
        let measured = panel_rect
            .get()
            .map(|r| if e.is_vertical() { r.height } else { r.width });
        if let Some(pr) = panel_rect.get()
            && pr.width > 1.0
            && pr.height > 1.0
            && untrack(|| {
                open_copy.get()
                    && !use_native_docked()
                    && state.with(|s| !s.is_dragging() && s.progress() >= 0.999)
            })
        {
            let next = KeyedSettledRect {
                key: cur_key,
                rect: SheetDockRect::new(pr.x, pr.y, pr.width, pr.height, 0.0),
            };
            if untrack(|| settled_open_rect.get()) != Some(next) {
                settled_open_rect.set(Some(next));
            }
        }
        detents_copy.with(|d| {
            let resolved = resolve_detents(e, d, w);
            let detents_changed = state.with_untracked(|s| s.detents() != resolved.as_slice());
            if detents_changed
                && !untrack(|| open_copy.get())
                && untrack(|| settled_open_rect.get()).is_some()
            {
                settled_open_rect.set(None);
            }
            state.with_mut(|s| {
                s.set_reduced_motion(reduced);
                s.set_dockable(dockable);
                s.set_dock_extent_px(dock_extent);
                s.set_edge_inset_px(edge_inset);
                s.set_content_extent(measured);
                s.sync_config(e, &resolved, vp, dis, sp);
            });
        });
    });
}

/// Wires bidirectional interactive drag-up gestures from [`super::SheetDock`] directly into
/// `state`'s 1:1 morph & spring physics on Layer 1 hosts.
#[allow(clippy::too_many_arguments)]
pub(in super::super) fn register_dock_drag_handler(
    dock: Option<SheetDockHandle>,
    dir_copy: CopyProp<Option<LayoutDirection>>,
    initial_detent_copy: CopyProp<usize>,
    draggable_copy: CopyProp<bool>,
    state: LocalSignal<SheetState>,
    use_native_docked: impl Fn() -> bool + Copy + 'static,
    sync_presenter: impl Fn() + Copy + 'static,
    apply_outcome: Callback<SheetSnapOutcome>,
) {
    let Some(dk) = dock else { return };
    let handler = Callback::new(move |ev: DockDragEvent| {
        if !untrack(|| draggable_copy.get()) || untrack(use_native_docked) {
            return;
        }
        let dir = untrack(|| resolve_layout_dir(dir_copy.get()));
        let is_live = untrack(|| use_trait::<HostToolkit>() != HostToolkit::Headless);
        match ev.phase {
            PanPhase::Start => {
                let init_idx = untrack(|| initial_detent_copy.get());
                state.with_mut(|s| s.begin_drag_from_dock(init_idx));
                sync_presenter();
            }
            PanPhase::Move => {
                state.with_mut(|s| {
                    let _ = s.update_drag_2d(dir, ev.total_dx, ev.total_dy, 0.0);
                });
                sync_presenter();
            }
            PanPhase::End => {
                if state.with_untracked(|s| s.is_dragging()) {
                    let outcome = state.with_mut(|s| s.end_drag_2d(dir, ev.vx, ev.vy, is_live));
                    let _ = apply_outcome.try_call(outcome);
                }
            }
            PanPhase::Cancel => {
                if state.with_untracked(|s| s.is_dragging()) {
                    state.with_mut(|s| s.dock(is_live, 0.0));
                    let _ = apply_outcome.try_call(SheetSnapOutcome::Docked);
                }
            }
        }
    });
    dk.set_drag_handler(Some(handler));
    on_cleanup(move || {
        dk.set_drag_handler(None);
        dk.set_dragging_up(false);
    });
}

/// Synchronizes `state` and `presenter` when the sheet's logical `open` prop changes.
#[allow(clippy::too_many_arguments)]
pub(in super::super) fn sync_sheet_open_state(
    is_open: bool,
    initial_detent_copy: CopyProp<usize>,
    dock: Option<SheetDockHandle>,
    presenter: Option<SheetPresenterContext>,
    presenter_token: StoredValue<Option<SheetToken>>,
    inner_scroll: StoredValue<f32>,
    closed_by_native: StoredValue<bool>,
    state: LocalSignal<SheetState>,
    use_native_docked: impl Fn() -> bool + Copy + 'static,
    sync_presenter: impl Fn() + Copy + 'static,
    ensure_anim_loop: impl Fn() + Copy + 'static,
) {
    let is_live = untrack(|| use_trait::<HostToolkit>() != HostToolkit::Headless);
    let native_dk = untrack(use_native_docked);
    if is_open {
        closed_by_native.set(false);
        let init_idx = untrack(|| initial_detent_copy.get());
        let from_dock = dock.is_some_and(|dk| untrack(|| dk.is_docked()));
        if let Some(dk) = dock {
            dk.set_docked(false);
        }
        let engaged = state.with_untracked(|s| {
            s.is_open()
                && (s.is_dragging()
                    || s.lifecycle() == nativeview_primitives::sheet::SheetLifecycleState::Opening
                    || s.progress() >= 0.99)
        });
        let animate_open = is_live && !native_dk;
        if !engaged {
            state.with_mut(|s| {
                if from_dock {
                    s.open_from_dock(init_idx, animate_open);
                } else {
                    s.open_at(init_idx, animate_open);
                }
            });
            inner_scroll.set(0.0);
        }
        sync_presenter();
        if animate_open {
            ensure_anim_loop();
        }
    } else {
        let is_web = untrack(|| use_trait::<HostToolkit>() == HostToolkit::WebDom);
        let native_closed = closed_by_native.get();
        if native_closed {
            closed_by_native.set(false);
        }
        let animate_close = is_live && !native_dk && !(is_web && native_closed);
        let docked = dock.is_some_and(|dk| untrack(|| dk.is_docked()));
        if !animate_close {
            if let Some(p) = presenter
                && let Some(tok) = presenter_token.try_write(Option::take).ok().flatten()
            {
                p.unregister(tok, is_live && !native_dk && native_closed);
            }
            state.with_mut(|s| {
                if docked {
                    s.dock(false, 0.0);
                } else {
                    s.close(false, 0.0);
                }
            });
            sync_presenter();
        } else {
            state.with_mut(|s| {
                if s.is_mounted()
                    && s.lifecycle() != nativeview_primitives::sheet::SheetLifecycleState::Closing
                {
                    if docked {
                        s.dock(true, 0.0);
                    } else {
                        s.close(true, 0.0);
                    }
                }
            });
            sync_presenter();
            ensure_anim_loop();
        }
    }
}
