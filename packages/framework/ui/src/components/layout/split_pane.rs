//! Resizable horizontal and vertical [`SplitPane`] component backed by [`SplitPaneState`]
//! with responsive proportional flex sizing, drift-free pointer-captured dragging,
//! collapse/restore memory, and accessible keyboard (`Arrow`/`Home`/`End`/`Enter`/`Space`)
//! separator resizing.

use nativeview_abi::{FlexAlign, FlexJustify, InteractionEvent};
use nativeview_reactive::{create_effect, untrack, Callback, LocalSignal, StoredValue};
use nativeview_style::TypedStyle;
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::{AriaOrientation, AriaRole, CursorKind, Overflow};
use nativeview_view::{
    component, AnyView, AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, View,
};

use crate::components::interactive::{hover_bg, use_instance_id, InteractionProps};
pub use crate::components::split_pane_state::{SplitBound, SplitPaneState};
use crate::focus::Orientation;
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle};
use crate::theme::use_theme;

#[derive(Default, Clone, Copy)]
struct SplitDragState {
    dragging: bool,
    start_axis_pos: f32,
    start_primary_px: f32,
    started_collapsed: bool,
    max_excursion: f32,
    suppress_next_press: bool,
}

/// Accessible resizable horizontal or vertical split-pane component with a keyboard-focusable
/// `separator` divider (`ArrowLeft`/`ArrowRight` or `ArrowUp`/`ArrowDown`, `Home`, `End`,
/// `Enter`/`Space` collapse toggle).
#[component]
#[allow(clippy::too_many_arguments)]
pub fn SplitPane(
    #[prop(default = Orientation::Horizontal)] orientation: Prop<Orientation>,
    #[prop(default = 0.5)] initial_ratio: f32,
    #[prop(default = 800.0)] container_size: Prop<f32>,
    #[prop(default = 6.0)] divider_size: Prop<f32>,
    #[prop(default = SplitBound::Pixels(80.0))] min_primary: Prop<SplitBound>,
    #[prop(default)] max_primary: OptProp<SplitBound>,
    #[prop(default = SplitBound::Pixels(80.0))] min_secondary: Prop<SplitBound>,
    #[prop(default = 24.0)] keyboard_step_px: Prop<f32>,
    #[prop(default = true)] collapsible: Prop<bool>,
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
    let a11y_copy = accessibility_label.into_copy();
    let nv_style = nv_style.into_copy();

    let tid_str = untrack(|| test_id.get()).map(std::borrow::Cow::into_owned);
    let base_id = use_instance_id("nv-split-pane", tid_str.as_deref());
    let drag = StoredValue::new(SplitDragState::default());

    let state = LocalSignal::new(untrack(|| {
        let mut s = SplitPaneState::new(orientation.get(), container_size.get(), initial_ratio)
            .with_divider_size(divider_size.get())
            .with_min_primary(min_primary.get())
            .with_min_secondary(min_secondary.get())
            .with_collapsible(collapsible.get());
        if let Some(max_p) = max_primary.get() {
            s = s.with_max_primary(max_p);
        }
        s
    }));

    create_effect(move || {
        let o = orientation.get();
        let cs = container_size.get();
        let ds = divider_size.get();
        let min_p = min_primary.get();
        let max_p = max_primary.get();
        let min_s = min_secondary.get();
        let col = collapsible.get();
        state.with_mut(|s| {
            s.sync_config(o, cs, ds, min_p, max_p, min_s, col);
        });
    });

    let primary_id = format!("{base_id}-primary");
    let divider_id = format!("{base_id}-divider");
    let secondary_id = format!("{base_id}-secondary");

    let collapsed_data_mod = crate::components::html_tables::html_data_attrs_mod(move || {
        let collapsed = state.with(|s| s.is_collapsed());
        vec![(
            "collapsed".to_owned(),
            if collapsed { "true" } else { "false" }.to_owned(),
        )]
    });

    Node::new()
        .test_id(base_id)
        .with(with)
        .style(move || {
            let is_horiz = orientation.get() == Orientation::Horizontal;
            let cs = container_size.get();
            (if is_horiz {
                TypedStyle::new()
                    .flex_row()
                    .width_px(cs)
                    .height_pct(100.0)
            } else {
                TypedStyle::new()
                    .flex_col()
                    .width_pct(100.0)
                    .height_px(cs)
            })
            .merge_opt(nv_style.get().as_ref())
        })
        .child(
            Node::new()
                .test_id(primary_id)
                .with(collapsed_data_mod)
                .style(move || {
                    let is_horiz = orientation.get() == Orientation::Horizontal;
                    let (primary_ratio, is_collapsed) =
                        state.with(|s| (s.primary_ratio(), s.is_collapsed()));
                    if is_horiz {
                        if is_collapsed {
                            TypedStyle::new()
                                .width_px(0.0)
                                .min_width_px(0.0)
                                .flex_grow(0.0)
                                .flex_shrink(0.0)
                                .height_pct(100.0)
                                .overflow_mode(Overflow::Hidden)
                        } else {
                            TypedStyle::new()
                                .flex_basis_px(0.0)
                                .flex_grow(primary_ratio)
                                .flex_shrink(1.0)
                                .min_width_px(0.0)
                                .height_pct(100.0)
                                .overflow_mode(Overflow::Hidden)
                        }
                    } else if is_collapsed {
                        TypedStyle::new()
                            .width_pct(100.0)
                            .height_px(0.0)
                            .min_height_px(0.0)
                            .flex_grow(0.0)
                            .flex_shrink(0.0)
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
                        TypedStyle::new()
                            .width_px(ds)
                            .flex_shrink(0.0)
                            .height_pct(100.0)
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
                .on_pointer(InteractionEvent::PointerDown, move |cx| {
                    let ev = cx.event();
                    if ev.pointer_button() == 0 {
                        let is_horiz = untrack(|| orientation.get()) == Orientation::Horizontal;
                        let axis = if is_horiz { ev.x() } else { ev.y() };
                        let (start_px, was_collapsed) =
                            state.with_untracked(|s| (s.primary_px(), s.is_collapsed()));
                        drag.set(SplitDragState {
                            dragging: true,
                            start_axis_pos: axis,
                            start_primary_px: start_px,
                            started_collapsed: was_collapsed,
                            max_excursion: 0.0,
                            suppress_next_press: false,
                        });
                    }
                })
                .on_pointer(InteractionEvent::PointerMove, move |cx| {
                    let cur = drag.get();
                    if !cur.dragging {
                        return;
                    }
                    let ev = cx.event();
                    if !ev.is_capture() && (ev.pointer_buttons() & 1) == 0 {
                        drag.set(SplitDragState::default());
                        return;
                    }
                    let is_horiz = untrack(|| orientation.get()) == Orientation::Horizontal;
                    let axis = if is_horiz { ev.x() } else { ev.y() };
                    let total_delta = axis - cur.start_axis_pos;
                    let next_max_excursion = cur.max_excursion.max(total_delta.abs());
                    drag.set(SplitDragState {
                        dragging: true,
                        start_axis_pos: cur.start_axis_pos,
                        start_primary_px: cur.start_primary_px,
                        started_collapsed: cur.started_collapsed,
                        max_excursion: next_max_excursion,
                        suppress_next_press: false,
                    });
                    if next_max_excursion <= 2.0 || (cur.started_collapsed && total_delta <= 0.0) {
                        return;
                    }
                    let target_px = cur.start_primary_px + total_delta;
                    let prev = state.with_untracked(|s| s.primary_px());
                    let next = state.with_mut(|s| s.set_primary_px(target_px));
                    if (next - prev).abs() > 1e-3
                        && let Some(handler) = on_change
                    {
                        let ratio = state.with_untracked(|s| s.primary_ratio());
                        let _ = handler.try_call(ratio);
                    }
                })
                .on_pointer(InteractionEvent::PointerUp, move |cx| {
                    if cx.event().pointer_button() != 0 {
                        return;
                    }
                    let cur = drag.get();
                    if cur.dragging {
                        drag.set(SplitDragState {
                            dragging: false,
                            start_axis_pos: cur.start_axis_pos,
                            start_primary_px: cur.start_primary_px,
                            started_collapsed: cur.started_collapsed,
                            max_excursion: cur.max_excursion,
                            suppress_next_press: cur.max_excursion > 2.0,
                        });
                    }
                })
                .on_pointer(InteractionEvent::PointerCancel, move |_| {
                    drag.set(SplitDragState::default());
                })
                .on_press(move |_| {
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
                        if let Some(handler) = on_change {
                            let ratio = state.with_untracked(|s| s.primary_ratio());
                            let _ = handler.try_call(ratio);
                        }
                    }
                })
                .on_key(InteractionEvent::KeyDown, move |cx| {
                    let step = untrack(|| keyboard_step_px.get());
                    let key = cx.event().key().to_owned();
                    let changed = state.with_mut(|s| s.handle_key(&key, step));
                    if changed
                        && let Some(handler) = on_change
                    {
                        let ratio = state.with_untracked(|s| s.primary_ratio());
                        let _ = handler.try_call(ratio);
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
                            .height_pct(100.0)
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
