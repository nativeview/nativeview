//! Action and display components: [`Button`], [`IconButton`], and [`Badge`].

use dioxus_core::EventHandler;
use dioxus_core_macro::Props;
use nve_abi::{FlexAlign, FlexJustify};
use nve_dioxus::prelude::*;

use crate::components::interactive::with_pressable_states;
use crate::components::roles::{badge_colors, button_colors, ControlColors};
use crate::components::tooltip::{
    apply_tooltip_disabled_pointer_events, merge_aria_describedby, use_tooltip_trigger,
};
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle, TypedTextStyle};
use crate::theme::{use_theme, Theme};

/// Visual hierarchy variants for [`Button`] and [`IconButton`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ButtonVariant {
    #[default]
    Primary,
    Secondary,
    Ghost,
    Destructive,
    Outline,
}

/// Control sizing tokens for [`Button`] and [`IconButton`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ButtonSize {
    Sm,
    #[default]
    Md,
    Lg,
}

/// Semantic status tone for [`Badge`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BadgeVariant {
    #[default]
    Neutral,
    Accent,
    Success,
    Warning,
    Danger,
}

fn button_metrics(theme: &Theme, size: ButtonSize) -> (f32, f32, f32, f32, f32) {
    let pad_scale = match theme.density {
        crate::UiDensity::Comfortable => 1.0,
        crate::UiDensity::Compact => 0.8,
        crate::UiDensity::Spacious => 1.15,
    };
    match size {
        ButtonSize::Sm => (
            theme.scaled_control_px(30.0 * pad_scale),
            theme.spacing.sm,
            theme.spacing.xs,
            theme.typography.ui.size,
            theme.typography.ui.line_height,
        ),
        ButtonSize::Md => (
            theme.scaled_control_px(38.0 * pad_scale),
            theme.spacing.lg,
            theme.spacing.sm,
            theme.typography.body.size,
            theme.typography.body.line_height,
        ),
        ButtonSize::Lg => (
            theme.scaled_control_px(46.0 * pad_scale),
            theme.spacing.xl,
            theme.spacing.md,
            theme.typography.title.size,
            theme.typography.title.line_height,
        ),
    }
}

/// Accessible button supporting 5 variants, 3 sizes, loading/disabled guards, focus ring,
/// and `Enter`/`Space` keyboard activation.
#[component]
pub fn Button(
    #[props(default)] variant: ButtonVariant,
    #[props(default)] size: ButtonSize,
    #[props(default)] loading: bool,
    #[props(default)] disabled: bool,
    #[props(default)] on_press: Option<EventHandler<()>>,
    #[props(default)] accessibility_label: Option<String>,
    #[props(default)] accessibility_hint: Option<String>,
    #[props(default)] aria_expanded: Option<String>,
    #[props(default)] aria_controls: Option<String>,
    #[props(default)] aria_describedby: Option<String>,
    #[props(default)] id: Option<String>,
    #[props(default)] button_type: Option<String>,
    #[props(default)] name: Option<String>,
    #[props(default)] value: Option<String>,
    #[props(default)] command: Option<String>,
    #[props(default)] commandfor: Option<String>,
    #[props(default)] popovertarget: Option<String>,
    #[props(default)] popovertargetaction: Option<String>,
    #[props(default)] test_id: Option<String>,
    #[props(default)] nve_style: Option<TypedStyle>,
    children: Element,
) -> Element {
    let theme = use_theme();
    let blocked = disabled || loading;

    let ControlColors { bg, fg, border_width: bw, border: bc } =
        button_colors(&theme, variant, false, blocked);
    let (min_h, pad_x, pad_y, font_size, line_height) = button_metrics(&theme, size);

    let btn_style = with_pressable_states(
        TypedStyle::new()
            .flex_row()
            .justify_content(FlexJustify::Center)
            .align_items(FlexAlign::Center)
            .gap(theme.spacing.xs)
            .min_width_px(0.0)
            .min_height_px(min_h)
            .padding_xy(pad_x, pad_y)
            .surface(TypedSurfaceStyle {
                background: bg,
                border_width: bw,
                border_color: bc,
                border_radius: theme.radius.md,
                opacity: if blocked { 0.5 } else { 1.0 },
                box_shadow: None,
            }),
        &theme,
        bg,
        blocked,
    )
    .merge_opt(nve_style.as_ref());

    let text_style = TypedStyle::new()
        .flex_shrink(1.0)
        .min_width_px(0.0)
        .line_height_ratio(line_height)
        .text_style(TypedTextStyle {
            color: fg,
            font_size,
            font_weight: 600,
            text_align: TextAlign::Center,
            opacity: 1.0,
        });

    let tab_index = if blocked { -1 } else { 0 };
    let html_attr = super::html_tables::html_invoker_table(
        button_type.clone(),
        name.clone(),
        value.clone(),
        command,
        commandfor,
        popovertarget,
        popovertargetaction,
    );

    rsx! {
        ButtonPressable {
            id: id,
            test_id: test_id,
            html_attr: html_attr,
            accessibility_label: accessibility_label,
            accessibility_hint: accessibility_hint,
            aria_expanded: aria_expanded,
            aria_controls: aria_controls,
            aria_describedby: aria_describedby,
            blocked: blocked,
            tab_index: tab_index,
            nve_style: btn_style,
            on_press: on_press,
            if loading {
                text {
                    nve_style: text_style.clone(),
                    "..."
                }
            }
            text {
                nve_style: text_style,
                {children}
            }
        }
    }
}

/// Shared button `pressable` primitive: attaches `onkeydown` (`Enter`/`Space` + `stop_propagation`)
/// strictly on non-WASM targets so `wasm32` relies on native `<button>` activation and keeps zero
/// idle `InteractionEvent::KeyDown` listeners on pages without shortcuts.
#[component]
pub(crate) fn ButtonPressable(
    #[props(default)] id: Option<String>,
    #[props(default)] test_id: Option<String>,
    #[props(default)] html_attr: Option<nve_dioxus::TableAttr>,
    #[props(default)] accessibility_label: Option<String>,
    #[props(default)] accessibility_hint: Option<String>,
    #[props(default)] aria_expanded: Option<String>,
    #[props(default)] aria_controls: Option<String>,
    #[props(default)] aria_describedby: Option<String>,
    #[props(default)] blocked: bool,
    tab_index: i32,
    nve_style: TypedStyle,
    #[props(default)] on_press: Option<EventHandler<()>>,
    children: Element,
) -> Element {
    let tip_ctx = use_tooltip_trigger();
    let merged_desc = merge_aria_describedby(aria_describedby, tip_ctx);
    let styled = apply_tooltip_disabled_pointer_events(nve_style, blocked, tip_ctx);
    let on_press_click = on_press;

    #[cfg(not(target_arch = "wasm32"))]
    {
        let on_press_key = on_press;
        if let Some(tip) = tip_ctx.filter(|_| !blocked) {
            return rsx! {
                pressable {
                    id: id,
                    test_id: test_id,
                    nve_table: html_attr,
                    accessibility_role: "button",
                    accessibility_label: accessibility_label,
                    accessibility_hint: accessibility_hint,
                    aria_expanded: aria_expanded,
                    aria_controls: aria_controls,
                    aria_describedby: merged_desc,
                    disabled: blocked,
                    tab_index: tab_index,
                    nve_style: styled,
                    onfocus: move |_| tip.on_focus.call(()),
                    onblur: move |_| tip.on_blur.call(()),
                    onpress: move |_| {
                        if let Some(handler) = on_press_click {
                            handler.call(());
                        }
                    },
                    onkeydown: move |ev: KeyEvent| {
                        let data = ev.data();
                        let key = data.key.as_str();
                        if !data.is_composing
                            && !data.meta
                            && !data.ctrl
                            && !data.alt
                            && matches!(key, "Enter" | " " | "Space")
                        {
                            ev.stop_propagation();
                            if let Some(handler) = on_press_key {
                                handler.call(());
                            }
                        }
                    },
                    {children}
                }
            };
        }
        rsx! {
            pressable {
                id: id,
                test_id: test_id,
                nve_table: html_attr,
                accessibility_role: "button",
                accessibility_label: accessibility_label,
                accessibility_hint: accessibility_hint,
                aria_expanded: aria_expanded,
                aria_controls: aria_controls,
                aria_describedby: merged_desc,
                disabled: blocked,
                tab_index: tab_index,
                nve_style: styled,
                onpress: move |_| {
                    if !blocked && let Some(handler) = on_press_click {
                        handler.call(());
                    }
                },
                onkeydown: move |ev: KeyEvent| {
                    let data = ev.data();
                    let key = data.key.as_str();
                    if !blocked
                        && !data.is_composing
                        && !data.meta
                        && !data.ctrl
                        && !data.alt
                        && matches!(key, "Enter" | " " | "Space")
                    {
                        ev.stop_propagation();
                        if let Some(handler) = on_press_key {
                            handler.call(());
                        }
                    }
                },
                {children}
            }
        }
    }
    #[cfg(target_arch = "wasm32")]
    {
        if let Some(tip) = tip_ctx.filter(|_| !blocked) {
            return rsx! {
                pressable {
                    id: id,
                    test_id: test_id,
                    nve_table: html_attr,
                    accessibility_role: "button",
                    accessibility_label: accessibility_label,
                    accessibility_hint: accessibility_hint,
                    aria_expanded: aria_expanded,
                    aria_controls: aria_controls,
                    aria_describedby: merged_desc,
                    disabled: blocked,
                    tab_index: tab_index,
                    nve_style: styled,
                    onfocus: move |_| tip.on_focus.call(()),
                    onblur: move |_| tip.on_blur.call(()),
                    onpress: move |_| {
                        if let Some(handler) = on_press_click {
                            handler.call(());
                        }
                    },
                    {children}
                }
            };
        }
        rsx! {
            pressable {
                id: id,
                test_id: test_id,
                nve_table: html_attr,
                accessibility_role: "button",
                accessibility_label: accessibility_label,
                accessibility_hint: accessibility_hint,
                aria_expanded: aria_expanded,
                aria_controls: aria_controls,
                aria_describedby: merged_desc,
                disabled: blocked,
                tab_index: tab_index,
                nve_style: styled,
                onpress: move |_| {
                    if !blocked && let Some(handler) = on_press_click {
                        handler.call(());
                    }
                },
                {children}
            }
        }
    }
}

/// Square icon-only button that **requires** `accessibility_label` for screen-reader clarity.
#[component]
pub fn IconButton(
    accessibility_label: String,
    #[props(default)] icon: String,
    #[props(default = ButtonVariant::Ghost)] variant: ButtonVariant,
    #[props(default)] size: ButtonSize,
    #[props(default)] loading: bool,
    #[props(default)] disabled: bool,
    #[props(default)] on_press: Option<EventHandler<()>>,
    #[props(default)] accessibility_hint: Option<String>,
    #[props(default)] aria_expanded: Option<String>,
    #[props(default)] aria_controls: Option<String>,
    #[props(default)] aria_describedby: Option<String>,
    #[props(default)] id: Option<String>,
    #[props(default)] button_type: Option<String>,
    #[props(default)] name: Option<String>,
    #[props(default)] value: Option<String>,
    #[props(default)] command: Option<String>,
    #[props(default)] commandfor: Option<String>,
    #[props(default)] popovertarget: Option<String>,
    #[props(default)] popovertargetaction: Option<String>,
    #[props(default)] test_id: Option<String>,
    #[props(default)] nve_style: Option<TypedStyle>,
    #[props(default)] children: Option<Element>,
) -> Element {
    let theme = use_theme();
    let blocked = disabled || loading;

    let ControlColors { bg, fg, border_width: bw, border: bc } =
        button_colors(&theme, variant, false, blocked);
    let base_dim = match size {
        ButtonSize::Sm => 28.0,
        ButtonSize::Md => 36.0,
        ButtonSize::Lg => 44.0,
    };
    let type_style = match size {
        ButtonSize::Sm => theme.typography.ui,
        ButtonSize::Md => theme.typography.body,
        ButtonSize::Lg => theme.typography.title,
    };
    let min_dim = theme
        .scaled_control_px(base_dim)
        .max(type_style.line_height_px().ceil() + theme.spacing.xs * 2.0);

    let btn_style = with_pressable_states(
        TypedStyle::new()
            .min_width_px(min_dim)
            .min_height_px(min_dim)
            .flex_shrink(0.0)
            .padding_xy(theme.spacing.xs, theme.spacing.xs)
            .justify_content(FlexJustify::Center)
            .align_items(FlexAlign::Center)
            .surface(TypedSurfaceStyle {
                background: bg,
                border_width: bw,
                border_color: bc,
                border_radius: theme.radius.md,
                opacity: if blocked { 0.5 } else { 1.0 },
                box_shadow: None,
            }),
        &theme,
        bg,
        blocked,
    )
    .merge_opt(nve_style.as_ref());

    let text_style = TypedStyle::new()
        .line_height_ratio(type_style.line_height)
        .text_style(TypedTextStyle {
            color: fg,
            font_size: type_style.size,
            font_weight: 600,
            text_align: TextAlign::Center,
            opacity: 1.0,
        });

    let tab_index = if blocked { -1 } else { 0 };
    let html_attr = super::html_tables::html_invoker_table(
        button_type.clone(),
        name.clone(),
        value.clone(),
        command,
        commandfor,
        popovertarget,
        popovertargetaction,
    );

    rsx! {
        ButtonPressable {
            id: id,
            test_id: test_id,
            html_attr: html_attr,
            accessibility_label: Some(accessibility_label),
            accessibility_hint: accessibility_hint,
            aria_expanded: aria_expanded,
            aria_controls: aria_controls,
            aria_describedby: aria_describedby,
            blocked: blocked,
            tab_index: tab_index,
            nve_style: btn_style,
            on_press: on_press,
            if loading {
                text { nve_style: text_style, "..." }
            } else if let Some(child) = children {
                {child}
            } else {
                text { nve_style: text_style, "{icon}" }
            }
        }
    }
}

/// Compact semantic pill badge (`Neutral`, `Accent`, `Success`, `Warning`, `Danger`).
#[component]
pub fn Badge(
    label: String,
    #[props(default)] variant: BadgeVariant,
    #[props(default)] accessibility_label: Option<String>,
    #[props(default)] test_id: Option<String>,
    #[props(default)] nve_style: Option<TypedStyle>,
) -> Element {
    let theme = use_theme();
    let ControlColors { bg, fg, border: border_color, .. } = badge_colors(&theme, variant);

    let pill_style = TypedStyle::new()
        .flex_row()
        .align_items(FlexAlign::Center)
        .justify_content(FlexJustify::Center)
        .max_width_pct(100.0)
        .min_width_px(0.0)
        .padding_xy(theme.spacing.sm, theme.spacing.xs)
        .surface(TypedSurfaceStyle {
            background: bg,
            border_width: 1.0,
            border_color,
            border_radius: theme.radius.full,
            opacity: 1.0,
            box_shadow: None,
        })
        .merge_opt(nve_style.as_ref());

    let text_style = TypedStyle::new()
        .flex_shrink(1.0)
        .min_width_px(0.0)
        .line_height_ratio(theme.typography.caption.line_height)
        .text_style(TypedTextStyle {
            color: fg,
            font_size: theme.typography.caption.size,
            font_weight: 600,
            text_align: TextAlign::Center,
            opacity: 1.0,
        });

    rsx! {
        view {
            test_id: test_id,
            accessibility_role: "status",
            accessibility_label: accessibility_label,
            nve_style: pill_style,
            text {
                nve_style: text_style,
                "{label}"
            }
        }
    }
}
