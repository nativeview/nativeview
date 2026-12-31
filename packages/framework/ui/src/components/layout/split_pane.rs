//! Resizable horizontal and vertical [`SplitPane`] component backed by [`SplitPaneState`]
//! with responsive proportional flex sizing, drift-free pointer-captured dragging,
//! collapse/restore memory, RTL mirroring, 25/50/75 snap points, and accessible keyboard
//! (`Arrow`/`Shift+Arrow`/`Home`/`End`/`Enter`/`Space`) separator resizing.

use nativeview_abi::{FlexAlign, FlexJustify, InteractionEvent};
use nativeview_interop::traits::{ContainerSize, use_trait};
use nativeview_reactive::{Callback, LocalSignal, StoredValue, create_effect, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaOrientation, AriaRole, CursorKind, Overflow, UserSelect, Visibility};
use nativeview_tables::{StylePatchExt, TouchAction};
use nativeview_view::{
    AnyView, AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, View, component,
    use_node_rect_when, use_node_ref,
};

use crate::components::interactive::{InteractionProps, hover_bg, use_instance_id};
use crate::components::pan::{PanNodeExt, PanPhase};
use crate::components::split_pane_state::DEFAULT_SNAP_TOLERANCE_PX;
pub use crate::components::split_pane_state::{SplitBound, SplitPaneState};
use crate::focus::Orientation;
use crate::parts::use_is_rtl;
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle};
use crate::theme::use_theme;


#[derive(Default, Clone, Copy)]
struct SplitDragMeta {
    start_ratio: f32,
    start_primary_px: f32,
    start_usable_px: f32,
    started_collapsed: bool,
    suppress_next_press: bool,
}

#[inline]
fn valid_explicit_size(explicit: Option<f32>) -> Option<f32> {
    explicit.filter(|&v| v.is_finite() && v > 0.0)
}

#[inline]
fn resolve_split_container_size(
    orientation: Orientation,
    explicit: Option<f32>,
    measured: Option<nativeview_engine::LayoutRect>,
) -> f32 {
    if let Some(v) = valid_explicit_size(explicit) {
        return v;
    }
    if let Some(r) = measured {
        let m = if orientation == Orientation::Horizontal {
            r.width
        } else {
            r.height
        };
        if m.is_finite() && m > 0.0 {
            return m;
        }
    }
    let cs = use_trait::<ContainerSize>();
    let live = if orientation == Orientation::Horizontal {
        cs.width
    } else {
        cs.height
    };
    if live.is_finite() && live > 0.0 {
        live
    } else {
        0.0
    }
}

/// Accessible resizable horizontal or vertical split-pane component with dynamic container
/// measurement, RTL mirroring, release snap points, and a keyboard-focusable `separator` divider
/// (`ArrowLeft`/`ArrowRight` or `ArrowUp`/`ArrowDown`, `Shift+Arrow` snap detents, `Home`, `End`,
/// `Enter`/`Space` collapse toggle, `Delete`/`Backspace` back to `initial_ratio`).
///
/// A released divider snaps to `snap_detents` (25%, 50% and 75% by default) within
/// `snap_tolerance_px` logical pixels (8 by default, whatever the size of the split). Holding Alt/Option while letting go keeps it
/// where it is. A click on the divider collapses the primary pane; with `collapsible` off, a double
/// click brings `initial_ratio` back.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn SplitPane(
    #[prop(default = Orientation::Horizontal)] orientation: Prop<Orientation>,
    #[prop(default = 0.5)] initial_ratio: f32,
    #[prop(default)] container_size: OptProp<f32>,
    #[prop(default = 6.0)] divider_size: Prop<f32>,
    #[prop(default = SplitBound::Pixels(80.0))] min_primary: Prop<SplitBound>,
    #[prop(default)] max_primary: OptProp<SplitBound>,
    #[prop(default = SplitBound::Pixels(80.0))] min_secondary: Prop<SplitBound>,
    #[prop(default = 24.0)] keyboard_step_px: Prop<f32>,
    #[prop(default = true)] collapsible: Prop<bool>,
    #[prop(default = true)] snap_points: Prop<bool>,
    #[prop(default)] snap_detents: OptProp<Vec<f32>>,
    #[prop(default = DEFAULT_SNAP_TOLERANCE_PX)] snap_tolerance_px: Prop<f32>,
    #[prop(optional, strip_option, into)] on_change: Option<Callback<f32>>,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    primary: AnyView,
    secondary: AnyView,
) -> impl View {
    let orientation = orientation.into_copy();
    let container_size = container_size.into_copy();
    let divider_size = divider_size.into_copy();
    let min_primary = min_primary.into_copy();
    let max_primary = max_primary.into_copy();
    let min_secondary = min_secondary.into_copy();
    let keyboard_step_px = keyboard_step_px.into_copy();
    let collapsible = collapsible.into_copy();
    let snap_points = snap_points.into_copy();
    let snap_detents = snap_detents.into_copy();
    let snap_tolerance_px = snap_tolerance_px.into_copy();
    let a11y_copy = accessibility_label.into_copy();
    let nv_style = nv_style.into_copy();

    let tid_str = untrack(|| test_id.get()).map(std::borrow::Cow::into_owned);
    let base_id = use_instance_id("nv-split-pane", tid_str.as_deref());
    let drag = StoredValue::new(SplitDragMeta::default());
    let root_ref = use_node_ref();
    let measured_rect = use_node_rect_when(root_ref, move || {
        valid_explicit_size(container_size.get()).is_none()
    });

    let state = LocalSignal::new(untrack(|| {
        let o = orientation.get();
        let cs = resolve_split_container_size(o, container_size.get(), measured_rect.get());
        let mut s = SplitPaneState::new(o, cs, initial_ratio)
            .with_divider_size(divider_size.get())
            .with_min_primary(min_primary.get())
            .with_min_secondary(min_secondary.get())
            .with_collapsible(collapsible.get());
        if let Some(max_p) = max_primary.get() {
            s = s.with_max_primary(max_p);
        }
        s.set_snap_detents(snap_detents.get());
        s
    }));

    create_effect(move || {
        let o = orientation.get();
        let cs = resolve_split_container_size(o, container_size.get(), measured_rect.get());
        let ds = divider_size.get();
        let min_p = min_primary.get();
        let max_p = max_primary.get();
        let min_s = min_secondary.get();
        let col = collapsible.get();
        state.with_mut(|s| {
            s.sync_config(o, cs, ds, min_p, max_p, min_s, col);
        });
    });
    create_effect(move || {
        let detents = snap_detents.get();
        state.with_mut(|s| s.set_snap_detents(detents));
    });
    let report = move || {
        if let Some(handler) = on_change {
            let _ = handler.try_call(state.with_untracked(|s| s.primary_ratio()));
        }
    };

    let primary_id = format!("{base_id}-primary");
    let divider_id = format!("{base_id}-divider");
    let secondary_id = format!("{base_id}-secondary");

    let collapsed_data_mod = crate::parts::html_data_attrs_mod(move || {
        let collapsed = state.with(|s| s.is_collapsed());
        vec![(
            "collapsed".to_owned(),
            if collapsed { "true" } else { "false" }.to_owned(),
        )]
    });

    Node::new()
        .test_id(base_id)
        .node_ref(root_ref)
        .with(with)
        .style(move || {
            let is_horiz = orientation.get() == Orientation::Horizontal;
            let explicit_cs = valid_explicit_size(container_size.get());
            let base = if is_horiz {
                let s = TypedStyle::new()
                    .flex_row()
                    .align_items(FlexAlign::Stretch)
                    .height_pct(100.0)
                    .min_width_px(0.0);
                match explicit_cs {
                    Some(cs) => s.width_px(cs),
                    None => s.width_pct(100.0),
                }
            } else {
                let s = TypedStyle::new()
                    .flex_col()
                    .width_pct(100.0)
                    .min_height_px(0.0);
                match explicit_cs {
                    Some(cs) => s.height_px(cs),
                    None => s.height_pct(100.0),
                }
            };
            base.merge_opt(nv_style.get().as_ref())
        })
        .child(
            Node::new()
                .test_id(primary_id)
                .with(collapsed_data_mod)
                .style(move || {
                    let is_horiz = orientation.get() == Orientation::Horizontal;
                    let (primary_ratio, is_collapsed) =
                        state.with(|s| (s.primary_ratio(), s.is_collapsed()));
                    if is_collapsed {
                        // Without extent on both axes: text wrapped at zero width is as tall as
                        // its letters and would stretch the split. Hidden, so that no control in
                        // it can take the focus.
                        TypedStyle::new()
                            .width_px(0.0)
                            .height_px(0.0)
                            .min_width_px(0.0)
                            .min_height_px(0.0)
                            .flex_grow(0.0)
                            .flex_shrink(0.0)
                            .overflow_mode(Overflow::Hidden)
                            .visibility(Visibility::Hidden)
                    } else if is_horiz {
                        TypedStyle::new()
                            .flex_basis_px(0.0)
                            .flex_grow(primary_ratio)
                            .flex_shrink(1.0)
                            .min_width_px(0.0)
                            .overflow_mode(Overflow::Hidden)
                    } else {
                        TypedStyle::new()
                            .width_pct(100.0)
                            .flex_basis_px(0.0)
                            .flex_grow(primary_ratio)
                            .flex_shrink(1.0)
                            .min_height_px(0.0)
                            .overflow_mode(Overflow::Hidden)
                    }
                })
                .child(primary),
        )
        .child(
            Node::new()
                .test_id(divider_id)
                .aria(
                    AriaProps::new()
                        .role(AriaRole::Separator)
                        .label(OptTextProp::Derived(Box::new(move || {
                            Some(
                                a11y_copy
                                    .get()
                                    .unwrap_or(std::borrow::Cow::Borrowed("Resize split pane")),
                            )
                        })))
                        .orientation(move || {
                            Some(if orientation.get() == Orientation::Horizontal {
                                AriaOrientation::Vertical
                            } else {
                                AriaOrientation::Horizontal
                            })
                        })
                        .value_now(move || Some(state.with(|s| s.aria_value_now()) as f32))
                        .value_min(move || Some(state.with(|s| s.aria_value_min()) as f32))
                        .value_max(move || Some(state.with(|s| s.aria_value_max()) as f32)),
                )
                .with(InteractionProps::new().focusable(true).tab_index(0i16))
                .style(move || {
                    let theme = use_theme();
                    let is_horiz = orientation.get() == Orientation::Horizontal;
                    let ds = divider_size.get();
                    let divider_base = if is_horiz {
                        TypedStyle::new().width_px(ds).flex_shrink(0.0)
                    } else {
                        TypedStyle::new()
                            .width_pct(100.0)
                            .height_px(ds)
                            .flex_shrink(0.0)
                    };
                    let divider_hover = hover_bg(&theme, theme.border.strong);
                    let divider_active = theme.border.focus;
                    divider_base
                        .justify_content(FlexJustify::Center)
                        .align_items(FlexAlign::Center)
                        .capture_on_primary_down()
                        .user_select(UserSelect::None)
                        .touch_action(TouchAction::NONE)
                        .cursor(if is_horiz {
                            CursorKind::ColResize
                        } else {
                            CursorKind::RowResize
                        })
                        .surface(TypedSurfaceStyle {
                            background: theme.border.default,
                            border_width: 0.0,
                            border_color: theme.border.default,
                            border_radius: 0.0,
                            opacity: 1.0,
                            box_shadow: None,
                        })
                        .on_hover_with(|p| p.bg(divider_hover))
                        .on_active_with(|p| p.bg(divider_active))
                        .on_focus_visible_with(|p| {
                            p.bg(divider_active)
                                .outline(2.0, divider_active)
                                .outline_offset(1.0)
                        })
                })
                .on_pan(move |pan| match pan.phase {
                    PanPhase::Start => {
                        let (start_ratio, start_px, usable, was_collapsed) =
                            state.with_untracked(|s| {
                                (
                                    s.primary_ratio(),
                                    s.primary_px(),
                                    s.usable_size(),
                                    s.is_collapsed(),
                                )
                            });
                        drag.set(SplitDragMeta {
                            start_ratio,
                            start_primary_px: start_px,
                            start_usable_px: usable,
                            started_collapsed: was_collapsed,
                            suppress_next_press: false,
                        });
                    }
                    PanPhase::Move => {
                        let cur = drag.get();
                        let is_horiz = untrack(|| orientation.get()) == Orientation::Horizontal;
                        let is_rtl = untrack(|| use_is_rtl(None));
                        let (total_delta, excursion) = if is_horiz {
                            (
                                if is_rtl { -pan.total_dx } else { pan.total_dx },
                                pan.max_abs_dx,
                            )
                        } else {
                            (pan.total_dy, pan.max_abs_dy)
                        };
                        if excursion <= 2.0 || (cur.started_collapsed && total_delta <= 0.0) {
                            return;
                        }
                        let live_usable = state.with_untracked(|s| s.usable_size());
                        // Stay jump-free even if the container resizes mid-drag, with pure 1:1 tracking.
                        let base_px = if (live_usable - cur.start_usable_px).abs() > 0.5
                            && live_usable > 0.0
                        {
                            cur.start_ratio * live_usable
                        } else {
                            cur.start_primary_px
                        };
                        let target_px = base_px + total_delta;
                        let prev = state.with_untracked(|s| s.primary_px());
                        let next = state.with_mut(|s| s.set_primary_px(target_px));
                        if (next - prev).abs() > 1e-3 {
                            report();
                        }
                    }
                    PanPhase::End => {
                        let cur = drag.get();
                        let is_horiz = untrack(|| orientation.get()) == Orientation::Horizontal;
                        let excursion = if is_horiz {
                            pan.max_abs_dx
                        } else {
                            pan.max_abs_dy
                        };
                        if excursion > 2.0
                            && !pan.alt
                            && untrack(|| snap_points.get())
                            && !state.with_untracked(|s| s.is_collapsed())
                        {
                            let tolerance_px = untrack(|| snap_tolerance_px.get());
                            if state.with_mut(|s| s.snap_to_nearest_point(tolerance_px)) {
                                report();
                            }
                        }
                        drag.set(SplitDragMeta {
                            suppress_next_press: excursion > 2.0,
                            ..cur
                        });
                    }
                    PanPhase::Cancel => drag.set(SplitDragMeta::default()),
                })
                .on_press(move |cx| {
                    let cur = drag.get();
                    if cur.suppress_next_press {
                        let mut next = cur;
                        next.suppress_next_press = false;
                        drag.set(next);
                        return;
                    }
                    if untrack(|| collapsible.get()) {
                        state.with_mut(|s| {
                            let _ = s.toggle_collapse();
                        });
                        report();
                    } else if cx.event().click_count() >= 2
                        && state.with_mut(SplitPaneState::reset_to_default)
                    {
                        report();
                    }
                })
                .on_key(InteractionEvent::KeyDown, move |cx| {
                    let step = untrack(|| keyboard_step_px.get());
                    let is_horiz = untrack(|| orientation.get()) == Orientation::Horizontal;
                    let is_rtl = untrack(|| use_is_rtl(None));
                    let raw_key = cx.event().key();
                    let logical_key = if is_horiz && is_rtl {
                        match raw_key {
                            "ArrowRight" => "ArrowLeft",
                            "ArrowLeft" => "ArrowRight",
                            other => other,
                        }
                    } else {
                        raw_key
                    };
                    let shift = cx.event().shift();
                    let changed = if shift && untrack(|| snap_points.get()) {
                        match (is_horiz, logical_key) {
                            (true, "ArrowRight") | (false, "ArrowDown") => {
                                state.with_mut(|s| s.step_snap_point(true))
                            }
                            (true, "ArrowLeft") | (false, "ArrowUp") => {
                                state.with_mut(|s| s.step_snap_point(false))
                            }
                            _ => state.with_mut(|s| s.handle_key(logical_key, step)),
                        }
                    } else {
                        state.with_mut(|s| s.handle_key(logical_key, step))
                    };
                    if changed {
                        report();
                    }
                }),
        )
        .child(
            Node::new()
                .test_id(secondary_id)
                .style(move || {
                    let is_horiz = orientation.get() == Orientation::Horizontal;
                    let secondary_ratio = (1.0 - state.with(|s| s.primary_ratio())).max(0.0);
                    if is_horiz {
                        TypedStyle::new()
                            .flex_basis_px(0.0)
                            .flex_grow(secondary_ratio)
                            .flex_shrink(1.0)
                            .min_width_px(0.0)
                            .overflow_mode(Overflow::Hidden)
                    } else {
                        TypedStyle::new()
                            .width_pct(100.0)
                            .flex_basis_px(0.0)
                            .flex_grow(secondary_ratio)
                            .flex_shrink(1.0)
                            .min_height_px(0.0)
                            .overflow_mode(Overflow::Hidden)
                    }
                })
                .child(secondary),
        )
}
