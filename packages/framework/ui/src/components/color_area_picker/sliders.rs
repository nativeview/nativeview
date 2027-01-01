//! Hue slider, Alpha slider, Hex/RGB/HSL/OKLCH input row, and reactive swatch row sub-views
//! for [`crate::ColorAreaPicker`].

use std::borrow::Cow;

use nativeview_abi::{ColorRgba, Dimension, InteractionEvent};
use nativeview_reactive::{CopyProp, Memo, untrack};
use nativeview_store::{Length, Rgba, ValidatedEvent};
use nativeview_style::TypedStyle;
use nativeview_tables::paint::GradientStop;
use nativeview_tables::tables::{
    AriaOrientation, AriaRole, CursorKind, Layout, PointerEvents, Visual,
};
use nativeview_view::{AriaProps, EventCx, Node, OptTextProp, Prop, table_effect};

use crate::components::color_area_picker::model::{
    ColorAreaControl, apply_color_area_key, format_alpha_valuetext, format_hue_valuetext,
    hsva_from_alpha_norm, hsva_from_hue_norm, hue_rainbow_colors,
};
use crate::components::color_area_picker::state::ColorAreaHandle;
use crate::components::interactive::InteractionProps;
use nativeview_primitives::pan::{PanNodeExt, PanPhase};
use crate::theme::use_theme;

/// Shared `KeyDown` handler for the SV surface, Hue, and Alpha controls: ignores IME composition
/// and Cmd / Ctrl / Alt chords (OS and app shortcuts), then applies [`apply_color_area_key`].
pub fn color_area_key_handler(
    control: ColorAreaControl,
    ctrl: ColorAreaHandle,
    disabled_copy: CopyProp<bool>,
    is_rtl: CopyProp<bool>,
    emit_change: impl Fn(ColorRgba) + Copy + 'static,
    emit_commit: impl Fn(ColorRgba) + Copy + 'static,
) -> impl Fn(&mut EventCx<'_, ValidatedEvent<'_>>) + 'static {
    move |cx| {
        let ev = cx.event();
        if untrack(|| disabled_copy.get())
            || ev.is_composing()
            || ev.meta()
            || ev.ctrl()
            || ev.alt()
        {
            return;
        }
        let rtl = untrack(|| is_rtl.get());
        let out = apply_color_area_key(control, ctrl.hsva_untracked(), ev.key(), ev.shift(), rtl);
        if out.handled {
            cx.prevent_default();
            if out.changed {
                let rgba = ctrl.set_hsva(out.hsva);
                emit_change(rgba);
                emit_commit(rgba);
            }
        }
    }
}

/// Builds the 1D Hue spectrum slider (`0..=360°`, RTL-aware, pointer drag + keyboard).
pub fn build_hue_slider(
    ctrl: ColorAreaHandle,
    disabled_copy: CopyProp<bool>,
    is_rtl: CopyProp<bool>,
    emit_change: impl Fn(ColorRgba) + Copy + 'static,
    emit_commit: impl Fn(ColorRgba) + Copy + 'static,
) -> Node {
    let val_text = OptTextProp::Derived(Box::new(move || {
        Some(Cow::Owned(format_hue_valuetext(ctrl.settled_hsva().h)))
    }));
    let aria = AriaProps::new()
        .role(AriaRole::Slider)
        .orientation(AriaOrientation::Horizontal)
        .label("Hue")
        .value_min(0.0)
        .value_max(360.0)
        .value_now(move || ctrl.hsva().h.round())
        .value_text(val_text);

    Node::new()
        .test_id("color-area-hue-slider")
        .data_slot("color-area-hue-slider")
        .aria(aria)
        .with(
            InteractionProps::new()
                .focusable(move || !disabled_copy.get())
                .disabled(disabled_copy),
        )
        .style(move || {
            let theme = use_theme();
            let stops = hue_rainbow_colors();
            let angle = if is_rtl.get() { 270.0 } else { 90.0 };
            TypedStyle::new()
                .position_relative()
                .width_pct(100.0)
                .min_height_px(16.0)
                .radius(999.0)
                .border(1.0, theme.border.subtle)
                .linear_gradient(
                    angle,
                    vec![
                        GradientStop::new(0.0, stops[0]),
                        GradientStop::new(1.0 / 6.0, stops[1]),
                        GradientStop::new(2.0 / 6.0, stops[2]),
                        GradientStop::new(3.0 / 6.0, stops[3]),
                        GradientStop::new(4.0 / 6.0, stops[4]),
                        GradientStop::new(5.0 / 6.0, stops[5]),
                        GradientStop::new(1.0, stops[6]),
                    ],
                )
                .cursor(if disabled_copy.get() {
                    CursorKind::NotAllowed
                } else {
                    CursorKind::Pointer
                })
                .capture_on_primary_down()
                .on_focus_visible_with(|p| p.ring(2.0, theme.border.focus))
        })
        .on_pan(move |ev| {
            if untrack(|| disabled_copy.get()) {
                return;
            }
            let rtl = untrack(|| is_rtl.get());
            match ev.phase {
                PanPhase::Start | PanPhase::Move => {
                    ctrl.set_dragging(true);
                    if let Some(nx) = ev.norm_x {
                        let next = hsva_from_hue_norm(ctrl.hsva_untracked(), nx, rtl);
                        emit_change(ctrl.set_hsva(next));
                    }
                }
                PanPhase::End => {
                    ctrl.set_dragging(false);
                    if let Some(nx) = ev.norm_x {
                        let next = hsva_from_hue_norm(ctrl.hsva_untracked(), nx, rtl);
                        let rgba = ctrl.set_hsva(next);
                        emit_change(rgba);
                        emit_commit(rgba);
                    } else {
                        emit_commit(ctrl.color_untracked());
                    }
                }
                PanPhase::Cancel => ctrl.set_dragging(false),
            }
        })
        .on_custom("setnumericvalue", move |cx| {
            if !untrack(|| disabled_copy.get())
                && let Some(v) = crate::parts::custom_event_f64(cx.event())
            {
                let mut next = ctrl.hsva_untracked();
                next.h = (v as f32).clamp(0.0, 360.0);
                let rgba = ctrl.set_hsva(next);
                emit_change(rgba);
                emit_commit(rgba);
            }
        })
        .on_key(
            InteractionEvent::KeyDown,
            color_area_key_handler(
                ColorAreaControl::Hue,
                ctrl,
                disabled_copy,
                is_rtl,
                emit_change,
                emit_commit,
            ),
        )
        .child(
            Node::new()
                .data_slot("color-area-hue-thumb")
                .style(
                    TypedStyle::new()
                        .position_absolute()
                        .inset_top(Dimension::Percent(50.0))
                        .width_px(14.0)
                        .min_height_px(14.0)
                        .aspect_ratio(1.0)
                        .radius(999.0)
                        .border(2.0, ColorRgba::WHITE)
                        .ring(1.0, ColorRgba::BLACK)
                        .translate(-7.0, -7.0)
                        .pointer_events(PointerEvents::None),
                )
                .with(table_effect(
                    Prop::Derived(Box::new(move || {
                        let h = ctrl.hsva();
                        let frac = (h.h / 360.0).clamp(0.0, 1.0);
                        let x_pct = if is_rtl.get() {
                            (1.0 - frac) * 100.0
                        } else {
                            frac * 100.0
                        };
                        (x_pct, h.pure_hue_rgba())
                    })),
                    |tx, node, &(x_pct, bg): &(f32, ColorRgba)| {
                        tx.edit::<Layout>(node).inset_left(Length::percent(x_pct));
                        tx.edit::<Visual>(node).background(Rgba::from(bg));
                    },
                )),
        )
}

/// Builds the 1D Alpha / opacity slider (`0..=100%`, RTL-aware, pointer drag + keyboard).
pub fn build_alpha_slider(
    ctrl: ColorAreaHandle,
    disabled_copy: CopyProp<bool>,
    is_rtl: CopyProp<bool>,
    emit_change: impl Fn(ColorRgba) + Copy + 'static,
    emit_commit: impl Fn(ColorRgba) + Copy + 'static,
) -> Node {
    let val_text = OptTextProp::Derived(Box::new(move || {
        Some(Cow::Owned(format_alpha_valuetext(ctrl.settled_hsva().a)))
    }));
    let aria = AriaProps::new()
        .role(AriaRole::Slider)
        .orientation(AriaOrientation::Horizontal)
        .label("Opacity")
        .value_min(0.0)
        .value_max(100.0)
        .value_now(move || (ctrl.hsva().a * 100.0).round())
        .value_text(val_text);

    // Zero-alloc alpha track: solid `opaque_rgb` base updated via `Visual::background` table_effect
    // underneath a static theme-surface fade gradient (`lerp(surface.subtle, opaque_rgb, t)`), so
    // SV, Hue, AND Alpha drags NEVER allocate or rebuild any `Vec<GradientStop>`!
    let opaque_rgb = Memo::new(move || ctrl.hsva().to_rgba().with_alpha(255));
    let alpha_color_base = Node::new()
        .style(
            TypedStyle::new()
                .position_absolute()
                .inset_left_px(0.0)
                .inset_top_px(0.0)
                .inset_right_px(0.0)
                .inset_bottom_px(0.0)
                .radius(999.0)
                .pointer_events(PointerEvents::None),
        )
        .with(table_effect(
            Prop::Derived(Box::new(move || opaque_rgb.get())),
            |tx, node, &bg: &ColorRgba| {
                tx.edit::<Visual>(node).background(Rgba::from(bg));
            },
        ));
    let alpha_fade_overlay = Node::new().style(move || {
        let track_bg = use_theme().surface.subtle;
        let angle = if is_rtl.get() { 270.0 } else { 90.0 };
        TypedStyle::new()
            .position_absolute()
            .inset_left_px(0.0)
            .inset_top_px(0.0)
            .inset_right_px(0.0)
            .inset_bottom_px(0.0)
            .radius(999.0)
            .pointer_events(PointerEvents::None)
            .linear_gradient(
                angle,
                vec![
                    GradientStop::new(0.0, track_bg),
                    GradientStop::new(1.0, track_bg.with_alpha(0)),
                ],
            )
    });

    Node::new()
        .test_id("color-area-alpha-slider")
        .data_slot("color-area-alpha-slider")
        .aria(aria)
        .with(
            InteractionProps::new()
                .focusable(move || !disabled_copy.get())
                .disabled(disabled_copy),
        )
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .position_relative()
                .width_pct(100.0)
                .min_height_px(16.0)
                .radius(999.0)
                .bg(theme.surface.subtle)
                .border(1.0, theme.border.subtle)
                .cursor(if disabled_copy.get() {
                    CursorKind::NotAllowed
                } else {
                    CursorKind::Pointer
                })
                .capture_on_primary_down()
                .on_focus_visible_with(|p| p.ring(2.0, theme.border.focus))
        })
        .on_pan(move |ev| {
            if untrack(|| disabled_copy.get()) {
                return;
            }
            let rtl = untrack(|| is_rtl.get());
            match ev.phase {
                PanPhase::Start | PanPhase::Move => {
                    ctrl.set_dragging(true);
                    if let Some(nx) = ev.norm_x {
                        let next = hsva_from_alpha_norm(ctrl.hsva_untracked(), nx, rtl);
                        emit_change(ctrl.set_hsva(next));
                    }
                }
                PanPhase::End => {
                    ctrl.set_dragging(false);
                    if let Some(nx) = ev.norm_x {
                        let next = hsva_from_alpha_norm(ctrl.hsva_untracked(), nx, rtl);
                        let rgba = ctrl.set_hsva(next);
                        emit_change(rgba);
                        emit_commit(rgba);
                    } else {
                        emit_commit(ctrl.color_untracked());
                    }
                }
                PanPhase::Cancel => ctrl.set_dragging(false),
            }
        })
        .on_custom("setnumericvalue", move |cx| {
            if !untrack(|| disabled_copy.get())
                && let Some(v) = crate::parts::custom_event_f64(cx.event())
            {
                let mut next = ctrl.hsva_untracked();
                next.a = (v as f32 / 100.0).clamp(0.0, 1.0);
                let rgba = ctrl.set_hsva(next);
                emit_change(rgba);
                emit_commit(rgba);
            }
        })
        .on_key(
            InteractionEvent::KeyDown,
            color_area_key_handler(
                ColorAreaControl::Alpha,
                ctrl,
                disabled_copy,
                is_rtl,
                emit_change,
                emit_commit,
            ),
        )
        .child(alpha_color_base)
        .child(alpha_fade_overlay)
        .child(
            Node::new()
                .data_slot("color-area-alpha-thumb")
                .style(
                    TypedStyle::new()
                        .position_absolute()
                        .inset_top(Dimension::Percent(50.0))
                        .width_px(14.0)
                        .min_height_px(14.0)
                        .aspect_ratio(1.0)
                        .radius(999.0)
                        .border(2.0, ColorRgba::WHITE)
                        .ring(1.0, ColorRgba::BLACK)
                        .translate(-7.0, -7.0)
                        .pointer_events(PointerEvents::None),
                )
                .with(table_effect(
                    Prop::Derived(Box::new(move || {
                        let h = ctrl.hsva();
                        let x_pct = if is_rtl.get() {
                            (1.0 - h.a) * 100.0
                        } else {
                            h.a * 100.0
                        };
                        (x_pct, h.to_rgba())
                    })),
                    |tx, node, &(x_pct, bg): &(f32, ColorRgba)| {
                        tx.edit::<Layout>(node).inset_left(Length::percent(x_pct));
                        tx.edit::<Visual>(node).background(Rgba::from(bg));
                    },
                )),
        )
}
