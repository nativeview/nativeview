//! Live swatch preview, Hex/RGB/HSL/OKLCH editable input row, and reactive preset swatch row
//! for [`crate::ColorAreaPicker`].

use std::borrow::Cow;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_reactive::{CopyProp, Memo, ReadSignal, untrack};
use nativeview_store::Rgba;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, CursorKind, FlexWrap, Visual};
use nativeview_view::{AriaProps, For, Node, OptTextProp, Prop, Text, table_effect};

use crate::components::color_area_picker::model::format_hex_string;
use crate::components::color_area_picker::state::ColorAreaHandle;
use crate::components::interactive::InteractionProps;
use crate::theme::use_theme;

/// Builds the live color swatch + Hex/RGB/HSL/OKLCH editable field + format toggle row.
pub fn build_inputs_row(
    ctrl: ColorAreaHandle,
    _alpha_copy: CopyProp<bool>,
    disabled_copy: CopyProp<bool>,
    emit_change: impl Fn(ColorRgba) + Copy + 'static,
    emit_commit: impl Fn(ColorRgba) + Copy + 'static,
) -> Node {
    let preview = Node::new()
        .test_id("color-area-preview")
        .data_slot("color-area-preview")
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .width_px(theme.scaled_control_px(28.0))
                .min_height_px(theme.scaled_control_px(28.0))
                .aspect_ratio(1.0)
                .radius(theme.radius.sm)
                .border(1.0, theme.border.default)
                .flex_shrink(0.0)
        })
        .with(table_effect(
            Prop::Derived(Box::new(move || ctrl.color())),
            |tx, node, &bg: &ColorRgba| {
                tx.edit::<Visual>(node).background(Rgba::from(bg));
            },
        ));

    let mode_toggle = Node::new()
        .test_id("color-area-format-toggle")
        .data_slot("color-area-format-toggle")
        .aria(
            AriaProps::new()
                .role(AriaRole::Button)
                .label("Switch color format"),
        )
        .with(
            InteractionProps::new()
                .focusable(move || !disabled_copy.get())
                .disabled(disabled_copy),
        )
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .padding_xy(theme.spacing.xs, theme.spacing.xs * 0.5)
                .radius(theme.radius.sm)
                .bg(theme.surface.subtle)
                .border(1.0, theme.border.subtle)
                .cursor(if disabled_copy.get() {
                    CursorKind::NotAllowed
                } else {
                    CursorKind::Pointer
                })
                .on_focus_visible_with(|p| p.ring(2.0, theme.border.focus))
        })
        .on_press(move |_| {
            if untrack(|| disabled_copy.get()) {
                return;
            }
            let next = untrack(|| ctrl.format()).next();
            ctrl.set_format(next);
        })
        .child(Text(move || ctrl.format().label()).style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .font_size(theme.typography.caption.size)
                .font_weight(600)
                .color(theme.text.secondary)
        }));

    let readout = build_color_value_editor(ctrl, disabled_copy, emit_change, emit_commit);

    Node::new()
        .data_slot("color-area-inputs")
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .gap(theme.spacing.xs)
        })
        .child(preview)
        .child(readout)
        .child(mode_toggle)
}

#[cfg(feature = "text-input")]
fn build_color_value_editor(
    ctrl: ColorAreaHandle,
    disabled_copy: CopyProp<bool>,
    emit_change: impl Fn(ColorRgba) + Copy + 'static,
    emit_commit: impl Fn(ColorRgba) + Copy + 'static,
) -> Node {
    use crate::components::inputs::text::{InputKind, NativeTextInput};
    let text_prop =
        nativeview_view::TextProp::Derived(Box::new(move || Cow::Owned(ctrl.display_text())));

    Node::new()
        .style(TypedStyle::new().flex_grow(1.0).min_width_px(96.0))
        .child(
            NativeTextInput::builder()
                .value(text_prop)
                .disabled(disabled_copy)
                .input_kind(InputKind::Text)
                .accessibility_label("Color value")
                .test_id("color-area-value-input")
                .nv_style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .width_pct(100.0)
                        .padding_xy(theme.spacing.xs, theme.spacing.xs * 0.5)
                        .radius(theme.radius.sm)
                        .bg(theme.surface.subtle)
                        .border(1.0, theme.border.subtle)
                        .font_size(theme.typography.caption.size)
                        .font_family(theme.typography.code.family.css())
                        .color(theme.text.primary)
                })
                .on_change(move |draft: String| {
                    if let Some(rgba) = ctrl.edit_text(draft) {
                        emit_change(rgba);
                    }
                })
                .on_submit(move |draft: String| {
                    if let Some(rgba) = ctrl.commit_text(&draft) {
                        emit_change(rgba);
                        emit_commit(rgba);
                    }
                })
                .on_blur(move |()| {
                    if let Some(draft) = ctrl.pending_draft_untracked()
                        && let Some(rgba) = ctrl.commit_text(&draft)
                    {
                        emit_change(rgba);
                        emit_commit(rgba);
                    } else {
                        ctrl.reset_hex_draft();
                    }
                })
                .build(),
        )
}

#[cfg(not(feature = "text-input"))]
fn build_color_value_editor(
    ctrl: ColorAreaHandle,
    _disabled_copy: CopyProp<bool>,
    _emit_change: impl Fn(ColorRgba) + Copy + 'static,
    _emit_commit: impl Fn(ColorRgba) + Copy + 'static,
) -> Node {
    Node::new()
        .test_id("color-area-value-input")
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .flex_grow(1.0)
                .padding_xy(theme.spacing.xs, theme.spacing.xs * 0.5)
                .radius(theme.radius.sm)
                .bg(theme.surface.subtle)
                .border(1.0, theme.border.subtle)
        })
        .child(Text(move || ctrl.display_text()).style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .font_size(theme.typography.caption.size)
                .font_family(theme.typography.code.family.css())
                .color(theme.text.primary)
        }))
}

/// Builds the reactive quick-pick preset swatches row using [`For`] so nonempty-to-nonempty
/// swatch updates stay live and never render stale entries.
pub fn build_swatches_row(
    ctrl: ColorAreaHandle,
    swatches_copy: CopyProp<Vec<ColorRgba>>,
    disabled_copy: CopyProp<bool>,
    emit_change: impl Fn(ColorRgba) + Copy + 'static,
    emit_commit: impl Fn(ColorRgba) + Copy + 'static,
) -> Node {
    let keyed_items = Prop::Derived(Box::new(move || {
        swatches_copy.with(|list| {
            list.iter()
                .copied()
                .enumerate()
                .collect::<Vec<(usize, ColorRgba)>>()
        })
    }));

    let swatch_list = For::new(
        keyed_items,
        |(idx, _)| *idx,
        move |entry: ReadSignal<(usize, ColorRgba)>| {
            // Swatches render, label, select, and compare through the picker's alpha policy so a
            // translucent preset still matches (and shows) its opaque value when alpha is off.
            let swatch_color = move || ctrl.normalize(entry.get().1);
            let label = OptTextProp::Derived(Box::new(move || {
                let swatch = swatch_color();
                Some(Cow::Owned(format!(
                    "Select swatch {}",
                    format_hex_string(swatch, swatch.a < 255)
                )))
            }));
            let tid = OptTextProp::Derived(Box::new(move || {
                let (idx, _) = entry.get();
                Some(Cow::Owned(format!("color-area-swatch-{idx}")))
            }));
            // Per-swatch `Memo<bool>` + zero-alloc `table_effect` so dragging SV/Hue/Alpha never
            // rebuilds any swatch's `TypedStyle`.
            let is_selected = Memo::new(move || ctrl.color() == swatch_color());
            Node::new()
                .test_id(tid)
                .aria(AriaProps::new().role(AriaRole::Button).label(label))
                .with(
                    InteractionProps::new()
                        .focusable(move || !disabled_copy.get())
                        .disabled(disabled_copy),
                )
                .style(move || {
                    let theme = use_theme();
                    let swatch = swatch_color();
                    TypedStyle::new()
                        .width_px(theme.scaled_control_px(20.0))
                        .min_height_px(theme.scaled_control_px(20.0))
                        .aspect_ratio(1.0)
                        .radius(theme.radius.sm)
                        .bg(swatch)
                        .border(1.0, theme.border.default)
                        .cursor(if disabled_copy.get() {
                            CursorKind::NotAllowed
                        } else {
                            CursorKind::Pointer
                        })
                        .on_focus_visible_with(|p| p.ring(2.0, theme.border.focus))
                })
                .with(table_effect(
                    Prop::Derived(Box::new(move || {
                        (is_selected.get(), use_theme().border.focus)
                    })),
                    |tx, node, &(selected, accent): &(bool, ColorRgba)| {
                        tx.edit::<Visual>(node)
                            .outline_width(if selected { 2.0 } else { 0.0 })
                            .outline_color(Rgba::from(accent));
                    },
                ))
                .on_press(move |_| {
                    if untrack(|| disabled_copy.get()) {
                        return;
                    }
                    let rgba = ctrl.set_color(swatch_color());
                    emit_change(rgba);
                    emit_commit(rgba);
                })
        },
    );

    Node::new()
        .data_slot("color-area-swatches")
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .flex_row()
                .flex_wrap(FlexWrap::Wrap)
                .gap(theme.spacing.xs)
        })
        .child(swatch_list)
}
