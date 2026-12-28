//! Public [`NativeSelect`] primitive emitting a zero-child [`LeafNode`] carrying `nv.select`.

use std::borrow::Cow;
use std::rc::Rc;

use nativeview_abi::{ColorRgba, InteractionEvent};
use nativeview_reactive::{Callback, untrack};
use nativeview_select::decode_select_index;
pub use nativeview_select::{
    Select as SelectTable, SelectEvent, SelectIndex, SelectOptionItem, SelectOptions, SelectValue,
};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, Interaction};
use nativeview_view::{
    AriaProps, LeafNode, ModifierList, OptProp, OptTextProp, Prop, TextProp, TypedEventModifier,
    View, component, table_value,
};

use crate::components::inputs::form_view::use_form_value;
use crate::components::interactive::InteractionProps;
use crate::components::listbox::{
    ListOption, first_enabled_index, last_enabled_index, step_enabled_index,
};
use crate::components::tooltip::{
    apply_tooltip_disabled_pointer_events, merge_aria_describedby, use_tooltip_trigger,
};

/// Native OS select primitive emitting a child-free [`LeafNode`] carrying `nv.select`.
///
/// Web renders native `<select>` + `<option>` elements with controlled snapback, Skia paints via
/// `SelectSkiaSystem`, and caller-supplied `nv_style` forwards directly onto the node without
/// imposing shadow popover/trigger children.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn NativeSelect(
    options: Prop<Vec<ListOption>>,
    #[prop(default)] value: OptTextProp,
    #[prop(default)] placeholder: OptTextProp,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] tint: OptProp<ColorRgba>,
    #[prop(default = true)] focusable: Prop<bool>,
    #[prop(default)] tab_index: OptProp<i16>,
    #[prop(optional, strip_option, into)] name: Option<String>,
    #[prop(optional, strip_option, into)] on_change: Option<Callback<String>>,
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
    let options_copy = options.into_copy();
    let value_copy = value.into_copy();
    let placeholder_copy = placeholder.into_copy();
    let disabled_copy = disabled.into_copy();
    let tint_copy = tint.into_copy();
    let focusable_copy = focusable.into_copy();
    let tab_index_copy = tab_index.into_copy();
    let a11y_copy = accessibility_label.into_copy();
    let aria_desc_copy = aria_describedby.into_copy();
    let nv_style_copy = nv_style.into_copy();

    let mut mods = ModifierList::new();
    let select_row = Prop::Derived(Box::new(move || {
        let cur = value_copy.get();
        let (items, selected_index) = options_copy.with(|opts| {
            let sel = cur
                .as_deref()
                .and_then(|v| opts.iter().position(|o| o.value == v))
                .and_then(|i| i32::try_from(i).ok())
                .unwrap_or(-1);
            let mapped: Vec<SelectOptionItem> = opts
                .iter()
                .map(|o| SelectOptionItem {
                    value: o.value.clone(),
                    label: o.label.clone(),
                    disabled: o.disabled,
                })
                .collect();
            (mapped, sel)
        });
        let options = SelectOptions::new(items);
        SelectValue {
            sizing_labels: options.sizing_labels(),
            options: Some(options),
            selected_index: SelectIndex(selected_index),
            placeholder: placeholder_copy
                .get()
                .map(Cow::into_owned)
                .unwrap_or_default(),
            disabled: disabled_copy.get(),
            label: a11y_copy.get().map(Cow::into_owned).unwrap_or_default(),
            tint: tint_copy.get().map(nativeview_store::Rgba::from),
        }
    }));
    mods.push(table_value::<SelectValue, _>(select_row));

    if let Some(field_name) = name {
        let submitted = TextProp::Derived(Box::new(move || {
            if disabled_copy.get() {
                Cow::Borrowed("")
            } else {
                value_copy.get().unwrap_or(Cow::Borrowed(""))
            }
        }));
        use_form_value(
            Some(field_name.clone()),
            submitted,
            true,
            disabled_copy,
            move |draft| {
                let matched = untrack(|| {
                    options_copy.with(|opts| {
                        opts.iter()
                            .find(|o| !o.disabled && o.value == draft)
                            .map(|o| o.value.clone())
                    })
                });
                if let Some(v) = matched
                    && let Some(handler) = on_change
                {
                    let _ = handler.try_call(v);
                }
            },
        );
        if let Some(target_reg) = crate::parts::form_focus_target(Some(&field_name)) {
            mods.push(target_reg);
        }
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
                .role(AriaRole::ComboBox)
                .label(OptTextProp::Derived(Box::new(move || a11y_copy.get())))
                .described_by(merged_desc),
        )
        .with(
            InteractionProps::new()
                .disabled(disabled_copy)
                .focusable(focusable_copy)
                .tab_index(move || tab_index_copy.get()),
        );

    if nv_style_copy.is_reactive() || nv_style_copy.get().is_some() || tip_ctx.is_some() {
        node = node.style(move || {
            let base = nv_style_copy.get().unwrap_or_default();
            apply_tooltip_disabled_pointer_events(base, disabled_copy.get(), tip_ctx)
        });
    }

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

    if let Some(handler) = on_change {
        let active = Prop::Derived(Box::new(move || !disabled_copy.get()));
        node = node.when(active, move || {
            let change_mod = TypedEventModifier::<SelectTable> {
                event: SelectEvent::Change,
                listener: Rc::new(move |cx| {
                    if untrack(|| disabled_copy.get()) {
                        return;
                    }
                    let Some(idx) = decode_select_index(cx.event().payload()[0]) else {
                        return;
                    };
                    let next_val = untrack(|| {
                        options_copy.with(|opts| {
                            let opt = opts.get(idx)?;
                            (!opt.disabled).then(|| opt.value.clone())
                        })
                    });
                    if let Some(v) = next_val {
                        let _ = handler.try_call(v);
                    }
                }),
            };

            let mut list = ModifierList::new();
            list.push(change_mod);
            if !nativeview_style::PlatformKind::runtime().is_web() {
                list.push(TypedEventModifier::<Interaction> {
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
                        let key = ev.key();
                        if !matches!(key, "ArrowDown" | "ArrowUp" | "Home" | "End") {
                            return;
                        }
                        cx.stop_propagation();
                        let next_val = untrack(|| {
                            let cur = value_copy.get();
                            options_copy.with(|opts| {
                                let cur_idx = cur
                                    .as_deref()
                                    .and_then(|v| opts.iter().position(|o| o.value == v));
                                let next_idx = match key {
                                    "ArrowDown" => {
                                        step_enabled_index(opts.len(), cur_idx, true, false, |i| {
                                            opts[i].disabled
                                        })
                                    }
                                    "ArrowUp" => {
                                        step_enabled_index(opts.len(), cur_idx, false, false, |i| {
                                            opts[i].disabled
                                        })
                                    }
                                    "Home" => first_enabled_index(opts.len(), |i| opts[i].disabled),
                                    "End" => last_enabled_index(opts.len(), |i| opts[i].disabled),
                                    _ => None,
                                }?;
                                (Some(next_idx) != cur_idx).then(|| opts[next_idx].value.clone())
                            })
                        });
                        if let Some(v) = next_val {
                            let _ = handler.try_call(v);
                        }
                    }),
                });
            }
            list
        });
    }

    node
}
