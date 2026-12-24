//! Composable docked-sheet anchor handle ([`SheetDockHandle`] / [`use_sheet_dock`]) and
//! [`SheetDock`] anchor component with bidirectional 1:1 interactive drag-up support.
//!
//! - On hosts advertising [`NV_HOST_CAP_NATIVE_DOCKED_SHEET`] (iOS UIKit / SwiftUI with
//!   runtime-probed `_UISheetAnimationController`) and `HeroTransitionMode::Native`, [`SheetDock`]
//!   publishes `SharedTransition { role: Element }` and [`super::Sheet`] publishes
//!   `SharedTransition { role: SheetDestination }` + `OverlayPresentation::Native` so UIKit drives
//!   the native sheet presentation and source-frame morph directly, while dragging up on
//!   [`SheetDock`] provides immediate damped tactile lift and hands off cleanly to UIKit.
//! - Everywhere else (Web, Skia, macOS, Android/Compose, GTK4, Qt 6, Windows, Flutter, Headless,
//!   or iOS public-API-only builds / `HeroTransitionMode::CrossPlatform`), dragging up on
//!   [`SheetDock`] scrubs the linked [`super::Sheet`] 1:1 with the pointer from the docked lip
//!   into the full sheet, snapping open past threshold or velocity projection and springing back
//!   into the dock below threshold.

pub(super) mod metrics;
pub(super) mod morph;
#[cfg(all(test, feature = "web-html"))]
mod tests;

use std::borrow::Cow;

use nativeview_abi::{InteractionEvent, NV_HOST_CAP_NATIVE_DOCKED_SHEET};
use nativeview_interop::traits::{try_use_trait, use_trait, ContainerSize, RealizedTables};
use nativeview_primitives::sheet::{SheetDockRect, SheetEdge};
use nativeview_reactive::{create_effect, on_cleanup, untrack, Callback, LocalSignal, StoredValue};
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::shape::{CornerKind, CornerSpec};
use nativeview_tables::tables::{
    AriaRole, HeroTransitionMode, Overlay, PointerEvents, SharedTransition, SharedTransitionRole,
    Transform, Visibility,
};
use nativeview_tables::LayoutDirection;
use nativeview_view::{
    component, table_effect, use_node_rect, use_node_ref, use_window_safe_area_insets, AnyView,
    AriaProps, ModifierList, Node, NodeRef, OptProp, OptTextProp, Prop, Show, View,
};

use self::metrics::{build_dock_drag_pan, SheetDockMetrics};
use crate::components::html_tables::OverlaySpec;
use crate::components::interactive::InteractionProps;
use crate::components::pan::PanPhase;
use crate::recipes::{
    merge_slot_and_class, try_use_recipe_theme, SheetDockRecipe, SheetDockRecipeProps,
    SheetDockSlots,
};
use crate::theme::use_theme;

/// Zero-allocation pan event forwarded from [`SheetDock`] to its linked [`super::Sheet`].
#[derive(Debug, Clone, Copy)]
pub(crate) struct DockDragEvent {
    pub(crate) phase: PanPhase,
    pub(crate) total_dx: f32,
    pub(crate) total_dy: f32,
    pub(crate) vx: f32,
    pub(crate) vy: f32,
}

/// Returns `true` when the active host advertises [`NV_HOST_CAP_NATIVE_DOCKED_SHEET`]
/// (iOS UIKit / SwiftUI with runtime-probed `_UISheetAnimationController`).
#[inline]
pub fn host_supports_native_docked_sheet() -> bool {
    try_use_trait::<RealizedTables>()
        .is_some_and(|t| t.realizes(NV_HOST_CAP_NATIVE_DOCKED_SHEET.0) == Some(true))
}

/// Reactive `Copy` handle linking a [`SheetDock`] anchor lip/bar with its [`super::Sheet`].
///
/// Created via [`use_sheet_dock`]. Tracks the shared transition tag, live unscaled viewport
/// rectangle, resting corner radius, docked/minimized state, active drag-up gesture state, and
/// source visibility during flight.
#[derive(Clone, Copy)]
pub struct SheetDockHandle {
    tag: StoredValue<Cow<'static, str>>,
    node_ref: NodeRef,
    corner_radius: LocalSignal<f32>,
    resting_rect: LocalSignal<Option<SheetDockRect>>,
    hide_source: LocalSignal<bool>,
    dragging_up: LocalSignal<bool>,
    docked: LocalSignal<bool>,
    mounted: LocalSignal<bool>,
    minimize_nonce: LocalSignal<u32>,
    transition_mode: LocalSignal<HeroTransitionMode>,
    edge: LocalSignal<SheetEdge>,
    direction: LocalSignal<LayoutDirection>,
    drag_handler: StoredValue<Option<Callback<DockDragEvent>>>,
}

/// Creates a reactive [`SheetDockHandle`] identified by `tag` (matching `nv.shared_transition.tag`
/// across [`SheetDock`] and [`super::Sheet`]).
pub fn use_sheet_dock(tag: impl Into<Cow<'static, str>>) -> SheetDockHandle {
    SheetDockHandle {
        tag: StoredValue::new(tag.into()),
        node_ref: use_node_ref(),
        corner_radius: LocalSignal::new(22.0),
        resting_rect: LocalSignal::new(None),
        hide_source: LocalSignal::new(false),
        dragging_up: LocalSignal::new(false),
        docked: LocalSignal::new(false),
        mounted: LocalSignal::new(false),
        minimize_nonce: LocalSignal::new(0),
        transition_mode: LocalSignal::new(HeroTransitionMode::Native),
        edge: LocalSignal::new(SheetEdge::Bottom),
        direction: LocalSignal::new(LayoutDirection::Ltr),
        drag_handler: StoredValue::new(None),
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

    /// Returns `true` while the user is actively dragging this dock to scrub the sheet open.
    #[inline]
    pub fn is_dragging(self) -> bool {
        self.dragging_up.get()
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
    pub(crate) fn minimize_nonce(self) -> u32 {
        self.minimize_nonce.get()
    }

    #[inline]
    pub(crate) fn set_source_hidden(self, hidden: bool) {
        if untrack(|| self.hide_source.get()) != hidden {
            self.hide_source.set(hidden);
        }
    }

    #[inline]
    pub(crate) fn set_dragging_up(self, active: bool) {
        if untrack(|| self.dragging_up.get()) != active {
            self.dragging_up.set(active);
        }
    }

    #[inline]
    pub(crate) fn set_transition_mode(self, mode: HeroTransitionMode) {
        if untrack(|| self.transition_mode.get()) != mode {
            self.transition_mode.set(mode);
        }
    }

    #[inline]
    pub(crate) fn transition_mode(self) -> HeroTransitionMode {
        self.transition_mode.get()
    }

    #[inline]
    pub(crate) fn set_edge_and_direction(self, edge: SheetEdge, dir: LayoutDirection) {
        if untrack(|| self.edge.get()) != edge {
            self.edge.set(edge);
        }
        if untrack(|| self.direction.get()) != dir {
            self.direction.set(dir);
        }
    }

    #[inline]
    pub(crate) fn edge_untracked(self) -> SheetEdge {
        untrack(|| self.edge.get())
    }

    #[inline]
    pub(crate) fn direction_untracked(self) -> LayoutDirection {
        untrack(|| self.direction.get())
    }

    #[inline]
    pub(crate) fn set_drag_handler(self, handler: Option<Callback<DockDragEvent>>) {
        let _ = self.drag_handler.try_write(|slot| *slot = handler);
    }

    #[inline]
    pub(crate) fn dispatch_drag(self, ev: DockDragEvent) -> bool {
        let cb = self.drag_handler.try_with(|slot| *slot).ok().flatten();
        if let Some(cb) = cb {
            let _ = cb.try_call(ev);
            true
        } else {
            false
        }
    }
}

/// Composable docked-sheet anchor lip / bar (e.g. Apple Mail's minimized "New Message" bar).
///
/// - Derives all geometry, radii, shadows, and stacking from [`SheetDockRecipe`] and
///   [`SheetDockMetrics`] (zero hardcoded layout magic numbers).
/// - Supports **1:1 interactive drag-up** (touch and pointer, RTL-aware) to pull the docked sheet
///   smoothly back open, plus tap/Enter/Space activation and inward arrow-key expansion.
/// - Measures its live unscaled viewport rectangle for Layer 1 cross-platform morphing, emits
///   `SharedTransition { role: Element }` for Layer 2 iOS `_UISheetAnimationController`, and keeps
///   its layout box & pointer capture intact during active flight so `sourceFrame` never jumps.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn SheetDock(
    dock: SheetDockHandle,
    /// Optional explicit corner radius override (defaults to [`SheetDockMetrics`] compact/wide
    /// continuous squircle radius derived from the active [`crate::Theme`]).
    #[prop(default)]
    corner_radius: OptProp<f32>,
    /// Hoists the docked bar into the viewport top layer as a non-modal manual overlay
    /// (`OverlayLayer::Popover | OverlayFlags::MANUAL`) so floating bottom lips stay pinned to
    /// the viewport even when mounted inside a scrollable section or scaled [`super::SheetPresenter`].
    #[prop(default = false)]
    floating: Prop<bool>,
    /// Whether to display the subtle top sheet-lip grabber bar (defaults to `true` when
    /// `floating: true`, `false` for custom inline anchors).
    #[prop(default)]
    show_grabber: OptProp<bool>,
    /// Enables interactive drag-inward (e.g. drag up on a bottom lip) to scrub the linked sheet
    /// open 1:1 with the pointer.
    #[prop(default = true)]
    draggable: Prop<bool>,
    /// Optional custom [`SheetDockMetrics`] overriding theme-derived lip geometry.
    #[prop(default)]
    metrics: OptProp<SheetDockMetrics>,
    #[prop(optional, strip_option, into)] on_press: Option<Callback<()>>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: SheetDockSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let radius_copy = corner_radius.into_copy();
    let floating_copy = floating.into_copy();
    let show_grabber_copy = show_grabber.into_copy();
    let draggable_copy = draggable.into_copy();
    let metrics_copy = metrics.into_copy();
    let class_copy = class.into_copy();
    let nv_style_copy = nv_style.into_copy();
    let a11y_copy = accessibility_label.into_copy();
    let recipe_theme = try_use_recipe_theme();
    let SheetDockSlots {
        root: slot_root,
        grabber: slot_grabber,
        grabber_bar: slot_grabber_bar,
        content: slot_content,
    } = slots;

    let live_rect = use_node_rect(dock.node_ref());
    let pan_engaged = StoredValue::new(false);
    let native_triggered = StoredValue::new(false);
    let suppress_press_until_ms = StoredValue::new(f64::NEG_INFINITY);
    let native_pull_px = LocalSignal::new(0.0f32);

    dock.mounted.set(true);
    on_cleanup(move || {
        let _ = dock.mounted.try_write(|m| *m = false);
        let _ = dock.resting_rect.try_write(|r| *r = None);
        let _ = dock.dragging_up.try_write(|d| *d = false);
    });

    let resolve_metrics = move || {
        let theme = use_theme();
        metrics_copy.get().unwrap_or_else(|| SheetDockMetrics::from_theme(&theme))
    };

    create_effect(move || {
        let m = resolve_metrics();
        let cs = use_trait::<ContainerSize>();
        let vw = if cs.width.is_finite() && cs.width > 100.0 { cs.width } else { 0.0 };
        let r = m.resolved_corner_radius(vw, radius_copy.get());
        let is_floating = floating_copy.get();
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

    // Subtle damped tactile pre-trigger lift for iOS native Layer 2 drag-up handoff.
    let native_pull_mod = table_effect(
        Prop::Derived(Box::new(move || {
            let pull = native_pull_px.get();
            if pull.abs() <= 0.01 {
                (0.0f32, 0.0f32)
            } else {
                let edge = dock.edge_untracked();
                let dir = dock.direction_untracked();
                edge.dismiss_offset_to_xy(dir, -pull)
            }
        })),
        |tx, node, &(tx_px, ty_px)| {
            if tx_px.abs() > 0.01 || ty_px.abs() > 0.01 {
                tx.edit::<Transform>(node).translate_x(tx_px).translate_y(ty_px);
            } else if tx.store().has::<Transform>(node) {
                tx.edit::<Transform>(node).translate_x(0.0).translate_y(0.0);
            }
        },
    );

    let clickable = on_press.is_some();
    let resolve_dock = move || {
        let m = resolve_metrics();
        let cs = use_trait::<ContainerSize>();
        let vw = if cs.width.is_finite() && cs.width > 100.0 { cs.width } else { 0.0 };
        let props = SheetDockRecipeProps {
            floating: floating_copy.get(),
            wide: m.is_wide(vw),
            clickable,
            draggable: draggable_copy.get(),
            dragging: dock.is_dragging() || native_pull_px.get() > 0.5,
        };
        match recipe_theme {
            Some(sig) => sig.with(|rt| rt.resolve_sheet_dock(&props)),
            None => SheetDockRecipe.resolve_slots(&props),
        }
    };

    let want_grabber = move || show_grabber_copy.get().unwrap_or_else(|| floating_copy.get());

    let dock_style = move || {
        let is_floating = floating_copy.get();
        let dragging = dock.is_dragging();
        let hidden = dock.is_source_hidden();
        let m = resolve_metrics();
        let cs = use_trait::<ContainerSize>();
        let vw = if cs.width.is_finite() && cs.width > 100.0 { cs.width } else { 0.0 };

        let mut s = if is_floating {
            let theme = use_theme();
            let safe = use_window_safe_area_insets();
            m.floating_root_style(&theme, safe.bottom, vw, radius_copy.get())
        } else {
            let r = m.resolved_corner_radius(vw, radius_copy.get());
            TypedStyle::new()
                .corners(
                    CornerSpec::new(r, CornerKind::Squircle),
                    CornerSpec::new(r, CornerKind::Squircle),
                    CornerSpec::new(r, CornerKind::Squircle),
                    CornerSpec::new(r, CornerKind::Squircle),
                )
        };
        if draggable_copy.get() {
            s = s.capture_on_primary_down();
        }
        s = s.merge_opt(nv_style_copy.get().as_ref());
        // Keep the node visible & pointer-active (at opacity 0) while a Layer 1 drag-up is
        // actively captured on this element so browsers and native hosts never drop pointer capture.
        if dragging {
            s = s.opacity(0.0);
        } else if hidden {
            s = s
                .visibility(Visibility::Hidden)
                .pointer_events(PointerEvents::None);
        }
        s
    };

    let drag_pan = build_dock_drag_pan(
        dock,
        draggable_copy,
        on_press,
        pan_engaged,
        native_triggered,
        suppress_press_until_ms,
        native_pull_px,
    );

    let grabber_view = Show::new(want_grabber, move || {
        let sg = slot_grabber.clone();
        let sgb = slot_grabber_bar.clone();
        Node::new()
            .data_slot("sheet-dock-grabber")
            .aria(AriaProps::new().hidden(true))
            .class(move || resolve_dock().grabber.merge(sg.clone()))
            .child(
                Node::new()
                    .data_slot("sheet-dock-grabber-bar")
                    .class(move || resolve_dock().grabber_bar.merge(sgb.clone())),
            )
    });

    let content_node = Node::new()
        .data_slot("sheet-dock-content")
        .class(move || resolve_dock().content.merge(slot_content.clone()))
        .style(move || {
            if floating_copy.get() {
                let m = resolve_metrics();
                let safe = use_window_safe_area_insets();
                TypedStyle::new().padding_insets(m.content_padding(safe.bottom, want_grabber()))
            } else {
                TypedStyle::new()
            }
        })
        .child(children);

    let mut aria = AriaProps::new()
        .label(OptTextProp::Derived(Box::new(move || a11y_copy.get())))
        .hidden(move || dock.is_source_hidden() || dock.is_dragging());
    if clickable {
        aria = aria.role(AriaRole::Button);
    }

    let mut node = Node::new()
        .node_ref(dock.node_ref())
        .debug_id(id)
        .test_id(test_id)
        .data_slot("sheet-dock")
        .with(shared_mod)
        .with(floating_mod)
        .with(native_pull_mod)
        .with(drag_pan)
        .aria(aria)
        .class(move || merge_slot_and_class(resolve_dock().root, slot_root.clone(), class_copy.get()))
        .style(dock_style)
        .with(with);

    if let Some(cb) = on_press {
        node = node
            .with(InteractionProps::new().focusable(true).tab_index(0i16))
            .on_press(move |cx| {
                if nativeview_timer::now_ms() < suppress_press_until_ms.get() {
                    suppress_press_until_ms.set(f64::NEG_INFINITY);
                    cx.stop_propagation();
                    return;
                }
                if !untrack(|| dock.is_source_hidden() || dock.is_dragging()) {
                    cx.stop_propagation();
                    let _ = cb.try_call(());
                }
            })
            .on_key(InteractionEvent::KeyDown, move |cx| {
                if untrack(|| dock.is_source_hidden() || dock.is_dragging()) {
                    return;
                }
                let key = cx.event().key();
                let open_key = match (
                    dock.edge_untracked().resolve(dock.direction_untracked()),
                    key,
                ) {
                    (nativeview_tables::tables::Side::Bottom, "ArrowUp")
                    | (nativeview_tables::tables::Side::Top, "ArrowDown")
                    | (nativeview_tables::tables::Side::Left, "ArrowRight")
                    | (nativeview_tables::tables::Side::Right, "ArrowLeft")
                    | (_, "Enter" | " ") => true,
                    _ => false,
                };
                if open_key {
                    cx.stop_propagation();
                    let _ = cb.try_call(());
                }
            });
    }

    node.child(grabber_view).child(content_node)
}
