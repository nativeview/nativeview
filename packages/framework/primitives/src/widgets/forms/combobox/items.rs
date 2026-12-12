//! Compound [`Item`] and [`Empty`] slots for [`super`] (`combobox`).

use std::borrow::Cow;
use std::rc::Rc;

use nativeview_reactive::{create_effect, on_cleanup, try_use_context, untrack, Callback};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaLive, AriaRole, AriaTriState, Interaction};
use nativeview_view::{
    component, table_fn, AnyModifier, AriaProps, ChildrenFn, ModifierList, Node, OptProp,
    OptTextProp, Prop, Show, View,
};

use crate::pressable::{PressActivationKeys, Pressable};

use super::{ComboboxContext, ComboboxOption, ComboboxState};

#[cfg(feature = "web-html")]
fn highlighted_data_attr(highlighted: Prop<bool>) -> ModifierList {
    use nativeview_view::table_effect;
    use nativeview_web_html::{DataAttrList, HtmlDataAttrs};
    ModifierList::new().with(table_effect(highlighted, |tx, node, active: &bool| {
        if *active {
            let list = DataAttrList::from_pairs(vec![("highlighted".to_owned(), "true".to_owned())]);
            tx.edit::<HtmlDataAttrs>(node).entries(Some(&list));
        } else if tx.store().has::<HtmlDataAttrs>(node) {
            tx.detach::<HtmlDataAttrs>(node);
        }
    }))
}

#[cfg(not(feature = "web-html"))]
#[inline]
fn highlighted_data_attr(_highlighted: Prop<bool>) -> ModifierList {
    ModifierList::new()
}

/// Selectable option inside [`super::Content`], filtered dynamically against the enclosing
/// [`super::Root`] query and tracked for keyboard navigation and `aria-activedescendant`.
#[component]
pub fn Item(
    #[prop(into)] value: String,
    #[prop(default)] label: OptTextProp,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    children: ChildrenFn,
) -> impl View {
    let ctx = try_use_context::<ComboboxContext>();
    let label_copy = label.into_copy();
    let disabled_copy = disabled.into_copy();
    let tid_copy = test_id.into_copy();
    let class_copy = class.into_copy();
    let nv_copy = nv_style.into_copy();

    if let Some(c) = ctx.as_ref() {
        let initial_label = untrack(|| label_copy.get())
            .map(Cow::into_owned)
            .unwrap_or_else(|| value.clone());
        let initial_disabled = untrack(|| disabled_copy.get());
        c.label_cache
            .borrow_mut()
            .insert(value.clone(), initial_label.clone());
        c.state.with_mut(|s| {
            s.register_option(ComboboxOption {
                value: value.clone(),
                label: initial_label,
                disabled: initial_disabled,
            });
        });

        if disabled_copy.is_reactive() || label_copy.is_reactive() {
            let state_eff = c.state;
            let cache_eff = Rc::clone(&c.label_cache);
            let val_eff = value.clone();
            create_effect(move || {
                let lbl = label_copy
                    .get()
                    .map(Cow::into_owned)
                    .unwrap_or_else(|| val_eff.clone());
                let dis = disabled_copy.get();
                cache_eff.borrow_mut().insert(val_eff.clone(), lbl.clone());
                state_eff.with_mut(|s| {
                    s.register_option(ComboboxOption {
                        value: val_eff.clone(),
                        label: lbl,
                        disabled: dis,
                    });
                });
            });
        }

        let state_drop = c.state;
        let val_drop = value.clone();
        on_cleanup(move || {
            if state_drop.is_alive() {
                state_drop.with_mut(|s| s.unregister_option(&val_drop));
            }
        });
    }

    let visible = Prop::Derived(Box::new({
        let ctx = ctx.clone();
        let val_vis = value.clone();
        move || {
            ctx.as_ref()
                .map_or(true, |c| c.state.with(|s| s.is_value_visible(&val_vis)))
        }
    }));

    Show::new(visible, move || {
        let val = value.clone();
        let selected = ctx.as_ref().map(|c| {
            let s = c.value;
            let v = val.clone();
            OptProp::Derived(Box::new(move || {
                Some(if s.get().as_deref() == Some(v.as_str()) {
                    AriaTriState::True
                } else {
                    AriaTriState::False
                })
            }))
        });
        let option_id = ctx
            .as_ref()
            .map(|c| {
                OptTextProp::Static(Some(Cow::Owned(ComboboxState::option_id(&c.base_id, &val))))
            })
            .unwrap_or_default();
        let mut mods = ModifierList::new();
        mods.push(AnyModifier::new(table_fn(|tx, node| {
            tx.edit::<Interaction>(node).keep_focus_on_press(true);
        })));
        if let Some(c) = ctx.as_ref() {
            let state_hl = c.state;
            let v_hl = val.clone();
            let is_hl = Prop::Derived(Box::new(move || {
                !disabled_copy.get()
                    && state_hl.with(|s| s.highlighted_option().is_some_and(|o| o.value == v_hl))
            }));
            mods.extend_list(highlighted_data_attr(is_hl));
        }

        let on_press = ctx.as_ref().map(|c| {
            let c = c.clone();
            let v = val.clone();
            Callback::new(move |()| {
                if !untrack(|| disabled_copy.get() || c.disabled.get()) {
                    let lbl = untrack(|| label_copy.get()).map(Cow::into_owned);
                    c.select(v.clone(), lbl);
                }
            })
        });

        let mut b = Pressable::builder()
            .disabled(disabled_copy)
            .role(AriaRole::Option)
            .activation_keys(PressActivationKeys::None)
            .id(option_id)
            .test_id(move || tid_copy.get())
            .data_slot("combobox-item")
            .class(move || class_copy.get())
            .nv_style(OptProp::Derived(Box::new(move || nv_copy.get())))
            .with(mods)
            .children(children.call());
        if let Some(sel) = selected {
            b = b.aria_selected(sel);
        }
        if let Some(cb) = on_press {
            b = b.on_press(cb);
        }
        b.build()
    })
}

/// Empty-state slot inside [`super::Content`], mounted only when zero [`Item`]s match the active
/// query.
#[component]
pub fn Empty(
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    children: ChildrenFn,
) -> impl View {
    let ctx = try_use_context::<ComboboxContext>();
    let tid_copy = test_id.into_copy();
    let class_copy = class.into_copy();
    let nv_copy = nv_style.into_copy();
    let is_empty = Prop::Derived(Box::new({
        let ctx = ctx.clone();
        move || ctx.as_ref().is_some_and(|c| c.state.with(ComboboxState::is_empty))
    }));
    Show::new(is_empty, move || {
        let mut node = Node::new()
            .test_id(move || tid_copy.get())
            .data_slot("combobox-empty")
            .aria(AriaProps::new().live(AriaLive::Polite))
            .class(move || class_copy.get());
        if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
            node = node.style(move || nv_copy.get().unwrap_or_default());
        }
        node.child(children.call())
    })
}
