//! Shared visual chrome of the Tier-1 form controls: RTL resolution, label / value /
//! description text styles ([`super::radio::RadioGroup`], [`super::select::Select`], sliders) and
//! the track / rail / fill / thumb geometry shared by [`super::slider::Slider`] and
//! [`super::range_slider::RangeSlider`].

use std::rc::Rc;

use nativeview_abi::{Dimension, FlexAlign, FlexJustify, InteractionEvent};
use nativeview_interop::traits::{Locale, use_trait};
use nativeview_reactive::CopyProp;
use nativeview_style::TypedStyle;
use nativeview_tables::LayoutDirection;
use nativeview_tables::tables::{AriaRole, AriaTriState, CursorKind};
use nativeview_view::{
    AnyView, AriaProps, IntoOptTextProp, IntoProp, IntoTextProp, Node, Prop, Text,
};

use super::actions::is_activation_key;
use crate::components::interactive::{InteractionProps, with_pressable_states};
use crate::components::roles::slider_colors;
use crate::components::tooltip::{TooltipTriggerContext, apply_tooltip_disabled_pointer_events};
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle};
use crate::theme::{Theme, cached_theme_style, ui_preset_key, use_theme};

/// The direction in which people read a component: its own `direction` if it has one, or else that of the ambient [`Locale`].
///
/// A component with an order from start to end sets this on its outermost node. Reversing its rows instead would turn them
/// round twice in an app that sets a direction itself.
pub fn use_reading_direction(direction: Option<LayoutDirection>) -> LayoutDirection {
    let is_rtl = use_trait::<Locale>().is_rtl();
    direction.unwrap_or(if is_rtl { LayoutDirection::Rtl } else { LayoutDirection::Ltr })
}

/// Whether people read a component from right to left. See [`use_reading_direction`].
pub fn use_is_rtl(direction: Option<LayoutDirection>) -> bool {
    use_reading_direction(direction).is_rtl()
}

/// Dynamic-Type-scaled slider geometry.
#[derive(Clone, Copy)]
pub struct SliderMetrics {
    /// Interactive track hit height/width in logical pixels.
    pub hit: f32,
    /// Visual rail thickness in logical pixels.
    pub rail: f32,
    /// Visual thumb diameter in logical pixels.
    pub thumb: f32,
}

impl SliderMetrics {
    /// Computes Dynamic-Type-scaled slider metrics from `theme`.
    pub fn new(theme: &Theme) -> Self {
        Self {
            hit: theme.scaled_control_px(32.0),
            rail: theme.scaled_control_px(6.0).max(4.0),
            thumb: theme.scaled_control_px(20.0).max(16.0),
        }
    }
}

/// Pointer-capturing track (the capture owner `TARGET_LOCAL_NORM` is relative to).
pub fn slider_track_style(
    theme: &Theme,
    m: SliderMetrics,
    vertical: bool,
    constrained_height: bool,
    disabled: bool,
    tip: Option<TooltipTriggerContext>,
) -> TypedStyle {
    let base = if vertical {
        let min_h = if constrained_height { m.hit } else { 180.0 };
        TypedStyle::new()
            .min_width_px(m.hit)
            .min_height_px(min_h)
            .flex_grow(1.0)
            .flex_shrink(1.0)
            .justify_content(FlexJustify::Center)
    } else {
        TypedStyle::new()
            .width_pct(100.0)
            .min_width_px(0.0)
            .min_height_px(m.hit)
            .flex_row()
    };
    let mut style = base
        .position_relative()
        .align_items(FlexAlign::Center)
        .radius(theme.radius.md)
        .cursor(if disabled {
            CursorKind::NotAllowed
        } else {
            CursorKind::Pointer
        })
        .opacity(if disabled { 0.5 } else { 1.0 });
    if !disabled {
        style = style.capture_on_primary_down();
    }
    apply_tooltip_disabled_pointer_events(style, disabled, tip)
}

/// Visual rail style shared by [`crate::Slider`] and [`crate::RangeSlider`].
pub fn slider_rail_style(theme: &Theme, m: SliderMetrics, vertical: bool) -> TypedStyle {
    let (track_c, _, _) = slider_colors(theme);
    let base = if vertical {
        TypedStyle::new()
            .position_absolute()
            .inset_top_px(0.0)
            .inset_bottom_px(0.0)
            .inset_left(Dimension::Percent(50.0))
            .translate(-m.rail * 0.5, 0.0)
            .min_width_px(m.rail)
    } else {
        TypedStyle::new()
            .width_pct(100.0)
            .min_height_px(m.rail)
            .position_relative()
    };
    base.pointer_events_none().surface(TypedSurfaceStyle {
        background: track_c.bg,
        border_width: track_c.border_width,
        border_color: track_c.border,
        border_radius: theme.radius.full,
        opacity: 1.0,
        box_shadow: None,
    })
}

/// Filled span `[start_pct, start_pct + len_pct]` along the (RTL-mirrored / bottom-up) axis.
pub fn slider_fill_style(
    theme: &Theme,
    start_pct: f32,
    len_pct: f32,
    vertical: bool,
    rtl: bool,
) -> TypedStyle {
    let base = TypedStyle::new().position_absolute().pointer_events_none();
    if !len_pct.is_finite() || len_pct <= 0.0 {
        return base.display(nativeview_tables::tables::Display::None);
    }
    let (_, _, fill) = slider_colors(theme);
    let start = Dimension::Percent(start_pct);
    let placed = if vertical {
        base.inset_left_px(0.0)
            .inset_right_px(0.0)
            .inset_bottom(start)
            .height_pct(len_pct)
    } else {
        let row = base
            .inset_top_px(0.0)
            .inset_bottom_px(0.0)
            .width_pct(len_pct);
        if rtl {
            row.inset_right(start)
        } else {
            row.inset_left(start)
        }
    };
    // Reserve a 1px border in the fill's own color so Forced Colors never collapses the fill to
    // bare `Canvas` even before system-color overrides apply.
    placed.surface(TypedSurfaceStyle {
        background: fill,
        border_width: 1.0,
        border_color: fill,
        border_radius: theme.radius.full,
        opacity: 1.0,
        box_shadow: None,
    })
}

/// Thumb centred on `pct` along the axis, with hover / active / focus-visible states.
pub fn slider_thumb_style(
    theme: &Theme,
    m: SliderMetrics,
    pct: f32,
    vertical: bool,
    rtl: bool,
    disabled: bool,
    tip: Option<TooltipTriggerContext>,
) -> TypedStyle {
    let (_, thumb_c, _) = slider_colors(theme);
    let half = m.thumb * 0.5;
    let at = Dimension::Percent(pct);
    let base = TypedStyle::new().position_absolute();
    let placed = if vertical {
        base.inset_left(Dimension::Percent(50.0))
            .inset_bottom(at)
            .translate(-half, half)
    } else if rtl {
        base.inset_top(Dimension::Percent(50.0))
            .inset_right(at)
            .translate(half, -half)
    } else {
        base.inset_top(Dimension::Percent(50.0))
            .inset_left(at)
            .translate(-half, -half)
    };
    apply_tooltip_disabled_pointer_events(
        with_pressable_states(
            placed
                .min_width_px(m.thumb)
                .min_height_px(m.thumb)
                .surface(TypedSurfaceStyle {
                    background: thumb_c.bg,
                    border_width: thumb_c.border_width,
                    border_color: thumb_c.border,
                    border_radius: theme.radius.full,
                    opacity: 1.0,
                    box_shadow: theme.elevation.raised,
                }),
            theme,
            thumb_c.bg,
            disabled,
        ),
        disabled,
        tip,
    )
}

/// Shared accessible compact toolbar button with optional reactive disabled state, reactive
/// label / `aria-label`, and cross-platform `Enter`/`Space` keyboard activation, used by
/// `TimeTravelInspector`, `PrintPreview`, and `WindowTitlebar`.
pub fn compact_toolbar_button<I, M, A, E>(
    id: impl IntoOptTextProp<I>,
    label: impl IntoTextProp<M>,
    aria_label: impl IntoTextProp<A>,
    enabled: impl IntoProp<bool, E>,
    on_press: impl Fn() + 'static,
) -> AnyView {
    let (disabled_prop, enabled_copy) = match enabled.into_prop() {
        Prop::Static(v) => (Prop::Static(!v), CopyProp::from_static(v)),
        reactive => {
            let copy = reactive.into_copy();
            (Prop::Derived(Box::new(move || !copy.get())), copy)
        }
    };
    let on_press = Rc::new(on_press);
    let press_cb = Rc::clone(&on_press);

    let btn = Node::new()
        .test_id(id)
        .aria(
            AriaProps::new()
                .role(AriaRole::Button)
                .label(aria_label.into_text_prop()),
        )
        .with(
            InteractionProps::new()
                .focusable(true)
                .disabled(disabled_prop),
        )
        .on_press(move |_| {
            if enabled_copy.get() {
                press_cb();
            }
        })
        .class(move || {
            let theme = use_theme();
            let active = enabled_copy.get();
            cached_theme_style(
                &theme,
                ui_preset_key("nv.ui.chrome.toolbar_btn", active as u64),
                |theme| {
                    let bg = theme.surface.subtle;
                    with_pressable_states(
                        TypedStyle::new()
                            .padding_xy(theme.spacing.sm, theme.spacing.xs)
                            .surface(TypedSurfaceStyle {
                                background: bg,
                                border_width: 1.0,
                                border_color: theme.border.subtle,
                                border_radius: theme.radius.sm,
                                opacity: if active { 1.0 } else { 0.45 },
                                box_shadow: None,
                            })
                            .color(if active {
                                theme.text.primary
                            } else {
                                theme.text.tertiary
                            })
                            .font_size(theme.typography.label.size)
                            .font_weight(theme.typography.label.weight),
                        theme,
                        bg,
                        !active,
                    )
                },
            )
        })
        .child(Text(label));
    let btn = if !nativeview_style::PlatformKind::runtime().is_web() {
        let key_cb = Rc::clone(&on_press);
        btn.on_key(InteractionEvent::KeyDown, move |ev_cx| {
            if enabled_copy.get() && is_activation_key(ev_cx.event()) {
                ev_cx.stop_propagation();
                key_cb();
            }
        })
    } else {
        btn
    };
    AnyView::new(btn)
}

/// Shared accessible compact toggle chip (`aria-pressed`) with cross-platform `Enter`/`Space`
/// keyboard activation, used by `ComponentWorkbench`.
pub fn compact_toggle_chip<M>(
    id: Option<String>,
    label: impl IntoTextProp<M>,
    pressed: impl Fn() -> bool + 'static,
    on_press: impl Fn() + 'static,
) -> AnyView {
    let pressed = Rc::new(pressed);
    let on_press = Rc::new(on_press);
    let pressed_aria = Rc::clone(&pressed);
    let pressed_style = Rc::clone(&pressed);
    let press_cb = Rc::clone(&on_press);

    let mut btn = Node::new()
        .aria(AriaProps::new().role(AriaRole::Button).pressed(move || {
            Some(if pressed_aria() {
                AriaTriState::True
            } else {
                AriaTriState::False
            })
        }))
        .with(InteractionProps::new().focusable(true))
        .on_press(move |_| press_cb())
        .class(move || {
            let theme = use_theme();
            let active = pressed_style();
            cached_theme_style(
                &theme,
                ui_preset_key("nv.ui.chrome.toggle_chip", active as u64),
                |theme| {
                    let bg = if active {
                        theme.status.accent.subtle
                    } else {
                        theme.surface.subtle
                    };
                    let fg = if active {
                        theme.text.primary
                    } else {
                        theme.text.secondary
                    };
                    with_pressable_states(
                        TypedStyle::new()
                            .padding_xy(theme.spacing.sm, theme.spacing.xs)
                            .surface(TypedSurfaceStyle {
                                background: bg,
                                border_width: 1.0,
                                border_color: if active {
                                    theme.border.strong
                                } else {
                                    theme.border.subtle
                                },
                                border_radius: theme.radius.sm,
                                opacity: 1.0,
                                box_shadow: None,
                            })
                            .color(fg)
                            .font_size(theme.typography.label.size)
                            .font_weight(theme.typography.label.weight),
                        theme,
                        bg,
                        false,
                    )
                },
            )
        })
        .child(Text(label));
    if !nativeview_style::PlatformKind::runtime().is_web() {
        let key_cb = Rc::clone(&on_press);
        btn = btn.on_key(InteractionEvent::KeyDown, move |ev_cx| {
            if is_activation_key(ev_cx.event()) {
                ev_cx.stop_propagation();
                key_cb();
            }
        });
    }
    if let Some(tid) = id {
        btn = btn.test_id(tid);
    }
    AnyView::new(btn)
}
