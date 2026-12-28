//! Public [`NativeColorPicker`] primitive emitting a zero-child [`LeafNode`] carrying
//! `nv.color_picker`.

use std::borrow::Cow;
use std::rc::Rc;

use nativeview_abi::{ColorRgba, InteractionEvent};
pub use nativeview_color_picker::{
    ColorPicker as ColorPickerTable, ColorPickerEvent, ColorPickerValue,
};
use nativeview_color_picker::{
    decode_color_payload, format_hex_rgb, format_hex_rgba, normalize_color_alpha, nudge_color_hue,
    parse_hex_color,
};
use nativeview_reactive::{Callback, untrack};
use nativeview_store::Rgba;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::Interaction;
use nativeview_view::{
    AriaProps, LeafNode, ModifierList, OptProp, OptTextProp, Prop, TextProp, TypedEventModifier,
    View, component, table_value,
};

use crate::components::inputs::form_view::use_form_value;
use crate::components::interactive::InteractionProps;
use crate::components::tooltip::{
    apply_tooltip_disabled_pointer_events, merge_aria_describedby, use_tooltip_trigger,
};

/// Native OS color picker primitive emitting a child-free [`LeafNode`] carrying `nv.color_picker`.
///
/// Web renders native `<input type="color">` with `input` (`ColorPickerEvent::Change`) and `change`
/// (`ColorPickerEvent::Commit`) controlled snapback, Skia paints via `ColorPickerSkiaSystem`, and
/// caller-supplied `nv_style` forwards directly onto the node with no imposed `Visual` chrome or
/// `min_*` floors.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn NativeColorPicker(
    #[prop(default = ColorRgba::BLACK)] value: Prop<ColorRgba>,
    #[prop(default = false)] supports_alpha: Prop<bool>,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] tint: OptProp<ColorRgba>,
    #[prop(default = true)] focusable: Prop<bool>,
    #[prop(default)] tab_index: OptProp<i16>,
    #[prop(optional, strip_option, into)] name: Option<String>,
    #[prop(optional, strip_option, into)] on_change: Option<Callback<ColorRgba>>,
    #[prop(optional, strip_option, into)] on_commit: Option<Callback<ColorRgba>>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] aria_describedby: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let tip_ctx = use_tooltip_trigger();
    let tip_target_id =
        crate::components::tooltip::TooltipTriggerContext::resolve_target_id(&id, &test_id);
    let value_copy = value.into_copy();
    let alpha_copy = supports_alpha.into_copy();
    let disabled_copy = disabled.into_copy();
    let tint_copy = tint.into_copy();
    let focusable_copy = focusable.into_copy();
    let tab_index_copy = tab_index.into_copy();
    let a11y_copy = accessibility_label.into_copy();
    let aria_desc_copy = aria_describedby.into_copy();
    let nv_style_copy = nv_style.into_copy();

    let mut mods = ModifierList::new();
    let cp_row = Prop::Derived(Box::new(move || {
        let supports = alpha_copy.get();
        let norm = normalize_color_alpha(Rgba::from(value_copy.get()), supports);
        ColorPickerValue {
            value: norm,
            supports_alpha: supports,
            disabled: disabled_copy.get(),
            label: a11y_copy.get().map(Cow::into_owned).unwrap_or_default(),
            tint: tint_copy.get().map(Rgba::from),
        }
    }));
    mods.push(table_value::<ColorPickerValue, _>(cp_row));

    if let Some(field_name) = name {
        let submitted = TextProp::Derived(Box::new(move || {
            if disabled_copy.get() {
                return Cow::Borrowed("");
            }
            let supports = alpha_copy.get();
            let norm = normalize_color_alpha(Rgba::from(value_copy.get()), supports);
            if supports && norm.a() < 255 {
                let mut buf = [0u8; 9];
                Cow::Owned(format_hex_rgba(norm, &mut buf).to_owned())
            } else {
                let mut buf = [0u8; 7];
                Cow::Owned(format_hex_rgb(norm, &mut buf).to_owned())
            }
        }));
        use_form_value(
            Some(field_name.clone()),
            submitted,
            true,
            disabled_copy,
            move |draft| {
                if let Some(parsed) = parse_hex_color(&draft) {
                    let supports = untrack(|| alpha_copy.get());
                    let resolved = ColorRgba::from(normalize_color_alpha(parsed, supports));
                    if let Some(cb) = on_change {
                        let _ = cb.try_call(resolved);
                    }
                    if let Some(cb) = on_commit {
                        let _ = cb.try_call(resolved);
                    }
                }
            },
        );
        let form_mods = crate::parts::html_invoker_mod(
            OptTextProp::default(),
            OptTextProp::Static(Some(Cow::Owned(field_name))),
            OptTextProp::default(),
            OptTextProp::default(),
            OptTextProp::default(),
            OptTextProp::default(),
            OptTextProp::default(),
        );
        mods.extend_list(form_mods);
    }

    mods.extend_list(with);

    let merged_desc = OptTextProp::Derived(Box::new(move || {
        merge_aria_describedby(aria_desc_copy.get().map(Cow::into_owned), tip_ctx).map(Cow::Owned)
    }));

    let mut node = LeafNode::new()
        .debug_id(id)
        .test_id(test_id)
        .aria(
            AriaProps::new()
                .label(OptTextProp::Derived(Box::new(move || a11y_copy.get())))
                .described_by(merged_desc),
        )
        .with(
            InteractionProps::new()
                .disabled(disabled_copy)
                .focusable(focusable_copy)
                .tab_index(move || tab_index_copy.get()),
        );

    node = node.style(move || {
        let base = nv_style_copy.get().unwrap_or_default();
        apply_tooltip_disabled_pointer_events(base, disabled_copy.get(), tip_ctx)
    });

    node = node.with(mods);

    if let Some(tip) = tip_ctx {
        node = node
            .on_blur(move |_| {
                let _ = tip.on_blur.try_call(());
            })
            .when(
                move || !disabled_copy.get(),
                move || {
                    let target = tip_target_id.clone();
                    TypedEventModifier::<Interaction> {
                        event: nativeview_abi::InteractionEvent::Focus,
                        listener: Rc::new(move |_| {
                            let _ = tip.on_focus_target.try_call(target.clone());
                        }),
                    }
                },
            );
    }

    let emit_change = move |next: ColorRgba| {
        let cur = untrack(|| normalize_color_alpha(Rgba::from(value_copy.get()), alpha_copy.get()));
        if let Some(cb) = on_change
            && Rgba::from(next) != cur
        {
            let _ = cb.try_call(next);
        }
    };
    let emit_commit = move |next: ColorRgba| {
        if let Some(cb) = on_commit {
            let _ = cb.try_call(next);
        }
    };

    if on_change.is_some() {
        node = node.when(
            Prop::Derived(Box::new(move || !disabled_copy.get())),
            move || TypedEventModifier::<ColorPickerTable> {
                event: ColorPickerEvent::Change,
                listener: Rc::new(move |cx| {
                    if untrack(|| disabled_copy.get()) {
                        return;
                    }
                    let supports = untrack(|| alpha_copy.get());
                    let raw = decode_color_payload(cx.event().payload()[0]);
                    let next = ColorRgba::from(normalize_color_alpha(raw, supports));
                    emit_change(next);
                }),
            },
        );
    }

    if on_commit.is_some() || on_change.is_some() {
        node = node.when(
            Prop::Derived(Box::new(move || !disabled_copy.get())),
            move || TypedEventModifier::<ColorPickerTable> {
                event: ColorPickerEvent::Commit,
                listener: Rc::new(move |cx| {
                    if untrack(|| disabled_copy.get()) {
                        return;
                    }
                    let supports = untrack(|| alpha_copy.get());
                    let raw = decode_color_payload(cx.event().payload()[0]);
                    let next = ColorRgba::from(normalize_color_alpha(raw, supports));
                    emit_change(next);
                    emit_commit(next);
                }),
            },
        );
    }

    if !nativeview_style::PlatformKind::runtime().is_web()
        && (on_change.is_some() || on_commit.is_some())
    {
        node = node.when(
            Prop::Derived(Box::new(move || !disabled_copy.get())),
            move || {
                let key_mod = TypedEventModifier::<Interaction> {
                    event: InteractionEvent::KeyDown,
                    listener: Rc::new(move |cx| {
                        let ev = cx.event();
                        if untrack(|| disabled_copy.get())
                            || ev.is_composing()
                            || ev.meta()
                            || ev.ctrl()
                            || ev.alt()
                        {
                            return;
                        }
                        let delta = match ev.key() {
                            "Enter" | " " => 30.0,
                            "ArrowRight" | "ArrowUp" => 15.0,
                            "ArrowLeft" | "ArrowDown" => -15.0,
                            _ => return,
                        };
                        cx.stop_propagation();
                        let next = untrack(|| {
                            let supports = alpha_copy.get();
                            let cur = Rgba::from(value_copy.get());
                            ColorRgba::from(nudge_color_hue(cur, delta, supports))
                        });
                        emit_change(next);
                        emit_commit(next);
                    }),
                };

                let ptr_mod = TypedEventModifier::<Interaction> {
                    event: InteractionEvent::PointerDown,
                    listener: Rc::new(move |cx| {
                        let ev = cx.event();
                        if untrack(|| disabled_copy.get()) || ev.pointer_button() != 0 {
                            return;
                        }
                        let next = untrack(|| {
                            let supports = alpha_copy.get();
                            let cur = Rgba::from(value_copy.get());
                            ColorRgba::from(nudge_color_hue(cur, 30.0, supports))
                        });
                        emit_change(next);
                        emit_commit(next);
                    }),
                };

                (key_mod, ptr_mod)
            },
        );
    }

    node
}
