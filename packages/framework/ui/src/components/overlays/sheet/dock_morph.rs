//! Layer 1 closed-form morph geometry helpers, 60 Hz animation loop, `SheetPresenter` sync,
//! config synchronization, and bidirectional drag-up / minimize coordination for [`super::Sheet`].

use std::borrow::Cow;

use nativeview_abi::Dimension;
use nativeview_interop::traits::{use_trait, ContainerSize, HostToolkit, ReducedMotion};
use nativeview_physics::SpringSpec;
use nativeview_primitives::sheet::{
    SheetDetent, SheetDockRect, SheetEdge, SheetMorphFrame, SheetPresenterContext, SheetSide,
    SheetSnapOutcome, SheetState, SheetToken,
};
use nativeview_reactive::{
    create_effect, on_cleanup, untrack, Callback, CopyProp, LocalSignal, StoredValue, Task,
};
use nativeview_style::TypedStyle;
use nativeview_tables::shape::{CornerKind, CornerSpec};
use nativeview_tables::tables::{
    HeroTransitionMode, Overflow, PointerEvents, SharedTransition, SharedTransitionRole, Visibility,
};
use nativeview_tables::{LayoutDirection, PositionMode};
use nativeview_view::{table_effect, AriaProps, ChildrenFn, Modifier, Node, Prop};

use super::dock::{DockDragEvent, SheetDockHandle};
use super::parts::{live_viewport_extent, resolve_detents, resolve_layout_dir};
use crate::components::pan::PanPhase;

/// Writes `SharedTransition { tag, mode: Native, role: SheetDestination }` onto the sheet root
/// while native iOS bottom docked-sheet presentation is active, detaching it otherwise.
pub(super) fn sheet_destination_mod(
    dock: Option<SheetDockHandle>,
    edge_copy: CopyProp<SheetEdge>,
    mode_copy: CopyProp<HeroTransitionMode>,
) -> impl Modifier {
    let prop = Prop::Derived(Box::new(move || {
        if edge_copy.get() != SheetEdge::Bottom {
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
    table_effect(prop, |tx, node, val: &Option<(Cow<'static, str>, HeroTransitionMode)>| {
        if let Some((tag, mode)) = val {
            tx.edit::<SharedTransition>(node)
                .tag(tag.as_ref())
                .mode(*mode)
                .role(SharedTransitionRole::SheetDestination);
        } else if tx.store().has::<SharedTransition>(node) {
            tx.detach::<SharedTransition>(node);
        }
    })
}

/// Resolved Layer 1 morph frame plus the exact surface viewport extents used to anchor
/// edge-relative CSS insets (`inset_bottom_px` for `Bottom`, `inset_right_px` for `Right`)
/// without embedded-shell viewport offset drift.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ResolvedSheetMorph {
    pub(super) frame: SheetMorphFrame,
    pub(super) vp_w: f32,
    pub(super) vp_h: f32,
}

/// Evaluates the active Layer 1 [`ResolvedSheetMorph`] for `state` when morphing to/from `dock`.
pub(super) fn eval_sheet_morph(
    state: LocalSignal<SheetState>,
    dock: Option<SheetDockHandle>,
    native_docked: bool,
    edge: SheetEdge,
    dir: LayoutDirection,
    sheet_corner_radius: f32,
    settled_open: Option<SheetDockRect>,
) -> Option<ResolvedSheetMorph> {
    if native_docked {
        return None;
    }
    let d = dock?;
    let dock_rect = d.rect()?;
    let cs = use_trait::<ContainerSize>();
    let base_w = if cs.width.is_finite() && cs.width > 100.0 { cs.width } else { 1200.0 };
    let base_h = if cs.height.is_finite() && cs.height > 100.0 { cs.height } else { 800.0 };
    let side = edge.resolve(dir);
    state.with(|s| {
        let vp_w = base_w.max(dock_rect.x + dock_rect.width);
        let vp_h = base_h.max(dock_rect.y + dock_rect.height);
        let open_rect = if let Some(mut measured) = settled_open
            && measured.is_valid()
        {
            measured.corner_radius = sheet_corner_radius;
            measured
        } else {
            let cap = if edge.is_vertical() { vp_h * 0.92 } else { vp_w * 0.88 };
            SheetDockRect::for_open_edge(side, vp_w, vp_h, s.extent_px().min(cap), sheet_corner_radius)
        };
        let eff_w = vp_w.max(open_rect.x + open_rect.width);
        let eff_h = vp_h.max(open_rect.y + open_rect.height);
        let frame = s.morph_frame(dir, open_rect, dock_rect)?;
        Some(ResolvedSheetMorph { frame, vp_w: eff_w, vp_h: eff_h })
    })
}

/// Applies interpolated morph bounds, `overflow: hidden`, and 4 continuous squircle corners.
/// Anchors `Bottom` / `Right` sheets to their bottom / right viewport edges so embedded web shells
/// with top/left chrome bars stay pixel-flush throughout flight.
pub(super) fn apply_morph_style(
    base: TypedStyle,
    side: SheetSide,
    resolved: ResolvedSheetMorph,
) -> TypedStyle {
    let frame = resolved.frame;
    let r = frame.corner_radii;
    let s = base
        .position(PositionMode::Fixed)
        .width_px(frame.width)
        .height_px(frame.height)
        .max_width_pct(100.0)
        .max_height_pct(100.0)
        .overflow(Overflow::Hidden)
        .corners(
            CornerSpec::new(r[0], CornerKind::Squircle),
            CornerSpec::new(r[1], CornerKind::Squircle),
            CornerSpec::new(r[2], CornerKind::Squircle),
            CornerSpec::new(r[3], CornerKind::Squircle),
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
pub(super) fn build_dock_preview_layer(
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
pub(super) fn spawn_sheet_anim_loop(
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
        let mut last_ms = nativeview_timer::now_ms();
        loop {
            nativeview_timer::sleep_ms(16).await;
            let now = nativeview_timer::now_ms();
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
pub(super) fn sync_sheet_presenter(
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
pub(super) fn watch_dock_minimize(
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
pub(super) fn watch_sheet_config_sync(
    edge_copy: CopyProp<SheetEdge>,
    dir_copy: CopyProp<Option<LayoutDirection>>,
    width_copy: CopyProp<f32>,
    vp_override_copy: CopyProp<Option<f32>>,
    dismissible_copy: CopyProp<bool>,
    spring_copy: CopyProp<Option<SpringSpec>>,
    mode_copy: CopyProp<HeroTransitionMode>,
    open_copy: CopyProp<bool>,
    detents_copy: CopyProp<Vec<SheetDetent>>,
    dock: Option<SheetDockHandle>,
    panel_rect: nativeview_reactive::ReadSignal<Option<nativeview_layout::LayoutRect>>,
    settled_open_rect: LocalSignal<Option<SheetDockRect>>,
    state: LocalSignal<SheetState>,
    use_native_docked: impl Fn() -> bool + Copy + 'static,
) {
    create_effect(move || {
        let e = edge_copy.get();
        let w = width_copy.get();
        let vp = live_viewport_extent(e, vp_override_copy.get());
        let dis = dismissible_copy.get();
        let sp = spring_copy.get();
        let reduced = use_trait::<ReducedMotion>();
        let mode = mode_copy.get();
        let dir = resolve_layout_dir(dir_copy.get());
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
            let next = SheetDockRect::new(pr.x, pr.y, pr.width, pr.height, 0.0);
            if untrack(|| settled_open_rect.get()) != Some(next) {
                settled_open_rect.set(Some(next));
            }
        }
        detents_copy.with(|d| {
            let resolved = resolve_detents(e, d, w);
            state.with_mut(|s| {
                s.set_reduced_motion(reduced);
                s.set_dockable(dockable);
                s.set_dock_extent_px(dock_extent);
                s.set_content_extent(measured);
                s.sync_config(e, &resolved, vp, dis, sp);
            });
        });
    });
}

/// Wires bidirectional interactive drag-up gestures from [`super::SheetDock`] directly into
/// `state`'s 1:1 morph & spring physics on Layer 1 hosts.
#[allow(clippy::too_many_arguments)]
pub(super) fn register_dock_drag_handler(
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
                    let outcome = state.with_mut(|s| s.end_drag_2d(dir, 0.0, 0.0, is_live));
                    let _ = apply_outcome.try_call(outcome);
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
