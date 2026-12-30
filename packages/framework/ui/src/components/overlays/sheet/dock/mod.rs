//! Composable docked-sheet anchor handle ([`SheetDockHandle`] / [`use_sheet_dock`]) and
//! [`SheetDock`] anchor component with bidirectional 1:1 interactive drag-up support.
//!
//! - On hosts advertising [`nativeview_abi::NV_HOST_CAP_NATIVE_DOCKED_SHEET`] (iOS UIKit / SwiftUI with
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

/// Sheet-to-dock morph frame evaluation and animation coordination.
pub mod morph;
#[cfg(all(test, feature = "web-html"))]
mod tests;

use nativeview_abi::InteractionEvent;
use nativeview_interop::traits::{ContainerSize, use_trait};
use nativeview_primitives::sheet::SheetDockRect;
use nativeview_reactive::{Callback, LocalSignal, StoredValue, create_effect, untrack};
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::shape::{CornerKind, CornerSpec};
use nativeview_tables::tables::{
    AriaRole, PointerEvents, SharedTransition, SharedTransitionRole, Transform, Visibility,
};
use nativeview_view::{
    AnyView, AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, Show, View, component,
    table_effect, use_node_rect, use_window_safe_area_insets,
};

use crate::parts::{InteractionProps, SheetDockMetrics, build_dock_drag_pan};
use crate::recipes::{
    SheetDockRecipe, SheetDockRecipeProps, SheetDockSlots, merge_slot_and_class,
    try_use_recipe_theme,
};
use crate::theme::use_theme;

pub use crate::parts::sheet::dock::{
    DockDragEvent, SheetDockHandle, host_supports_native_docked_sheet, use_sheet_dock,
};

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

    dock.mount();

    let resolve_metrics = move || {
        let theme = use_theme();
        metrics_copy
            .get()
            .unwrap_or_else(|| SheetDockMetrics::from_theme(&theme))
    };

    create_effect(move || {
        let m = resolve_metrics();
        let cs = use_trait::<ContainerSize>();
        let vw = if cs.width.is_finite() && cs.width > 100.0 {
            cs.width
        } else {
            0.0
        };
        let r = m.resolved_corner_radius(vw, radius_copy.get());
        let is_floating = floating_copy.get();
        if let Some(lr) = live_rect.get()
            && lr.width > 0.5
            && lr.height > 0.5
        {
            dock.measure(
                SheetDockRect::new(lr.x, lr.y, lr.width, lr.height, r),
                is_floating,
            );
        }
    });

    let tag_for_st = dock.tag();
    let shared_mod = table_effect(
        Prop::Derived(Box::new(move || {
            (tag_for_st.clone(), dock.transition_mode())
        })),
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
            crate::parts::apply_floating_dock_overlay(tx, node, is_floating);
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
                tx.edit::<Transform>(node)
                    .translate_x(tx_px)
                    .translate_y(ty_px);
            } else if tx.store().has::<Transform>(node) {
                tx.edit::<Transform>(node).translate_x(0.0).translate_y(0.0);
            }
        },
    );

    let clickable = on_press.is_some();
    let resolve_dock = move || {
        let m = resolve_metrics();
        let cs = use_trait::<ContainerSize>();
        let vw = if cs.width.is_finite() && cs.width > 100.0 {
            cs.width
        } else {
            0.0
        };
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

    let want_grabber = move || {
        show_grabber_copy
            .get()
            .unwrap_or_else(|| floating_copy.get())
    };

    let dock_style = move || {
        let is_floating = floating_copy.get();
        let dragging = dock.is_dragging();
        let hidden = dock.is_source_hidden();
        let m = resolve_metrics();
        let cs = use_trait::<ContainerSize>();
        let vw = if cs.width.is_finite() && cs.width > 100.0 {
            cs.width
        } else {
            0.0
        };

        let mut s = if is_floating {
            let theme = use_theme();
            let safe = use_window_safe_area_insets();
            m.floating_root_style(&theme, safe.bottom, vw, radius_copy.get())
        } else {
            let r = m.resolved_corner_radius(vw, radius_copy.get());
            TypedStyle::new().corners(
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
        .class(move || {
            merge_slot_and_class(resolve_dock().root, slot_root.clone(), class_copy.get())
        })
        .style(dock_style)
        .with(with);

    if let Some(cb) = on_press {
        node = node
            .with(InteractionProps::new().focusable(true).tab_index(0i16))
            .on_press(move |cx| {
                if crate::parts::now_ms() < suppress_press_until_ms.get() {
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
                let open_key = matches!(
                    (
                        dock.edge_untracked().resolve(dock.direction_untracked()),
                        key,
                    ),
                    (nativeview_tables::tables::Side::Bottom, "ArrowUp")
                        | (nativeview_tables::tables::Side::Top, "ArrowDown")
                        | (nativeview_tables::tables::Side::Left, "ArrowRight")
                        | (nativeview_tables::tables::Side::Right, "ArrowLeft")
                        | (_, "Enter" | " ")
                );
                if open_key {
                    cx.stop_propagation();
                    let _ = cb.try_call(());
                }
            });
    }

    node.child(grabber_view).child(content_node)
}
