//! Unstyled compound Accordion primitive (`accordion::{Root, Item, Trigger, Content}`).

use std::borrow::Cow;

use nativeview_reactive::{provide_context, try_use_context, untrack, Callback, CopyProp, LocalSignal};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaRole, AriaTriState};
use nativeview_view::{
    component, AnyView, AriaProps, ChildrenFn, ModifierList, Node, OptProp, OptTextProp, Prop,
    Show, View,
};

use crate::id::use_instance_id;
use crate::pressable::Pressable;

/// Selection mode for [`Root`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AccordionType {
    /// At most one item may be open at a time.
    #[default]
    Single,
    /// Multiple items may be open simultaneously.
    Multiple,
}

#[derive(Clone)]
struct AccordionContext {
    kind: AccordionType,
    collapsible: bool,
    open_items: LocalSignal<Vec<String>>,
    on_value_change: Option<Callback<Vec<String>>>,
    id_prefix: String,
}

impl AccordionContext {
    fn is_open(&self, value: &str) -> bool {
        self.open_items.with(|list| list.iter().any(|v| v == value))
    }

    fn toggle(&self, value: &str) {
        let mut next = untrack(|| self.open_items.get());
        let already = next.iter().position(|v| v == value);
        match (self.kind, already) {
            (AccordionType::Single, Some(_)) => {
                if self.collapsible {
                    next.clear();
                } else {
                    return;
                }
            }
            (AccordionType::Single, None) => {
                next.clear();
                next.push(value.to_owned());
            }
            (AccordionType::Multiple, Some(idx)) => {
                next.remove(idx);
            }
            (AccordionType::Multiple, None) => {
                next.push(value.to_owned());
            }
        }
        self.open_items.set(next.clone());
        if let Some(cb) = self.on_value_change {
            let _ = cb.try_call(next);
        }
    }
}

#[derive(Clone)]
struct AccordionItemContext {
    value: String,
    disabled: CopyProp<bool>,
    trigger_id: String,
    content_id: String,
}

/// Root container coordinating single- or multi-item expansion for an Accordion.
#[component]
pub fn Root(
    #[prop(default)] kind: AccordionType,
    #[prop(default = true)] collapsible: bool,
    #[prop(default)] default_value: Vec<String>,
    #[prop(optional, strip_option, into)] on_value_change: Option<Callback<Vec<String>>>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let explicit_id = untrack(|| id.get()).map(Cow::into_owned);
    let id_prefix = use_instance_id("nv-accordion", explicit_id.as_deref());
    let nv_copy = nv_style.into_copy();
    provide_context(AccordionContext {
        kind,
        collapsible,
        open_items: LocalSignal::new(default_value),
        on_value_change,
        id_prefix,
    });

    let mut node = Node::new()
        .data_slot("accordion-root")
        .class(class)
        .with(with);
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}

/// Single collapsible item inside an [`Accordion`](Root).
#[component]
pub fn Item(
    #[prop(into)] value: String,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let prefix = try_use_context::<AccordionContext>()
        .map_or_else(|| String::from("nv-accordion"), |c| c.id_prefix);
    let nv_copy = nv_style.into_copy();
    provide_context(AccordionItemContext {
        trigger_id: format!("{prefix}-trigger-{value}"),
        content_id: format!("{prefix}-content-{value}"),
        value,
        disabled: disabled.into_copy(),
    });

    let mut node = Node::new()
        .data_slot("accordion-item")
        .class(class)
        .with(with);
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}

/// Interactive header button toggling the enclosing [`Item`].
#[component]
pub fn Trigger(
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let acc = try_use_context::<AccordionContext>();
    let item = try_use_context::<AccordionItemContext>();
    let dis_prop = disabled.into_copy();
    let effective_disabled = Prop::Derived(Box::new({
        let item = item.clone();
        move || dis_prop.get() || item.as_ref().is_some_and(|i| i.disabled.get())
    }));
    let expanded = match (acc.as_ref(), item.as_ref()) {
        (Some(a), Some(i)) => {
            let a = a.clone();
            let v = i.value.clone();
            Some(OptProp::Derived(Box::new(move || {
                Some(if a.is_open(&v) {
                    AriaTriState::True
                } else {
                    AriaTriState::False
                })
            })))
        }
        _ => None,
    };
    let on_press = match (acc, item.as_ref()) {
        (Some(a), Some(i)) => {
            let v = i.value.clone();
            Some(Callback::new(move |()| a.toggle(&v)))
        }
        _ => None,
    };

    let mut b = Pressable::builder()
        .disabled(effective_disabled)
        .test_id(test_id)
        .data_slot("accordion-trigger")
        .class(class)
        .nv_style(nv_style)
        .with(with)
        .children(children);
    if let Some(i) = item.as_ref() {
        b = b
            .id(OptTextProp::Static(Some(Cow::Owned(i.trigger_id.clone()))))
            .aria_controls(OptTextProp::Static(Some(Cow::Owned(i.content_id.clone()))));
    }
    if let Some(exp) = expanded {
        b = b.aria_expanded(exp);
    }
    if let Some(cb) = on_press {
        b = b.on_press(cb);
    }
    b.build()
}

/// Region content displayed while the enclosing [`Item`] is expanded.
#[component]
pub fn Content(
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    children: ChildrenFn,
) -> impl View {
    let acc = try_use_context::<AccordionContext>();
    let item = try_use_context::<AccordionItemContext>();
    let class_copy = class.into_copy();
    let nv_style_copy = nv_style.into_copy();
    let tid_copy = test_id.into_copy();
    let is_open = Prop::Derived(Box::new({
        let acc = acc.clone();
        let item = item.clone();
        move || match (acc.as_ref(), item.as_ref()) {
            (Some(a), Some(i)) => a.is_open(&i.value),
            _ => false,
        }
    }));
    Show::new(is_open, move || {
        let mut aria = AriaProps::new().role(AriaRole::Region);
        let mut cid = None;
        if let Some(i) = item.as_ref() {
            aria = aria.labelled_by(i.trigger_id.clone());
            cid = Some(i.content_id.clone());
        }
        let mut node = Node::new()
            .test_id(move || tid_copy.get())
            .data_slot("accordion-content")
            .aria(aria)
            .class(move || class_copy.get());
        if let Some(id) = cid {
            node = node.debug_id(id);
        }
        if nv_style_copy.is_reactive() || untrack(|| nv_style_copy.get().is_some()) {
            node = node.style(move || nv_style_copy.get().unwrap_or_default());
        }
        node.child(children.call())
    })
}
