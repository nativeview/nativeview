//! Resizable horizontal and vertical [`SplitPane`] component backed by [`SplitPaneState`]
//! with responsive proportional flex sizing, drift-free pointer-captured dragging,
//! collapse/restore memory, and accessible keyboard (`Arrow`/`Home`/`End`/`Enter`/`Space`)
//! separator resizing.

use dioxus_core::{use_hook, EventHandler};
use dioxus_core_macro::Props;
use dioxus_signals::CopyValue;
use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_dioxus::prelude::*;

use crate::components::interactive::{hover_bg, use_instance_id};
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
pub fn SplitPane(
    #[props(default = Orientation::Horizontal)] orientation: Orientation,
    #[props(default = 0.5)] initial_ratio: f32,
    #[props(default = 800.0)] container_size: f32,
    #[props(default = 6.0)] divider_size: f32,
    #[props(default = SplitBound::Pixels(80.0))] min_primary: SplitBound,
    #[props(default)] max_primary: Option<SplitBound>,
    #[props(default = SplitBound::Pixels(80.0))] min_secondary: SplitBound,
    #[props(default = 24.0)] keyboard_step_px: f32,
    #[props(default = true)] collapsible: bool,
    #[props(default)] on_change: Option<EventHandler<f32>>,
    #[props(default)] accessibility_label: Option<String>,
    #[props(default)] test_id: Option<String>,
    #[props(default)] nv_style: Option<TypedStyle>,
    primary: Element,
    secondary: Element,
) -> Element {
    let theme = use_theme();
    let base_id = use_instance_id("nv-split-pane", test_id.as_deref());
    let mut drag = use_hook(|| CopyValue::new(SplitDragState::default()));
    let mut state = use_signal(|| {
        let mut s = SplitPaneState::new(orientation, container_size, initial_ratio)
            .with_divider_size(divider_size)
            .with_min_primary(min_primary)
            .with_min_secondary(min_secondary)
            .with_collapsible(collapsible);
        if let Some(max_p) = max_primary {
            s = s.with_max_primary(max_p);
        }
        s
    });

    state.write_unchecked().sync_config(
        orientation,
        container_size,
        divider_size,
        min_primary,
        max_primary,
        min_secondary,
        collapsible,
    );

    let primary_id = format!("{base_id}-primary");
    let divider_id = format!("{base_id}-divider");
    let secondary_id = format!("{base_id}-secondary");

    let (primary_ratio, val_now, val_min, val_max, is_collapsed) = {
        let s = state.read();
        (
            s.primary_ratio(),
            s.aria_value_now(),
            s.aria_value_min(),
            s.aria_value_max(),
            s.is_collapsed(),
        )
    };
    let secondary_ratio = (1.0 - primary_ratio).max(0.0);

    let is_horiz = orientation == Orientation::Horizontal;
    // WAI-ARIA: separator orientation describes the divider bar itself (vertical bar splits left/right).
    let aria_orientation = if is_horiz { "vertical" } else { "horizontal" };
    let a11y_label = accessibility_label.unwrap_or_else(|| "Resize split pane".to_owned());

    let root_style = (if is_horiz {
        TypedStyle::new()
            .flex_row()
            .width_px(container_size)
            .height_pct(100.0)
    } else {
        TypedStyle::new()
            .flex_col()
            .width_pct(100.0)
            .height_px(container_size)
    })
    .merge_opt(nv_style.as_ref());

    // Proportional flex sizing preserves exact pixel widths for fixed `container_size` while
    // scaling cleanly without horizontal clipping when parents override `width_pct(100.0)`.
    let primary_style = if is_horiz {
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
    };

    let secondary_style = if is_horiz {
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
    };

    let divider_base = if is_horiz {
        TypedStyle::new()
            .width_px(divider_size)
            .flex_shrink(0.0)
            .height_pct(100.0)
    } else {
        TypedStyle::new()
            .width_pct(100.0)
            .height_px(divider_size)
            .flex_shrink(0.0)
    };
    let divider_hover = hover_bg(&theme, theme.border.strong);
    let divider_active = theme.border.focus;
    let divider_style = divider_base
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
        .on_focus_visible_with(|p| p.bg(divider_active).border(2.0, divider_active));

    let collapsed_attr = if is_collapsed { "true" } else { "false" };

    rsx! {
        view {
            test_id: "{base_id}",
            nv_style: root_style,
            view {
                test_id: "{primary_id}",
                nv_table: crate::components::html_tables::html_data_attrs(vec![("collapsed".to_owned(), collapsed_attr.to_owned())]),
                nv_style: primary_style,
                {primary}
            }
            pressable {
                test_id: "{divider_id}",
                accessibility_role: "separator",
                accessibility_label: "{a11y_label}",
                aria_orientation: "{aria_orientation}",
                aria_valuenow: "{val_now}",
                aria_valuemin: "{val_min}",
                aria_valuemax: "{val_max}",
                tab_index: 0,
                nv_style: divider_style,
                onpointerdown: move |ev: PointerEvent| {
                    let d = ev.data();
                    if d.button == 0 {
                        let axis = if is_horiz { d.x } else { d.y };
                        let (start_px, was_collapsed) = {
                            let s = state.peek();
                            (s.primary_px(), s.is_collapsed())
                        };
                        drag.set(SplitDragState {
                            dragging: true,
                            start_axis_pos: axis,
                            start_primary_px: start_px,
                            started_collapsed: was_collapsed,
                            max_excursion: 0.0,
                            suppress_next_press: false,
                        });
                    }
                },
                onpointermove: move |ev: PointerEvent| {
                    let cur = *drag.peek();
                    if !cur.dragging {
                        return;
                    }
                    let d = ev.data();
                    if !d.captured && (d.buttons & 1) == 0 {
                        drag.set(SplitDragState::default());
                        return;
                    }
                    let axis = if is_horiz { d.x } else { d.y };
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
                    let prev = state.peek().primary_px();
                    let next = state.write().set_primary_px(target_px);
                    if (next - prev).abs() > 1e-3 && let Some(handler) = on_change {
                        handler.call(state.read().primary_ratio());
                    }
                },
                onpointerup: move |ev: PointerEvent| {
                    if ev.data().button != 0 {
                        return;
                    }
                    let cur = *drag.peek();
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
                },
                onpointercancel: move |_: PointerEvent| {
                    drag.set(SplitDragState::default());
                },
                onpress: move |_| {
                    if drag.peek().suppress_next_press {
                        let mut next = *drag.peek();
                        next.suppress_next_press = false;
                        drag.set(next);
                        return;
                    }
                    if collapsible {
                        let _ = state.write().toggle_collapse();
                        if let Some(handler) = on_change {
                            handler.call(state.read().primary_ratio());
                        }
                    }
                },
                onkeydown: move |ev: KeyEvent| {
                    let changed = state
                        .write()
                        .handle_key(ev.data().key.as_str(), keyboard_step_px);
                    if changed && let Some(handler) = on_change {
                        handler.call(state.read().primary_ratio());
                    }
                },
            }
            view {
                test_id: "{secondary_id}",
                nv_style: secondary_style,
                {secondary}
            }
        }
    }
}
