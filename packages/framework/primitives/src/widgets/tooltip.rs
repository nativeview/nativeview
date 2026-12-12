//! Unstyled compound Tooltip primitive (`tooltip::{Root, Trigger, Content}`).

use std::borrow::Cow;
use std::rc::Rc;

use nativeview_abi::InteractionEvent;
use nativeview_reactive::{provide_context, try_use_context, untrack, Callback, CopyProp};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaRole, Interaction, OverlayLayer};
use nativeview_view::{
    component, use_controlled_signal, AnyModifier, AnyView, AriaProps, ChildrenFn,
    ControlledSignal, ModifierList, Node, OptProp, OptTextProp, Prop, Show, TypedEventModifier,
    View,
};

use crate::id::use_instance_id;
use crate::overlay::{overlay_modifiers, use_close_latch, with_overlay_close, CloseLatch};

#[derive(Clone)]
struct TooltipContext {
    open: ControlledSignal<bool>,
    latch: CloseLatch,
    content_id: String,
}

impl TooltipContext {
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
}

/// Root provider managing controlled or uncontrolled visibility for a Tooltip.
#[component]
pub fn Root(
    #[prop(default)] open: OptProp<bool>,
    #[prop(default = false)] default_open: bool,
    #[prop(optional, strip_option, into)] on_open_change: Option<Callback<bool>>,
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
    let base_id = use_instance_id("nv-tooltip", explicit_id.as_deref());
    provide_context(TooltipContext {
        open: open_sig,
        latch,
        content_id: format!("{base_id}-content"),
    });
    children
}

/// Hover/focus trigger that opens the enclosing [`Root`] tooltip and binds `aria-describedby`.
#[component]
pub fn Trigger(
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let ctx = try_use_context::<TooltipContext>();
    let nv_copy = nv_style.into_copy();
    let mut mods = ModifierList::new();
    let mut aria = AriaProps::new();
    if let Some(c) = ctx.as_ref() {
        let c_enter = c.clone();
        mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
            event: InteractionEvent::PointerEnter,
            listener: Rc::new(move |_| c_enter.set_open(true)),
        }));
        let c_leave = c.clone();
        mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
            event: InteractionEvent::PointerLeave,
            listener: Rc::new(move |_| c_leave.set_open(false)),
        }));
        let c_focus = c.clone();
        mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
            event: InteractionEvent::Focus,
            listener: Rc::new(move |_| c_focus.set_open(true)),
        }));
        let c_blur = c.clone();
        mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
            event: InteractionEvent::Blur,
            listener: Rc::new(move |_| c_blur.set_open(false)),
        }));
        aria = aria.described_by(c.content_id.clone());
    }
    mods.extend_list(with);

    let mut node = Node::new()
        .data_slot("tooltip-trigger")
        .aria(aria)
        .class(class)
        .with(mods);
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}

/// Floating tooltip content mounted in the tooltip overlay layer while [`Root`] is open.
#[component]
pub fn Content(
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    children: ChildrenFn,
) -> impl View {
    let ctx = try_use_context::<TooltipContext>();
    let class_copy = class.into_copy();
    let nv_style_copy = nv_style.into_copy();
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
                OverlayLayer::Tooltip,
                open_copy,
                CopyProp::from_static(true),
                CopyProp::from_static(false),
            ));
            cid = Some(c.content_id.clone());
            close_hook = Some((open_copy, on_close));
        }

        let mut node = Node::new()
            .test_id(move || tid_copy.get())
            .data_slot("tooltip-content")
            .aria(AriaProps::new().role(AriaRole::Tooltip))
            .class(move || class_copy.get())
            .with(mods);
        if let Some(id) = cid {
            node = node.debug_id(id);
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
