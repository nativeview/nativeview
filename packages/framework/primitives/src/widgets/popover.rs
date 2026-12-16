//! Unstyled compound Popover primitive (`popover::{Root, Trigger, Content, Close}`) supporting
//! arbitrary custom trigger bodies, controlled/uncontrolled open state, `aria-expanded`,
//! `aria-controls`, top-layer `Overlay` + `"close"` dismissal, and `data-slot="popover-*"`.

use std::borrow::Cow;

use nativeview_reactive::{provide_context, try_use_context, untrack, Callback, CopyProp};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{
    AriaHasPopup, AriaRole, AriaTriState, Overlay, OverlayFlags, OverlayLayer, OverlayPlacement,
    OverlayPresentation,
};
use nativeview_view::{
    component, table_effect, use_controlled_signal, AnyModifier, AnyView, AriaProps, ChildrenFn,
    ControlledSignal, ModifierList, Node, OptProp, OptTextProp, Prop, Show, View,
};

use crate::id::use_instance_id;
use crate::overlay::{use_close_latch, with_overlay_close, CloseLatch};
use crate::presentation::{
    use_presentation_mode, PresentationCaps, PresentationMode, PresentationPolicy,
};
use crate::pressable::Pressable;

#[derive(Clone)]
struct PopoverContext {
    open: ControlledSignal<bool>,
    latch: CloseLatch,
    close_on_escape: CopyProp<bool>,
    close_on_outside: CopyProp<bool>,
    content_id: String,
    trigger_anchor_id: String,
    anchor_id: CopyProp<Option<Cow<'static, str>>>,
    placement: CopyProp<OverlayPlacement>,
    offset_px: CopyProp<f32>,
    presentation: CopyProp<Option<PresentationPolicy>>,
}

#[inline]
fn resolve_overlay_presentation(policy: Option<PresentationPolicy>) -> OverlayPresentation {
    match use_presentation_mode(policy, PresentationCaps::CUSTOM_AND_POPUP) {
        PresentationMode::Native | PresentationMode::NativePopup => OverlayPresentation::Native,
        PresentationMode::Custom => OverlayPresentation::Inline,
    }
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
    #[prop(default)] anchor_id: OptTextProp,
    #[prop(default = OverlayPlacement::Bottom)] placement: Prop<OverlayPlacement>,
    #[prop(default = 8.0)] offset_px: Prop<f32>,
    #[prop(default)] presentation: OptProp<PresentationPolicy>,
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
        trigger_anchor_id: format!("{base_id}-trigger"),
        anchor_id: anchor_id.into_copy(),
        placement: placement.into_copy(),
        offset_px: offset_px.into_copy(),
        presentation: presentation.into_copy(),
    });

    children
}

/// Interactive trigger toggling the enclosing [`Root`] popover; renders any custom `children`.
#[component]
pub fn Trigger(
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] anchor_id: OptTextProp,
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
    let resolved_anchor = untrack(|| anchor_id.get())
        .map(Cow::into_owned)
        .or_else(|| {
            ctx.as_ref().map(|c| {
                untrack(|| c.anchor_id.get())
                    .map(Cow::into_owned)
                    .unwrap_or_else(|| c.trigger_anchor_id.clone())
            })
        });
    let mut with = with;
    if let Some(name) = resolved_anchor {
        with.push(AnyModifier::new(table_effect(
            Prop::Static(name),
            |tx, node, anchor: &String| {
                tx.edit::<nativeview_tables::tables::Responsive>(node)
                    .anchor_name(anchor.as_str());
            },
        )));
    }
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
    #[prop(default)] anchor_id: OptTextProp,
    #[prop(default)] placement: OptProp<OverlayPlacement>,
    #[prop(default)] offset_px: OptProp<f32>,
    #[prop(default)] presentation: OptProp<PresentationPolicy>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    children: ChildrenFn,
) -> impl View {
    let ctx = try_use_context::<PopoverContext>();
    let anchor_override = anchor_id.into_copy();
    let placement_override = placement.into_copy();
    let offset_override = offset_px.into_copy();
    let presentation_override = presentation.into_copy();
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
            let c_ov = c.clone();
            let overlay_cfg = Prop::Derived(Box::new(move || {
                let mut flags = OverlayFlags::FLIP | OverlayFlags::SHIFT;
                if open_copy.get() {
                    flags |= OverlayFlags::OPEN;
                }
                if c_ov.close_on_escape.get() {
                    flags |= OverlayFlags::CLOSE_ON_ESCAPE;
                }
                if c_ov.close_on_outside.get() {
                    flags |= OverlayFlags::LIGHT_DISMISS;
                }
                let anchor = anchor_override
                    .get()
                    .or_else(|| c_ov.anchor_id.get())
                    .map(Cow::into_owned)
                    .unwrap_or_else(|| c_ov.trigger_anchor_id.clone());
                let resolved_placement = placement_override.get().unwrap_or_else(|| c_ov.placement.get());
                let resolved_offset = offset_override.get().unwrap_or_else(|| c_ov.offset_px.get());
                let policy = presentation_override.get().or_else(|| c_ov.presentation.get());
                let resolved_pres = resolve_overlay_presentation(policy);
                (flags, anchor, resolved_placement, resolved_offset, resolved_pres)
            }));
            mods.push(AnyModifier::new(table_effect(
                overlay_cfg,
                |tx, node, (flags, anchor, placement, offset_px, pres)| {
                    tx.edit::<Overlay>(node)
                        .layer(OverlayLayer::Popover)
                        .anchor_id(anchor)
                        .placement(*placement)
                        .offset_px(*offset_px)
                        .options(*flags)
                        .presentation(*pres);
                },
            )));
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
