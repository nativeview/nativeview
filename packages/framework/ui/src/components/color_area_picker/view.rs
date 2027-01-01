//! Embeddable 2D HSV Saturation-Brightness surface + Hue/Alpha sliders + Hex/RGB/HSL/OKLCH
//! input ([`ColorAreaPicker`]), composable inside `Popover` with full pointer drag, keyboard
//! navigation, ARIA `aria-valuetext`, RTL, Dynamic Type, light/dark polarity, and 0-alloc drags.

use std::borrow::Cow;

use nativeview_abi::{ColorRgba, InteractionEvent};
use nativeview_reactive::{Callback, CopyProp, Memo, create_effect, untrack};
use nativeview_store::{Length, Rgba};
use nativeview_style::TypedStyle;
use nativeview_tables::LayoutDirection;
use nativeview_tables::paint::GradientStop;
use nativeview_tables::tables::{AriaRole, CursorKind, Layout, PointerEvents, Visual};
use nativeview_view::{
    AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, Show, View, component, table_effect,
};

use crate::components::color_area_picker::inputs::{build_inputs_row, build_swatches_row};
use crate::components::color_area_picker::model::{
    ColorAreaControl, format_surface_valuetext, hsva_from_surface_norm,
};
use crate::components::color_area_picker::sliders::{
    build_alpha_slider, build_hue_slider, color_area_key_handler,
};
use crate::components::color_area_picker::state::{ColorAreaHandle, use_color_area};
use crate::components::interactive::InteractionProps;
use nativeview_primitives::pan::{PanNodeExt, PanPhase};
use crate::parts::use_is_rtl;
use crate::theme::use_theme;

/// Default width (in px) of the embeddable [`ColorAreaPicker`] surface.
pub const DEFAULT_COLOR_AREA_WIDTH_PX: f32 = 248.0;

/// Embeddable 2D HSV saturation-brightness color surface with Hue/Alpha sliders, live swatch,
/// reactive preset swatches, and editable Hex/RGB/HSL/OKLCH inputs.
///
/// Composes cleanly inside [`crate::Popover`] alongside or in place of OS native color wells.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn ColorAreaPicker(
    /// Optional external [`ColorAreaHandle`] from [`use_color_area`].
    #[prop(optional, strip_option)]
    handle: Option<ColorAreaHandle>,
    /// Controlled or initial color value (defaults to theme accent when omitted).
    #[prop(default)]
    value: OptProp<ColorRgba>,
    /// Whether the alpha / opacity slider and `#rrggbbaa` editing are enabled.
    #[prop(default = false)]
    supports_alpha: Prop<bool>,
    /// Whether user interaction is disabled.
    #[prop(default = false)]
    disabled: Prop<bool>,
    /// Optional layout direction override (`Ltr` / `Rtl`); inherits ambient direction when unset.
    #[prop(default)]
    direction: OptProp<LayoutDirection>,
    /// Show Hex / RGB / HSL / OKLCH editable inputs below the sliders (default `true`).
    #[prop(default = true)]
    show_inputs: Prop<bool>,
    /// Optional preset swatch colors rendered as reactive quick-pick buttons.
    #[prop(default)]
    swatches: Prop<Vec<ColorRgba>>,
    /// Fired continuously during pointer drags or text/keyboard edits.
    #[prop(optional, strip_option, into)]
    on_change: Option<Callback<ColorRgba>>,
    /// Fired once an interaction commits (pointer release, keyboard step, or valid input commit).
    #[prop(optional, strip_option, into)]
    on_commit: Option<Callback<ColorRgba>>,
    /// Accessible label for the color picker region (defaults to `"Color picker"`).
    #[prop(default)]
    aria_label: OptTextProp,
    /// Optional `test_id` for automated tests.
    #[prop(default)]
    test_id: OptTextProp,
    /// Optional inline style overrides for the outer container.
    #[prop(default)]
    nv_style: OptProp<TypedStyle>,
    /// Optional extra node modifiers.
    #[prop(default)]
    with: ModifierList,
) -> impl View {
    let value_copy = value.into_copy();
    let alpha_copy = supports_alpha.into_copy();
    let disabled_copy = disabled.into_copy();
    let dir_copy = direction.into_copy();
    let show_inputs_copy = show_inputs.into_copy();
    let swatches_copy = swatches.into_copy();
    let aria_label_copy = aria_label.into_copy();
    let nv_style_copy = nv_style.into_copy();

    let ctrl = handle.unwrap_or_else(|| {
        untrack(|| {
            let init = value_copy
                .get()
                .unwrap_or_else(|| crate::components::roles::accent_indicator(&use_theme()));
            use_color_area(init, alpha_copy.get())
        })
    });

    create_effect(move || {
        ctrl.set_supports_alpha(alpha_copy.get());
    });
    create_effect(move || {
        if disabled_copy.get() {
            ctrl.set_dragging(false);
        }
    });
    if value_copy.is_reactive() {
        create_effect(move || {
            if let Some(ext) = value_copy.get() {
                ctrl.set_color(ext);
            }
        });
    }

    let is_rtl = CopyProp::from_derived(move || use_is_rtl(dir_copy.get()));

    let emit_change = move |c: ColorRgba| {
        if let Some(cb) = on_change {
            let _ = cb.try_call(c);
        }
    };
    let emit_commit = move |c: ColorRgba| {
        if let Some(cb) = on_commit {
            let _ = cb.try_call(c);
        }
    };

    let sv_surface = build_sv_surface(
        ctrl,
        alpha_copy,
        disabled_copy,
        is_rtl,
        emit_change,
        emit_commit,
    );
    let hue_slider = build_hue_slider(ctrl, disabled_copy, is_rtl, emit_change, emit_commit);
    let alpha_slider = Show::new(
        move || alpha_copy.get(),
        move || build_alpha_slider(ctrl, disabled_copy, is_rtl, emit_change, emit_commit),
    );
    let inputs_section = Show::new(
        move || show_inputs_copy.get(),
        move || build_inputs_row(ctrl, alpha_copy, disabled_copy, emit_change, emit_commit),
    );
    let swatches_section = Show::new(
        move || swatches_copy.with(|s| !s.is_empty()),
        move || build_swatches_row(ctrl, swatches_copy, disabled_copy, emit_change, emit_commit),
    );

    let root_label = OptTextProp::Derived(Box::new(move || {
        Some(
            aria_label_copy
                .get()
                .unwrap_or(Cow::Borrowed("Color picker")),
        )
    }));

    Node::new()
        .test_id(test_id)
        .data_slot("color-area-picker")
        .aria(AriaProps::new().role(AriaRole::Group).label(root_label))
        .style(move || {
            let theme = use_theme();
            let base = TypedStyle::new()
                .flex_col()
                .gap(theme.spacing.sm)
                .padding(theme.spacing.sm)
                .min_width_px(DEFAULT_COLOR_AREA_WIDTH_PX)
                .bg(theme.surface.raised)
                .border(1.0, theme.border.subtle)
                .radius(theme.radius.md);
            base.merge_opt(nv_style_copy.get().as_ref())
        })
        .with(with)
        .child(sv_surface)
        .child(hue_slider)
        .child(alpha_slider)
        .child(inputs_section)
        .child(swatches_section)
}

fn build_sv_surface(
    ctrl: ColorAreaHandle,
    alpha_copy: CopyProp<bool>,
    disabled_copy: CopyProp<bool>,
    is_rtl: CopyProp<bool>,
    emit_change: impl Fn(ColorRgba) + Copy + 'static,
    emit_commit: impl Fn(ColorRgba) + Copy + 'static,
) -> Node {
    let val_text = OptTextProp::Derived(Box::new(move || {
        Some(Cow::Owned(format_surface_valuetext(
            ctrl.settled_hsva(),
            alpha_copy.get(),
        )))
    }));
    let sv_aria = AriaProps::new()
        .role(AriaRole::Slider)
        .label("Color saturation and brightness")
        .value_min(0.0)
        .value_max(100.0)
        .value_now(move || (ctrl.hsva().s * 100.0).round())
        .value_text(val_text);

    // Memoize pure-hue fill and write directly to `Visual::background` via zero-alloc `table_effect`
    // (no `TypedStyle` / `Arc` allocations during drags).
    let pure_hue = Memo::new(move || ctrl.hsva().pure_hue_rgba());
    let hue_base_layer = Node::new()
        .style(
            TypedStyle::new()
                .position_absolute()
                .inset_left_px(0.0)
                .inset_top_px(0.0)
                .inset_right_px(0.0)
                .inset_bottom_px(0.0)
                .pointer_events(PointerEvents::None),
        )
        .with(table_effect(
            Prop::Derived(Box::new(move || pure_hue.get())),
            |tx, node, &bg: &ColorRgba| {
                tx.edit::<Visual>(node).background(Rgba::from(bg));
            },
        ));

    let sat_gradient = Node::new().style(move || {
        let angle = if is_rtl.get() { 270.0 } else { 90.0 };
        TypedStyle::new()
            .position_absolute()
            .inset_left_px(0.0)
            .inset_top_px(0.0)
            .inset_right_px(0.0)
            .inset_bottom_px(0.0)
            .pointer_events(PointerEvents::None)
            .linear_gradient(
                angle,
                vec![
                    GradientStop::new(0.0, ColorRgba::WHITE),
                    GradientStop::new(1.0, ColorRgba::WHITE.with_alpha(0)),
                ],
            )
    });

    let val_gradient = Node::new().style(
        TypedStyle::new()
            .position_absolute()
            .inset_left_px(0.0)
            .inset_top_px(0.0)
            .inset_right_px(0.0)
            .inset_bottom_px(0.0)
            .pointer_events(PointerEvents::None)
            .linear_gradient(
                180.0,
                vec![
                    GradientStop::new(0.0, ColorRgba::BLACK.with_alpha(0)),
                    GradientStop::new(1.0, ColorRgba::BLACK),
                ],
            ),
    );

    let thumb = Node::new()
        .data_slot("color-area-thumb")
        .style(
            TypedStyle::new()
                .position_absolute()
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
                    (1.0 - h.s) * 100.0
                } else {
                    h.s * 100.0
                };
                let y_pct = (1.0 - h.v) * 100.0;
                (x_pct, y_pct, h.to_rgba().with_alpha(255))
            })),
            |tx, node, &(x_pct, y_pct, bg): &(f32, f32, ColorRgba)| {
                tx.edit::<Layout>(node)
                    .inset_left(Length::percent(x_pct))
                    .inset_top(Length::percent(y_pct));
                tx.edit::<Visual>(node).background(Rgba::from(bg));
            },
        ));

    Node::new()
        .test_id("color-area-sv-surface")
        .data_slot("color-area-sv-surface")
        .aria(sv_aria)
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
                .min_height_px(144.0)
                .aspect_ratio(16.0 / 10.0)
                .radius(theme.radius.sm)
                .border(1.0, theme.border.subtle)
                .overflow_clip()
                .cursor(if disabled_copy.get() {
                    CursorKind::NotAllowed
                } else {
                    CursorKind::Crosshair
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
                    if let (Some(nx), Some(ny)) = (ev.norm_x, ev.norm_y) {
                        let next = hsva_from_surface_norm(ctrl.hsva_untracked(), nx, ny, rtl);
                        emit_change(ctrl.set_hsva(next));
                    }
                }
                PanPhase::End => {
                    ctrl.set_dragging(false);
                    if let (Some(nx), Some(ny)) = (ev.norm_x, ev.norm_y) {
                        let next = hsva_from_surface_norm(ctrl.hsva_untracked(), nx, ny, rtl);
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
                next.s = (v as f32 / 100.0).clamp(0.0, 1.0);
                let rgba = ctrl.set_hsva(next);
                emit_change(rgba);
                emit_commit(rgba);
            }
        })
        .on_key(
            InteractionEvent::KeyDown,
            color_area_key_handler(
                ColorAreaControl::Surface,
                ctrl,
                disabled_copy,
                is_rtl,
                emit_change,
                emit_commit,
            ),
        )
        .child(hue_base_layer)
        .child(sat_gradient)
        .child(val_gradient)
        .child(thumb)
}
