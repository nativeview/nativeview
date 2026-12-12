//! Unstyled compound Popover primitive (`popover::{Root, Trigger, Content, Close}`) supporting
//! arbitrary custom trigger bodies, controlled/uncontrolled open state, `aria-expanded`,
//! `aria-controls`, top-layer `Overlay` + `"close"` dismissal, and `data-slot="popover-*"`.

use std::borrow::Cow;

use nativeview_reactive::{provide_context, try_use_context, untrack, Callback, CopyProp};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaHasPopup, AriaRole, AriaTriState, OverlayLayer};
use nativeview_view::{
    component, use_controlled_signal, AnyView, AriaProps, ChildrenFn, ControlledSignal,
    ModifierList, Node, OptProp, OptTextProp, Prop, Show, View,
};

use crate::id::use_instance_id;
use crate::overlay::{overlay_modifiers, use_close_latch, with_overlay_close, CloseLatch};
use crate::pressable::Pressable;

#[derive(Clone)]
struct PopoverContext {
    open: ControlledSignal<bool>,
    latch: CloseLatch,
    close_on_escape: CopyProp<bool>,
    close_on_outside: CopyProp<bool>,
    content_id: String,
}

impl PopoverContext {
    fn toggle(&self) {
        let cur = untrack(|| self.open.get());
        self.set_open(!cur);
    }

    fn set_open(&self, next: bool) {
        if next {
            if !untrack(|| self.open.get()) {
                self.open.set(true);
            }
        } else {
            let sig = self.open.clone();
            let _ = self.latch.close(move || sig.set(false));
        }
    }
}

/// Root provider managing controlled or uncontrolled open state for a compound Popover.
#[component]
pub fn Root(
    #[prop(default)] open: OptProp<bool>,
    #[prop(default = false)] default_open: bool,
    #[prop(optional, strip_option, into)] on_open_change: Option<Callback<bool>>,
    #[prop(default = true)] close_on_escape: Prop<bool>,
    #[prop(default = true)] close_on_outside: Prop<bool>,
    #[prop(default)] id: OptTextProp,
    children: AnyView,
) -> impl View {
    let open_sig = use_controlled_signal(open, default_open, on_open_change);
    let open_copy = CopyProp::from_derived({
        let s = open_sig.clone();
        move || s.get()
    });
    let latch = use_close_latch(open_copy);
    let explicit_id = untrack(|| id.get()).map(Cow::into_owned);
    let base_id = use_instance_id("nv-popover", explicit_id.as_deref());

    provide_context(PopoverContext {
        open: open_sig,
        latch,
        close_on_escape: close_on_escape.into_copy(),
        close_on_outside: close_on_outside.into_copy(),
        content_id: format!("{base_id}-content"),
    });

    children
}

/// Interactive trigger toggling the enclosing [`Root`] popover; renders any custom `children`.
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
    let ctx = try_use_context::<PopoverContext>();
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
    let on_press = ctx.map(|c| Callback::new(move |()| c.toggle()));

    let mut b = Pressable::builder()
        .disabled(disabled)
        .test_id(test_id)
        .data_slot("popover-trigger")
        .accessibility_label(accessibility_label)
        .aria_haspopup(AriaHasPopup::Dialog)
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

/// Floating popover content mounted in the popover overlay layer while [`Root`] is open.
#[component]
pub fn Content(
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    children: ChildrenFn,
) -> impl View {
    let ctx = try_use_context::<PopoverContext>();
    let class_copy = class.into_copy();
    let nv_style_copy = nv_style.into_copy();
    let tid_copy = test_id.into_copy();
    let a11y_copy = accessibility_label.into_copy();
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
                c.close_on_escape,
                c.close_on_outside,
            ));
            content_id = Some(c.content_id.clone());
            close_hook = Some((open_copy, on_close));
        }

        let mut node = Node::new()
            .test_id(move || tid_copy.get())
            .data_slot("popover-content")
            .aria(AriaProps::new().role(AriaRole::Dialog).label(move || a11y_copy.get()))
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

/// Interactive button closing the enclosing [`Root`] popover.
#[component]
pub fn Close(
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let ctx = try_use_context::<PopoverContext>();
    let on_press = ctx.map(|c| Callback::new(move |()| c.set_open(false)));
    let mut b = Pressable::builder()
        .disabled(disabled)
        .test_id(test_id)
        .data_slot("popover-close")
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
