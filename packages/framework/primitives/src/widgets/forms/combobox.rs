//! Unstyled compound Combobox / Autocomplete primitive (`combobox::{Root, Input, Trigger, Content,
//! Item, Empty, use_combobox_query}`).

use std::borrow::Cow;

use nativeview_reactive::{provide_context, try_use_context, untrack, Callback, CopyProp, LocalSignal};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaHasPopup, AriaRole, AriaTriState, OverlayLayer};
use nativeview_text_input::{TextInput as TextInputTable, TextInputEvent, TextInputValue};
use nativeview_view::{
    component, table_value, use_controlled_signal, AnyView, AriaProps, ChildrenFn,
    ControlledSignal, LeafNode, ModifierList, Node, OptProp, OptTextProp, Prop, Show, View,
};

use crate::id::use_instance_id;
use crate::overlay::{overlay_modifiers, use_close_latch, with_overlay_close, CloseLatch};
use crate::pressable::Pressable;

#[derive(Clone)]
struct ComboboxContext {
    value: ControlledSignal<Option<String>>,
    open: ControlledSignal<bool>,
    query: LocalSignal<String>,
    latch: CloseLatch,
    disabled: CopyProp<bool>,
    content_id: String,
}

impl ComboboxContext {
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

    fn select(&self, val: String, label: Option<String>) {
        self.value.set(Some(val.clone()));
        self.query.set(label.unwrap_or(val));
        self.set_open(false);
    }
}

/// Reads the live filter query string inside a [`Root`] combobox.
#[inline]
pub fn use_combobox_query() -> String {
    try_use_context::<ComboboxContext>().map_or_default(|c| c.query.get())
}

/// Root provider coordinating selected value, live query, and popup open state for a Combobox.
#[component]
pub fn Root(
    #[prop(default)] value: OptProp<Option<String>>,
    #[prop(default)] default_value: Option<String>,
    #[prop(default)] open: OptProp<bool>,
    #[prop(default = false)] default_open: bool,
    #[prop(default = false)] disabled: Prop<bool>,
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
    let explicit = untrack(|| id.get()).map(Cow::into_owned);
    let base = use_instance_id("nv-combobox", explicit.as_deref());

    provide_context(ComboboxContext {
        value: val_sig,
        open: open_sig,
        query: LocalSignal::new(String::new()),
        latch,
        disabled: disabled.into_copy(),
        content_id: format!("{base}-listbox"),
    });
    children
}

/// Native text input (`nv.text_input`) driving the enclosing [`Root`] combobox filter query.
#[component]
pub fn Input(
    #[prop(default)] placeholder: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
) -> impl View {
    let ctx = try_use_context::<ComboboxContext>();
    let placeholder_copy = placeholder.into_copy();
    let nv_copy = nv_style.into_copy();
    let row_prop = Prop::Derived(Box::new({
        let ctx = ctx.clone();
        move || {
            let mut row = TextInputValue::default();
            if let Some(c) = ctx.as_ref() {
                row.value = c.query.get();
                row.read_only = c.disabled.get();
            }
            if let Some(ph) = placeholder_copy.get() {
                row.placeholder = ph.into_owned();
            }
            row
        }
    }));

    let mut aria = AriaProps::new()
        .role(AriaRole::ComboBox)
        .has_popup(AriaHasPopup::Listbox);
    if let Some(c) = ctx.as_ref() {
        let s = c.open.clone();
        aria = aria
            .controls(c.content_id.clone())
            .expanded(move || {
                Some(if s.get() {
                    AriaTriState::True
                } else {
                    AriaTriState::False
                })
            });
    }

    let mut leaf = LeafNode::new()
        .test_id(test_id)
        .data_slot("combobox-input")
        .aria(aria)
        .class(class)
        .with(table_value::<TextInputValue, _>(row_prop));
    if let Some(c) = ctx {
        leaf = leaf.on_event::<TextInputTable>(TextInputEvent::Change, move |cx| {
            let text = cx.event().text().to_owned();
            c.query.set(text);
            c.set_open(true);
        });
    }
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        leaf = leaf.style(move || nv_copy.get().unwrap_or_default());
    }
    leaf
}

/// Toggle button opening or closing the enclosing [`Root`] combobox popup.
#[component]
pub fn Trigger(
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let ctx = try_use_context::<ComboboxContext>();
    let disabled = Prop::Derived(Box::new({
        let ctx = ctx.clone();
        move || ctx.as_ref().is_some_and(|c| c.disabled.get())
    }));
    let on_press = ctx.map(|c| {
        Callback::new(move |()| {
            let cur = untrack(|| c.open.get());
            c.set_open(!cur);
        })
    });
    let mut b = Pressable::builder()
        .disabled(disabled)
        .data_slot("combobox-trigger")
        .accessibility_label(accessibility_label)
        .class(class)
        .nv_style(nv_style)
        .with(with)
        .children(children);
    if let Some(cb) = on_press {
        b = b.on_press(cb);
    }
    b.build()
}

/// Listbox popup content mounted while [`Root`] is open.
#[component]
pub fn Content(
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    children: ChildrenFn,
) -> impl View {
    let ctx = try_use_context::<ComboboxContext>();
    let class_copy = class.into_copy();
    let nv_copy = nv_style.into_copy();
    let tid_copy = test_id.into_copy();
    let is_open = Prop::Derived(Box::new({
        let ctx = ctx.clone();
        move || ctx.as_ref().is_some_and(|c| c.open.get())
    }));
    Show::new(is_open, move || {
        let mut mods = ModifierList::new();
        let mut cid = None;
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
            cid = Some(c.content_id.clone());
            close_hook = Some((open_copy, on_close));
        }
        let mut node = Node::new()
            .test_id(move || tid_copy.get())
            .data_slot("combobox-content")
            .aria(AriaProps::new().role(AriaRole::ListBox))
            .class(move || class_copy.get())
            .with(mods);
        if let Some(id) = cid {
            node = node.debug_id(id);
        }
        if let Some((open_copy, on_close)) = close_hook {
            node = with_overlay_close(node, open_copy, on_close);
        }
        if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
            node = node.style(move || nv_copy.get().unwrap_or_default());
        }
        node.child(children.call())
    })
}

/// Selectable option inside [`Content`].
#[component]
pub fn Item(
    #[prop(into)] value: String,
    #[prop(default)] label: OptTextProp,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let ctx = try_use_context::<ComboboxContext>();
    let label_copy = label.into_copy();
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
        Callback::new(move |()| {
            let lbl = untrack(|| label_copy.get()).map(Cow::into_owned);
            c.select(v.clone(), lbl);
        })
    });
    let mut b = Pressable::builder()
        .disabled(disabled)
        .role(AriaRole::Option)
        .data_slot("combobox-item")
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

/// Empty-state slot inside [`Content`] when no options match the query.
#[component]
pub fn Empty(
    #[prop(default)] class: Prop<StyleSpec>,
    children: AnyView,
) -> impl View {
    Node::new()
        .data_slot("combobox-empty")
        .class(class)
        .child(children)
}
