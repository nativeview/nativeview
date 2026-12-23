//! Composable docked-sheet anchor handle ([`SheetDockHandle`] / [`use_sheet_dock`]),
//! [`SheetDock`] anchor component, and Layer 1 / Layer 2 transition helpers for [`super::Sheet`].
//!
//! - On hosts advertising [`NV_HOST_CAP_NATIVE_DOCKED_SHEET`] (iOS UIKit / SwiftUI with
//!   runtime-probed `_UISheetAnimationController`) and `HeroTransitionMode::Native`, [`SheetDock`]
//!   publishes `SharedTransition { role: Element }` and [`super::Sheet`] publishes
//!   `SharedTransition { role: SheetDestination }` + `OverlayPresentation::Native` so UIKit drives
//!   the native sheet presentation and source-frame morph directly.
//! - Everywhere else (Web, Skia, macOS, Android/Compose, GTK4, Qt 6, Windows, Flutter, Headless,
//!   or iOS public-API-only builds / `HeroTransitionMode::CrossPlatform`), [`super::Sheet`] runs
//!   the Layer 1 closed-form spring morph directly into the live measured [`SheetDock`] rectangle.

use std::borrow::Cow;

use nativeview_abi::{
    Dimension, EdgeInsets, FlexAlign, FlexJustify, NV_HOST_CAP_NATIVE_DOCKED_SHEET,
};
use nativeview_interop::traits::{try_use_trait, use_trait, ContainerSize, RealizedTables};
use nativeview_primitives::sheet::{
    SheetDockRect, SheetEdge, SheetMorphFrame, SheetPresenterContext, SheetSide, SheetState,
    SheetToken,
};
use nativeview_reactive::{
    create_effect, on_cleanup, untrack, Callback, CopyProp, LocalSignal, StoredValue, Task,
};
use nativeview_store::Rgba;
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::shape::{CornerKind, CornerSpec};
use nativeview_tables::tables::{
    AriaRole, BoxShadow, CursorKind, HeroTransitionMode, Overlay, Overflow, PointerEvents,
    SharedTransition, SharedTransitionRole, Visibility,
};
use nativeview_tables::{LayoutDirection, PositionMode, StylePatchExt};
use nativeview_view::{
    component, table_effect, use_node_rect, use_node_ref, use_window_safe_area_insets, AnyView,
    AriaProps, ChildrenFn, Modifier, ModifierList, Node, NodeRef, OptProp, OptTextProp, Prop, View,
};

use crate::components::html_tables::OverlaySpec;
use crate::components::interactive::InteractionProps;
use crate::theme::{use_theme, Polarity};

/// Returns `true` when the active host advertises [`NV_HOST_CAP_NATIVE_DOCKED_SHEET`]
/// (iOS UIKit / SwiftUI with runtime-probed `_UISheetAnimationController`).
#[inline]
pub fn host_supports_native_docked_sheet() -> bool {
    try_use_trait::<RealizedTables>()
        .is_some_and(|t| t.realizes(NV_HOST_CAP_NATIVE_DOCKED_SHEET.0) == Some(true))
}

/// Reactive `Copy` handle linking a [`SheetDock`] anchor pill/bar with its [`super::Sheet`].
///
/// Created via [`use_sheet_dock`]. Tracks the shared transition tag, live unscaled viewport
/// rectangle, resting corner radius, docked/minimized state, and source visibility during flight.
#[derive(Clone, Copy)]
pub struct SheetDockHandle {
    tag: StoredValue<Cow<'static, str>>,
    node_ref: NodeRef,
    corner_radius: LocalSignal<f32>,
    resting_rect: LocalSignal<Option<SheetDockRect>>,
    hide_source: LocalSignal<bool>,
    docked: LocalSignal<bool>,
    mounted: LocalSignal<bool>,
    minimize_nonce: LocalSignal<u32>,
    transition_mode: LocalSignal<HeroTransitionMode>,
}

/// Creates a reactive [`SheetDockHandle`] identified by `tag` (matching `nv.shared_transition.tag`
/// across [`SheetDock`] and [`super::Sheet`]).
pub fn use_sheet_dock(tag: impl Into<Cow<'static, str>>) -> SheetDockHandle {
    SheetDockHandle {
        tag: StoredValue::new(tag.into()),
        node_ref: use_node_ref(),
        corner_radius: LocalSignal::new(24.0),
        resting_rect: LocalSignal::new(None),
        hide_source: LocalSignal::new(false),
        docked: LocalSignal::new(false),
        mounted: LocalSignal::new(false),
        minimize_nonce: LocalSignal::new(0),
        transition_mode: LocalSignal::new(HeroTransitionMode::Native),
    }
}

impl SheetDockHandle {
    /// Returns the shared transition tag identifying this dock target.
    pub fn tag(self) -> Cow<'static, str> {
        self.tag.try_with(Clone::clone).unwrap_or(Cow::Borrowed(""))
    }

    /// Returns the [`NodeRef`] attached to the [`SheetDock`] root node.
    #[inline]
    pub fn node_ref(self) -> NodeRef {
        self.node_ref
    }

    /// Returns the latest resting (unscaled) viewport rectangle of the mounted [`SheetDock`].
    #[inline]
    pub fn rect(self) -> Option<SheetDockRect> {
        self.resting_rect.get()
    }

    /// Returns the latest resting viewport rectangle without subscribing to reactive updates.
    #[inline]
    pub fn rect_untracked(self) -> Option<SheetDockRect> {
        untrack(|| self.resting_rect.get())
    }

    /// Returns `true` while a [`SheetDock`] component using this handle is currently mounted.
    #[inline]
    pub fn is_mounted(self) -> bool {
        self.mounted.get()
    }

    /// Returns `true` when the linked sheet is currently minimized into this dock.
    #[inline]
    pub fn is_docked(self) -> bool {
        self.docked.get()
    }

    /// Updates the logical docked flag (`true` when minimized into this dock, `false` when
    /// open or fully discarded).
    #[inline]
    pub fn set_docked(self, docked: bool) {
        if untrack(|| self.docked.get()) != docked {
            self.docked.set(docked);
        }
    }

    /// Returns `true` while the real [`SheetDock`] visual chrome should stay hidden because the
    /// Layer 1 morphing sheet is open or in flight over it.
    #[inline]
    pub fn is_source_hidden(self) -> bool {
        self.hide_source.get()
    }

    /// Requests the linked [`super::Sheet`] to minimize/dock smoothly into this anchor.
    #[inline]
    pub fn minimize(self) {
        self.minimize_nonce.with_mut(|n| *n = n.wrapping_add(1));
    }

    /// Returns `true` when the linked sheet should use native OS docked-sheet presentation
    /// (`NV_HOST_CAP_NATIVE_DOCKED_SHEET` advertised and `mode == HeroTransitionMode::Native`).
    #[inline]
    pub fn uses_native_transition(self, mode: HeroTransitionMode) -> bool {
        mode == HeroTransitionMode::Native && host_supports_native_docked_sheet()
    }

    #[inline]
    pub(super) fn minimize_nonce(self) -> u32 {
        self.minimize_nonce.get()
    }

    #[inline]
    pub(super) fn set_source_hidden(self, hidden: bool) {
        if untrack(|| self.hide_source.get()) != hidden {
            self.hide_source.set(hidden);
        }
    }

    #[inline]
    pub(super) fn set_transition_mode(self, mode: HeroTransitionMode) {
        if untrack(|| self.transition_mode.get()) != mode {
            self.transition_mode.set(mode);
        }
    }

    #[inline]
    pub(super) fn transition_mode(self) -> HeroTransitionMode {
        self.transition_mode.get()
    }
}

/// Composable docked-sheet anchor bar / pill (e.g. Apple Mail's minimized "New Message" bar).
///
/// Measures its live unscaled viewport rectangle for Layer 1 cross-platform morphing, emits
/// `SharedTransition { role: Element }` for Layer 2 iOS `_UISheetAnimationController`, and keeps
/// its layout box intact while visually hidden during Layer 1 flight so `sourceFrame` never jumps.
#[component]
pub fn SheetDock(
    dock: SheetDockHandle,
    #[prop(default = 24.0)] corner_radius: Prop<f32>,
    /// Hoists the docked bar into the viewport top layer as a non-modal manual overlay
    /// (`OverlayLayer::Popover | OverlayFlags::MANUAL`) so floating bottom pills stay pinned to
    /// the viewport even when mounted inside a scrollable section or scaled [`super::SheetPresenter`].
    #[prop(default = false)]
    floating: Prop<bool>,
    #[prop(optional, strip_option, into)] on_press: Option<Callback<()>>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let radius_copy = corner_radius.into_copy();
    let floating_copy = floating.into_copy();
    let nv_style_copy = nv_style.into_copy();
    let a11y_copy = accessibility_label.into_copy();
    let live_rect = use_node_rect(dock.node_ref());

    dock.mounted.set(true);
    on_cleanup(move || {
        let _ = dock.mounted.try_write(|m| *m = false);
        let _ = dock.resting_rect.try_write(|r| *r = None);
    });

    create_effect(move || {
        let r = radius_copy.get();
        let is_floating = floating_copy.get();
        let _vp = use_trait::<ContainerSize>();
        if untrack(|| dock.corner_radius.get()) != r {
            dock.corner_radius.set(r);
        }
        let hidden = dock.hide_source.get();
        if let Some(lr) = live_rect.get()
            && lr.width > 0.5
            && lr.height > 0.5
        {
            let next = SheetDockRect::new(lr.x, lr.y, lr.width, lr.height, r);
            // Floating docks live in the unscaled top layer so they always stay fresh across
            // resize/rotation even while hidden; inline docks capture resting unscaled bounds.
            if is_floating || !hidden || untrack(|| dock.resting_rect.get()).is_none() {
                if untrack(|| dock.resting_rect.get()) != Some(next) {
                    dock.resting_rect.set(Some(next));
                }
            }
        }
    });

    let tag_for_st = dock.tag();
    let shared_mod = table_effect(
        Prop::Derived(Box::new(move || (tag_for_st.clone(), dock.transition_mode()))),
        |tx, node, (tag, mode)| {
            if tag.is_empty() {
                if tx.store().has::<SharedTransition>(node) {
                    tx.detach::<SharedTransition>(node);
                }
            } else {
                tx.edit::<SharedTransition>(node)
                    .tag(tag.as_ref())
                    .mode(*mode)
                    .role(SharedTransitionRole::Element);
            }
        },
    );

    let floating_mod = table_effect(
        Prop::Derived(Box::new(move || floating_copy.get())),
        |tx, node, &is_floating| {
            if is_floating {
                let spec = OverlaySpec::manual_popover(true);
                #[cfg(feature = "web-html")]
                {
                    tx.edit::<nativeview_web_html::HtmlSemantics>(node)
                        .popover(Some(spec.html_popover_mode()))
                        .data_nv_open(true);
                }
                spec.apply(tx, node);
            } else {
                #[cfg(feature = "web-html")]
                if tx.store().has::<nativeview_web_html::HtmlSemantics>(node) {
                    tx.edit::<nativeview_web_html::HtmlSemantics>(node)
                        .popover(None)
                        .data_nv_open(false);
                }
                if tx.store().has::<Overlay>(node) {
                    tx.detach::<Overlay>(node);
                }
            }
        },
    );

    let clickable = on_press.is_some();
    let dock_style = move || {
        let r = radius_copy.get();
        let is_floating = floating_copy.get();
        let hidden = dock.is_source_hidden();
        let mut s = if is_floating {
            let theme = use_theme();
            let safe = use_window_safe_area_insets();
            let cs = use_trait::<ContainerSize>();
            let vw = if cs.width.is_finite() && cs.width > 100.0 { cs.width } else { 0.0 };
            let is_wide = vw >= 720.0;
            let top_r = if is_wide { r.min(18.0) } else { r };
            let sq = CornerSpec::new(top_r, CornerKind::Squircle);
            let flat = CornerSpec::new(0.0, CornerKind::Round);
            let shadow_a = if theme.polarity == Polarity::Dark { 112u8 } else { 40u8 };
            let mut base = TypedStyle::new()
                .position(PositionMode::Fixed)
                .inset_bottom_px(0.0)
                .z_index(40)
                .min_height_px(54.0 + safe.bottom)
                .padding_insets(EdgeInsets {
                    top: 15.0,
                    right: 20.0,
                    bottom: safe.bottom.max(15.0),
                    left: 20.0,
                })
                .flex_row()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
                .gap(8.0)
                .bg(theme.surface.overlay)
                .corners(sq, sq, flat, flat)
                .border_top_width(1.0)
                .border_top_color(theme.border.subtle)
                .box_shadows([BoxShadow::new(0.0, -6.0, 28.0, Rgba::new(0, 0, 0, shadow_a))]);
            if is_wide {
                let dock_w = 440.0_f32.min((vw - 32.0).max(280.0));
                base = base
                    .width_px(dock_w)
                    .inset_left_px(((vw - dock_w) * 0.5).max(16.0))
                    .inset_right(Dimension::Auto)
                    .border_left_width(1.0)
                    .border_left_color(theme.border.subtle)
                    .border_right_width(1.0)
                    .border_right_color(theme.border.subtle);
            } else {
                base = base.inset_left_px(0.0).inset_right_px(0.0).width_pct(100.0);
            }
            if clickable {
                let hover_bg = theme.state.hover;
                base = base
                    .cursor(CursorKind::Pointer)
                    .on_hover_with(|p| p.bg(hover_bg));
            }
            base
        } else {
            let mut base = TypedStyle::new()
                .radius(r)
                .corner_shape(CornerKind::Squircle);
            if clickable {
                base = base.cursor(CursorKind::Pointer);
            }
            base
        };
        s = s.merge_opt(nv_style_copy.get().as_ref());
        if hidden {
            s = s
                .visibility(Visibility::Hidden)
                .pointer_events(PointerEvents::None);
        }
        s
    };

    let mut aria = AriaProps::new()
        .label(OptTextProp::Derived(Box::new(move || a11y_copy.get())))
        .hidden(move || dock.is_source_hidden());
    if clickable {
        aria = aria.role(AriaRole::Button);
    }
    let mut node = Node::new()
        .node_ref(dock.node_ref())
        .test_id(test_id)
        .data_slot("sheet-dock")
        .with(shared_mod)
        .with(floating_mod)
        .aria(aria)
        .class(class)
        .style(dock_style)
        .with(with);

    if let Some(cb) = on_press {
        node = node
            .with(InteractionProps::new().focusable(true).tab_index(0i16))
            .on_press(move |cx| {
                if !untrack(|| dock.is_source_hidden()) {
                    cx.stop_propagation();
                    let _ = cb.try_call(());
                }
            });
    }

    node.child(children)
}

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
    use nativeview_interop::traits::HostToolkit;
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
            let is_live = untrack(|| use_trait::<nativeview_interop::traits::HostToolkit>() != nativeview_interop::traits::HostToolkit::Headless);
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
