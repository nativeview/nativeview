//! Unstyled compound Select primitive (`select::{Root, Trigger, Value, Content, Item,
//! ItemIndicator}`) with [`PresentationPolicy`] support.

use std::borrow::Cow;

use nativeview_reactive::{provide_context, try_use_context, untrack, Callback, CopyProp};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaHasPopup, AriaRole, AriaTriState, OverlayLayer};
use nativeview_view::{
    component, use_controlled_signal, AnyView, AriaProps, ChildrenFn, ControlledSignal,
    ModifierList, Node, OptProp, OptTextProp, Prop, Show, Text, View,
};

use crate::id::use_instance_id;
use crate::overlay::{overlay_modifiers, use_close_latch, with_overlay_close, CloseLatch};
use crate::presentation::{
    use_presentation_mode, PresentationCaps, PresentationMode, PresentationPolicy,
};
use crate::pressable::Pressable;

#[derive(Clone)]
struct SelectContext {
    value: ControlledSignal<Option<String>>,
    open: ControlledSignal<bool>,
    latch: CloseLatch,
    disabled: CopyProp<bool>,
    presentation: PresentationMode,
    content_id: String,
}

impl SelectContext {
    fn set_open(&self, next: bool) {
        if next {
            if !untrack(|| self.open.get()) {
                self.open.set(true);
            }
        } else {
            let s = self.open.clone();
            let _ = self.latch.close(move || s.set(false));
        }
    }

    fn select(&self, value: String) {
        self.value.set(Some(value));
        self.set_open(false);
    }
}

#[derive(Clone)]
struct SelectItemContext {
    value: String,
}

/// Returns the resolved [`PresentationMode`] for the enclosing [`Root`] select.
#[inline]
pub fn use_select_presentation() -> PresentationMode {
    try_use_context::<SelectContext>().map_or(PresentationMode::Custom, |c| c.presentation)
}

/// Root provider managing selected value, open state, and [`PresentationPolicy`] for a Select.
#[component]
pub fn Root(
    #[prop(default)] value: OptProp<Option<String>>,
    #[prop(default)] default_value: Option<String>,
    #[prop(default)] open: OptProp<bool>,
    #[prop(default = false)] default_open: bool,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] presentation: OptProp<PresentationPolicy>,
    #[prop(optional, strip_option, into)] on_value_change: Option<Callback<Option<String>>>,
    #[prop(optional, strip_option, into)] on_open_change: Option<Callback<bool>>,
    #[prop(default)] id: OptTextProp,
    children: AnyView,
) -> impl View {
    let val_sig = use_controlled_signal(value, default_value, on_value_change);
    let open_sig = use_controlled_signal(open, default_open, on_open_change);
    let open_copy = CopyProp::from_derived({
        let s = open_sig.clone();
        move || s.get()
    });
    let latch = use_close_latch(open_copy);
    let explicit_id = untrack(|| id.get()).map(Cow::into_owned);
    let base_id = use_instance_id("nv-select", explicit_id.as_deref());
    let mode = untrack(|| use_presentation_mode(presentation.get(), PresentationCaps::ALL));

    provide_context(SelectContext {
        value: val_sig,
        open: open_sig,
        latch,
        disabled: disabled.into_copy(),
        presentation: mode,
        content_id: format!("{base_id}-listbox"),
    });

    children
}

/// Interactive button opening the enclosing [`Root`] select popup.
#[component]
pub fn Trigger(
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let ctx = try_use_context::<SelectContext>();
    let dis_prop = disabled.into_copy();
    let effective_disabled = Prop::Derived(Box::new({
        let ctx = ctx.clone();
        move || dis_prop.get() || ctx.as_ref().is_some_and(|c| c.disabled.get())
    }));
    let expanded = ctx.as_ref().map(|c| {
        let s = c.open.clone();
        OptProp::Derived(Box::new(move || {
            Some(if s.get() {
                AriaTriState::True
            } else {
                AriaTriState::False
            })
        }))
    });
    let controls = ctx
        .as_ref()
        .map(|c| OptTextProp::Static(Some(Cow::Owned(c.content_id.clone()))))
        .unwrap_or_default();
    let on_press = ctx.map(|c| {
        Callback::new(move |()| {
            let cur = untrack(|| c.open.get());
            c.set_open(!cur);
        })
    });

    let mut b = Pressable::builder()
        .disabled(effective_disabled)
        .role(AriaRole::ComboBox)
        .test_id(test_id)
        .data_slot("select-trigger")
        .accessibility_label(accessibility_label)
        .aria_haspopup(AriaHasPopup::Listbox)
        .aria_controls(controls)
        .class(class)
        .nv_style(nv_style)
        .with(with)
        .children(children);
    if let Some(exp) = expanded {
        b = b.aria_expanded(exp);
    }
    if let Some(cb) = on_press {
        b = b.on_press(cb);
    }
    b.build()
}

/// Displays the currently selected value or `placeholder`.
#[component]
pub fn Value(
    #[prop(default)] placeholder: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
) -> impl View {
    let ctx = try_use_context::<SelectContext>();
    let placeholder_copy = placeholder.into_copy();
    Text(move || {
        ctx.as_ref()
            .and_then(|c| c.value.get())
            .unwrap_or_else(|| {
                placeholder_copy
                    .get()
                    .map(Cow::into_owned)
                    .unwrap_or_default()
            })
    })
    .data_slot("select-value")
    .class(class)
}

/// Listbox popup content mounted in the popover overlay layer while [`Root`] is open.
#[component]
pub fn Content(
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    children: ChildrenFn,
) -> impl View {
    let ctx = try_use_context::<SelectContext>();
    let class_copy = class.into_copy();
    let nv_style_copy = nv_style.into_copy();
    let tid_copy = test_id.into_copy();
    let is_open = Prop::Derived(Box::new({
        let ctx = ctx.clone();
        move || ctx.as_ref().is_some_and(|c| c.open.get())
    }));
    Show::new(is_open, move || {
        let mut mods = ModifierList::new();
        let mut content_id = None;
        let mut close_hook = None;
        if let Some(c) = ctx.as_ref() {
            let open_copy = CopyProp::from_derived({
                let s = c.open.clone();
                move || s.get()
            });
            let c_close = c.clone();
            let on_close = Callback::new(move |()| c_close.set_open(false));
            mods.extend_list(overlay_modifiers(
                OverlayLayer::Popover,
                open_copy,
                CopyProp::from_static(true),
                CopyProp::from_static(true),
            ));
            content_id = Some(c.content_id.clone());
            close_hook = Some((open_copy, on_close));
        }

        let mut node = Node::new()
            .test_id(move || tid_copy.get())
            .data_slot("select-content")
            .aria(AriaProps::new().role(AriaRole::ListBox))
            .class(move || class_copy.get())
            .with(mods);
        if let Some(cid) = content_id {
            node = node.debug_id(cid);
        }
        if let Some((open_copy, on_close)) = close_hook {
            node = with_overlay_close(node, open_copy, on_close);
        }
        if nv_style_copy.is_reactive() || untrack(|| nv_style_copy.get().is_some()) {
            node = node.style(move || nv_style_copy.get().unwrap_or_default());
        }
        node.child(children.call())
    })
}

/// Selectable option inside [`Content`] (`role="option"`).
#[component]
pub fn Item(
    #[prop(into)] value: String,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let ctx = try_use_context::<SelectContext>();
    provide_context(SelectItemContext {
        value: value.clone(),
    });
    let selected = ctx.as_ref().map(|c| {
        let s = c.value.clone();
        let v = value.clone();
        OptProp::Derived(Box::new(move || {
            Some(if s.get().as_deref() == Some(v.as_str()) {
                AriaTriState::True
            } else {
                AriaTriState::False
            })
        }))
    });
    let on_press = ctx.map(|c| {
        let v = value.clone();
        Callback::new(move |()| c.select(v.clone()))
    });

    let mut b = Pressable::builder()
        .disabled(disabled)
        .role(AriaRole::Option)
        .test_id(test_id)
        .data_slot("select-item")
        .class(class)
        .nv_style(nv_style)
        .with(with)
        .children(children);
    if let Some(sel) = selected {
        b = b.aria_selected(sel);
    }
    if let Some(cb) = on_press {
        b = b.on_press(cb);
    }
    b.build()
}

/// Indicator rendered only when the enclosing [`Item`] is selected.
#[component]
pub fn ItemIndicator(
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    children: ChildrenFn,
) -> impl View {
    let ctx = try_use_context::<SelectContext>();
    let item = try_use_context::<SelectItemContext>();
    let class_copy = class.into_copy();
    let nv_style_copy = nv_style.into_copy();
    let visible = Prop::Derived(Box::new(move || match (ctx.as_ref(), item.as_ref()) {
        (Some(c), Some(i)) => c.value.get().as_deref() == Some(i.value.as_str()),
        _ => false,
    }));
    Show::new(visible, move || {
        let mut node = Node::new()
            .data_slot("select-item-indicator")
            .class(move || class_copy.get());
        if nv_style_copy.is_reactive() || untrack(|| nv_style_copy.get().is_some()) {
            node = node.style(move || nv_style_copy.get().unwrap_or_default());
        }
        node.child(children.call())
    })
}
