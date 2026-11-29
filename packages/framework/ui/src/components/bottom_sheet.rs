//! Multi-snap-point, velocity-aware, drag-to-dismiss [`BottomSheet`] RSX component backed by
//! [`BottomSheetState`], top-layer `<dialog>` + `OverlayLayer::Modal`, and pointer-captured drag
//! handle snapping.

use dioxus_core::{use_hook, EventHandler};
use dioxus_core_macro::Props;
use dioxus_signals::CopyValue;
use nve_abi::{ColorRgba, FlexAlign, FlexJustify};
use nve_dioxus::prelude::*;

pub use crate::components::bottom_sheet_state::{
    BottomSheetState, DragHandoff, SheetDetent, SheetSnapOutcome,
};
use crate::components::html_tables::OverlaySpec;
use crate::components::interactive::{active_bg, hover_bg, monotonic_now_ms, use_instance_id};
use crate::components::overlay_close::use_close_latch;
use crate::shortcuts::ModalShortcutScope;
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle, TypedTextStyle};
use crate::theme::{use_theme, Layer};

#[derive(Default, Clone, Copy)]
struct SheetDragState {
    dragging: bool,
    start_y: f32,
    start_fraction: f32,
    last_y: f32,
    last_ms: f64,
    velocity_px_per_sec: f32,
}

/// Accessible multi-detent bottom sheet component rendered in the top layer (`<dialog>` +
/// `OverlayLayer::Modal`) with pointer-captured velocity drag handle, backdrop dismissal,
/// keyboard handle controls, and inner scroll tracking.
#[component]
pub fn BottomSheet(
    open: bool,
    #[props(default = vec![SheetDetent::Peek, SheetDetent::Half, SheetDetent::Full])]
    detents: Vec<SheetDetent>,
    #[props(default = 1)] initial_detent: usize,
    #[props(default = 800.0)] viewport_height: f32,
    #[props(default = true)] dismissible: bool,
    #[props(default)] title: Option<String>,
    #[props(default)] on_dismiss: Option<EventHandler<()>>,
    #[props(default)] on_detent_change: Option<EventHandler<SheetDetent>>,
    #[props(default)] test_id: Option<String>,
    #[props(default)] nve_style: Option<TypedStyle>,
    children: Element,
) -> Element {
    let theme = use_theme();
    let base_id = use_instance_id("nve-bottom-sheet", test_id.as_deref());
    let mut inner_scroll_top = use_signal(|| 0.0f32);
    let mut drag = use_hook(|| CopyValue::new(SheetDragState::default()));
    let mut state = use_signal(|| {
        BottomSheetState::new(detents.clone(), initial_detent, viewport_height)
            .with_dismissible(dismissible)
            .with_open(open)
    });
    let latch = use_close_latch(open);

    state
        .write_unchecked()
        .sync_config(&detents, viewport_height, dismissible);

    if latch.opened {
        state.write_unchecked().open_at(initial_detent);
        *inner_scroll_top.write_unchecked() = 0.0;
        drag.set(SheetDragState::default());
    } else if latch.closed {
        let mut s = state.write_unchecked();
        s.open = false;
        s.dragging = false;
        drag.set(SheetDragState::default());
    }

    if !open {
        return rsx! {};
    }

    let handle_id = format!("{base_id}-handle");
    let scroll_id = format!("{base_id}-scroll");
    let title_id = title.as_ref().map(|_| format!("{base_id}-title"));

    let (sheet_h, frac, min_pct, max_pct, cur_pct) = {
        let s = state.read();
        (
            s.sheet_height_px(),
            s.height_fraction(),
            (s.min_fraction() * 100.0).round() as i32,
            (s.max_fraction() * 100.0).round() as i32,
            (s.height_fraction() * 100.0).round() as i32,
        )
    };

    let sheet_style = TypedStyle::new()
        .position_fixed()
        .inset_bottom_px(0.0)
        .inset_left_px(0.0)
        .inset_right_px(0.0)
        .width_pct(100.0)
        .height_px(sheet_h)
        .flex_col()
        .padding(theme.spacing.lg)
        .gap(theme.spacing.md)
        .z_index(Layer::Modal.z() + 1)
        .surface(TypedSurfaceStyle {
            background: theme.surface.overlay,
            border_width: if theme.is_high_contrast() { 2.0 } else { 1.0 },
            border_color: theme.border.default,
            border_radius: theme.radius.lg,
            opacity: 1.0,
            box_shadow: theme.elevation.overlay,
        })
        .merge_opt(nve_style.as_ref());

    let handle_hover = hover_bg(&theme, ColorRgba::TRANSPARENT);
    let handle_active = active_bg(&theme, ColorRgba::TRANSPARENT);
    let focus_border = theme.border.focus;
    let handle_wrap_style = TypedStyle::new()
        .width_pct(100.0)
        .padding_xy(0.0, theme.spacing.xs)
        .justify_content(FlexJustify::Center)
        .align_items(FlexAlign::Center)
        .radius(theme.radius.sm)
        .capture_on_primary_down()
        .cursor(CursorKind::Grab)
        .on_hover_with(|p| p.bg(handle_hover))
        .on_active_with(|p| p.bg(handle_active).cursor(CursorKind::Grabbing))
        .on_focus_visible_with(|p| p.border(2.0, focus_border));

    let handle_bar_style = TypedStyle::new()
        .width_px(44.0)
        .height_px(4.0)
        .surface(TypedSurfaceStyle {
            background: theme.border.strong,
            border_width: 0.0,
            border_color: ColorRgba::TRANSPARENT,
            border_radius: theme.radius.full,
            opacity: 1.0,
            box_shadow: None,
        });

    let title_style = TypedStyle::new()
        .min_width_px(0.0)
        .overflow_wrap(OverflowWrap::BreakWord)
        .line_height_ratio(theme.typography.title.line_height)
        .text_style(TypedTextStyle {
            color: theme.text.primary,
            font_size: theme.typography.title.size,
            font_weight: 700,
            text_align: TextAlign::Left,
            opacity: 1.0,
        });

    let scroll_style = TypedStyle::new()
        .flex_grow(1.0)
        .flex_shrink(1.0)
        .min_height_px(0.0)
        .width_pct(100.0)
        .overflow_mode(Overflow::Scroll);

    let closedby = if dismissible { "any" } else { "none" };
    let sheet_table = super::html_tables::html_dialog_table(
        open,
        closedby.to_owned(),
        OverlaySpec::modal(open, dismissible),
        vec![("detent-fraction".to_owned(), format!("{frac:.2}"))],
    );

    let emit_dismiss = move || {
        if !latch.is_open() {
            return;
        }
        let _ = latch.close(None);
        let mut st = state;
        let _ = st.write().dismiss();
        if let Some(handler) = on_dismiss {
            handler.call(());
        }
    };

    let apply_outcome = move |outcome: SheetSnapOutcome| match outcome {
        SheetSnapOutcome::Snapped { detent, .. } => {
            if let Some(handler) = on_detent_change {
                handler.call(detent);
            }
        }
        SheetSnapOutcome::Dismissed => emit_dismiss(),
    };

    rsx! {
        ModalShortcutScope {
            open,
            close_on_escape: dismissible,
            on_escape: move |()| {
                if dismissible {
                    emit_dismiss();
                }
            },
            view {
            id: "{base_id}",
            test_id: "{base_id}",
            nve_table: sheet_table,
            accessibility_role: "dialog",
            aria_modal: "true",
            aria_labelledby: title_id.clone(),
            tab_index: -1,
            nve_style: sheet_style,
            onpress: move |ev: PressEvent| ev.stop_propagation(),
            onclose: move |_: CustomEvent| {
                if dismissible {
                    emit_dismiss();
                }
            },
            onkeydown: move |ev: KeyEvent| {
                if dismissible && matches!(ev.data().key.as_str(), "Escape" | "Esc") {
                    ev.stop_propagation();
                    emit_dismiss();
                }
            },
            pressable {
                test_id: "{handle_id}",
                accessibility_role: "slider",
                accessibility_label: "Sheet height",
                aria_valuenow: "{cur_pct}",
                aria_valuemin: "{min_pct}",
                aria_valuemax: "{max_pct}",
                tab_index: 0,
                nve_style: handle_wrap_style,
                onpointerdown: move |ev: PointerEvent| {
                    let d = ev.data();
                    if d.button == 0 {
                        let start_frac = state.peek().height_fraction();
                        drag.set(SheetDragState {
                            dragging: true,
                            start_y: d.y,
                            start_fraction: start_frac,
                            last_y: d.y,
                            last_ms: monotonic_now_ms(),
                            velocity_px_per_sec: 0.0,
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
                        drag.set(SheetDragState::default());
                        let outcome = state.write().end_drag(0.0);
                        apply_outcome(outcome);
                        return;
                    }
                    let dy = d.y - cur.last_y;
                    let total_dy = d.y - cur.start_y;
                    let now = monotonic_now_ms();
                    let dt_s = ((now - cur.last_ms) * 0.001).max(0.008) as f32;
                    let vel = if dy.abs() > 1e-3 {
                        dy / dt_s
                    } else {
                        cur.velocity_px_per_sec
                    };
                    drag.set(SheetDragState {
                        dragging: true,
                        start_y: cur.start_y,
                        start_fraction: cur.start_fraction,
                        last_y: d.y,
                        last_ms: now,
                        velocity_px_per_sec: vel,
                    });
                    if dy.abs() > 1e-3 {
                        let _ = state.write().set_drag_from_start(
                            cur.start_fraction,
                            total_dy,
                            inner_scroll_top(),
                        );
                    }
                },
                onpointerup: move |ev: PointerEvent| {
                    if ev.data().button != 0 {
                        return;
                    }
                    let cur = *drag.peek();
                    if cur.dragging {
                        drag.set(SheetDragState::default());
                        let idle_ms = (monotonic_now_ms() - cur.last_ms).max(0.0);
                        let release_vel = if idle_ms > 100.0 {
                            0.0
                        } else {
                            cur.velocity_px_per_sec
                        };
                        let outcome = state.write().end_drag(release_vel);
                        apply_outcome(outcome);
                    }
                },
                onpointercancel: move |_: PointerEvent| {
                    if drag.peek().dragging {
                        drag.set(SheetDragState::default());
                        let outcome = state.write().end_drag(0.0);
                        apply_outcome(outcome);
                    }
                },
                onsetnumericvalue: move |ev: CustomEvent| {
                    if let Some(pct) = ev.data().as_f64()
                        && let Some(outcome) = state.write().set_value_percent(pct)
                    {
                        apply_outcome(outcome);
                    }
                },
                onkeydown: move |ev: KeyEvent| {
                    let outcome = state.write().handle_key(ev.data().key.as_str());
                    if let Some(outcome) = outcome {
                        ev.stop_propagation();
                        apply_outcome(outcome);
                    }
                },
                view {
                    nve_style: handle_bar_style,
                }
            }
            if let Some(ref heading) = title {
                text {
                    id: title_id.clone(),
                    test_id: title_id.clone(),
                    nve_style: title_style,
                    "{heading}"
                }
            }
            scrollview {
                test_id: "{scroll_id}",
                nve_style: scroll_style,
                onscroll: move |ev: ScrollEvent| {
                    inner_scroll_top.set(ev.data().y.max(0.0));
                },
                {children}
            }
        }
        }
    }
}
