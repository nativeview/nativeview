//! Accessible [`Tooltip`] component with `accessibilityRole="tooltip"`, `aria-expanded`,
//! `aria-describedby`, live pointer hover (`onpointerenter`/`onpointerleave`) + focus/blur +
//! `Escape` dismissal, and top-layer `popover="hint"` + `OverlayLayer::Tooltip` anchoring.

use dioxus_core::{use_hook, EventHandler};
use dioxus_core_macro::Props;
use dioxus_signals::CopyValue;
use nve_abi::ColorRgba;
use nve_dioxus::prelude::*;
use nve_tables::tables::OverlayLayer;

use crate::components::html_tables::OverlaySpec;
use crate::components::interactive::use_instance_id;
use crate::components::overlays::resolve_anchored_position;
use crate::positioning::{Placement, PositionOptions, Rect, Size, Viewport};
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle, TypedTextStyle};
use crate::theme::{use_theme, Layer};

/// Coordinates pointer hover and keyboard focus reasons for showing a [`Tooltip`] so pointer leave
/// does not hide an actively focused trigger (and blur does not hide an actively hovered trigger).
#[derive(Default, Clone, Copy)]
struct TooltipTriggerState {
    pointer_over: bool,
    keyboard_focus: bool,
}

/// Accessible tooltip (`accessibilityRole="tooltip"`, `aria-expanded`, `aria-describedby`,
/// pointer hover + keyboard focus + `Escape` dismiss) anchored in the top layer (`popover="hint"` +
/// `OverlayLayer::Tooltip`). Works in both controlled (`open: Some(bool)`) and uncontrolled modes.
#[component]
pub fn Tooltip(
    content: String,
    #[props(default)] open: Option<bool>,
    #[props(default)] on_open_change: Option<EventHandler<bool>>,
    #[props(default)] anchor_rect: Option<Rect>,
    #[props(default)] overlay_size: Option<Size>,
    #[props(default)] viewport: Option<Viewport>,
    #[props(default)] position_options: Option<PositionOptions>,
    #[props(default)] test_id: Option<String>,
    #[props(default)] nve_style: Option<TypedStyle>,
    children: Element,
) -> Element {
    let theme = use_theme();
    let base_id = use_instance_id("nve-tooltip", test_id.as_deref());
    let mut trigger_state = use_hook(|| CopyValue::new(TooltipTriggerState::default()));
    let internal_open = use_signal(|| false);
    let is_open = match open {
        Some(v) => v,
        None => internal_open(),
    };

    let trigger_id = format!("{base_id}-trigger");
    let bubble_id = format!("{base_id}-bubble");

    let default_tip_opts = position_options
        .unwrap_or_else(|| PositionOptions::new(Placement::Top).with_offset(6.0));
    let est_scale = theme.text_scale.clamp(1.0, 3.0);
    let computed = resolve_anchored_position(
        anchor_rect,
        overlay_size,
        viewport,
        Some(default_tip_opts.clone()),
        Size::new(160.0 * est_scale, 32.0 * est_scale),
    );

    let wrap_style = TypedStyle::new()
        .flex_col()
        .gap(theme.spacing.xs)
        .merge_opt(nve_style.as_ref());

    let focus_border = theme.border.focus;
    let trigger_style = TypedStyle::new()
        .cursor(CursorKind::Pointer)
        .radius(theme.radius.md)
        .on_focus_visible_with(|p| p.border(2.0, focus_border));

    let mut tip_style = TypedStyle::new()
        .max_width_px(320.0)
        .overflow_wrap(OverflowWrap::BreakWord)
        .padding_xy(theme.spacing.sm, theme.spacing.xs)
        .z_index(Layer::Tooltip.z())
        .surface(TypedSurfaceStyle {
            background: theme.text.primary,
            border_width: if theme.is_high_contrast() { 1.0 } else { 0.0 },
            border_color: if theme.is_high_contrast() {
                theme.border.default
            } else {
                ColorRgba::TRANSPARENT
            },
            border_radius: theme.radius.sm,
            opacity: 1.0,
            box_shadow: theme.elevation.overlay,
        });
    if let Some(pos) = computed {
        if let Some(mw) = pos.max_width {
            tip_style = tip_style.max_width_px(mw);
        }
        if let Some(mh) = pos.max_height {
            tip_style = tip_style.max_height_px(mh);
        }
    }

    let pos_placement = computed
        .map(|p| p.placement.to_string())
        .unwrap_or_else(|| default_tip_opts.placement.to_string());
    let pos_x = computed.map(|p| format!("{:.2}", p.x));
    let pos_y = computed.map(|p| format!("{:.2}", p.y));
    let pos_flipped = computed.map(|p| if p.flipped { "true" } else { "false" }.to_owned());
    let pos_shifted = computed.map(|p| if p.shifted { "true" } else { "false" }.to_owned());
    let pos_arrow_x = computed.and_then(|p| p.arrow_x).map(|v| format!("{v:.2}"));
    let pos_arrow_y = computed.and_then(|p| p.arrow_y).map(|v| format!("{v:.2}"));

    let tip_text_style = TypedStyle::new()
        .min_width_px(0.0)
        .overflow_wrap(OverflowWrap::BreakWord)
        .line_height_ratio(theme.typography.caption.line_height)
        .text_style(TypedTextStyle {
            color: theme.surface.base,
            font_size: theme.typography.caption.size,
            font_weight: 500,
            text_align: TextAlign::Left,
            opacity: 1.0,
        });

    let aria_expanded = if is_open { "true" } else { "false" };
    let described_by = if is_open {
        Some(bubble_id.clone())
    } else {
        None
    };

    let set_open = move |next: bool| {
        let cur = open.unwrap_or_else(|| *internal_open.peek());
        if cur == next {
            return;
        }
        if open.is_none() {
            let mut sig = internal_open;
            sig.set(next);
        }
        if let Some(handler) = on_open_change {
            handler.call(next);
        }
    };

    let sync_trigger = move |next_state: TooltipTriggerState| {
        let mut ts = trigger_state;
        ts.set(next_state);
        set_open(next_state.pointer_over || next_state.keyboard_focus);
    };

    rsx! {
        view {
            test_id: "{base_id}",
            nve_style: wrap_style,
            pressable {
                id: "{trigger_id}",
                test_id: "{trigger_id}",
                tab_index: 0,
                aria_expanded: "{aria_expanded}",
                aria_describedby: described_by,
                nve_style: trigger_style,
                onpointerenter: move |_| {
                    let mut st = *trigger_state.peek();
                    st.pointer_over = true;
                    sync_trigger(st);
                },
                onpointerleave: move |_| {
                    let mut st = *trigger_state.peek();
                    st.pointer_over = false;
                    sync_trigger(st);
                },
                onfocus: move |_| {
                    let mut st = *trigger_state.peek();
                    st.keyboard_focus = true;
                    sync_trigger(st);
                },
                onblur: move |_| {
                    let mut st = *trigger_state.peek();
                    st.keyboard_focus = false;
                    sync_trigger(st);
                },
                onkeydown: move |ev: KeyEvent| {
                    let data = ev.data();
                    let cur_open = open.unwrap_or_else(|| *internal_open.peek());
                    if cur_open && matches!(data.key.as_str(), "Escape" | "Esc") {
                        ev.stop_propagation();
                        trigger_state.set(TooltipTriggerState::default());
                        set_open(false);
                    }
                },
                {children}
            }
            if is_open {
                {
                    let mut tip_data = vec![("placement".to_owned(), pos_placement)];
                    if let Some(ref x) = pos_x { tip_data.push(("x".to_owned(), x.clone())); }
                    if let Some(ref y) = pos_y { tip_data.push(("y".to_owned(), y.clone())); }
                    if let Some(ref f) = pos_flipped { tip_data.push(("flipped".to_owned(), f.clone())); }
                    if let Some(ref s) = pos_shifted { tip_data.push(("shifted".to_owned(), s.clone())); }
                    if let Some(ref ax) = pos_arrow_x { tip_data.push(("arrow-x".to_owned(), ax.clone())); }
                    if let Some(ref ay) = pos_arrow_y { tip_data.push(("arrow-y".to_owned(), ay.clone())); }
                    let tip_table = super::html_tables::html_popover_table(
                        "hint".to_owned(),
                        true,
                        OverlaySpec::anchored(
                            OverlayLayer::Tooltip,
                            trigger_id.clone(),
                            true,
                            default_tip_opts,
                        ),
                        tip_data,
                    );
                    rsx! {
                        view {
                            id: "{bubble_id}",
                            test_id: "{bubble_id}",
                            accessibility_role: "tooltip",
                            nve_table: tip_table,
                            nve_style: tip_style,
                            onclose: move |_: CustomEvent| {
                                trigger_state.set(TooltipTriggerState::default());
                                set_open(false);
                            },
                            text {
                                nve_style: tip_text_style,
                                "{content}"
                            }
                        }
                    }
                }
            }
        }
    }
}
