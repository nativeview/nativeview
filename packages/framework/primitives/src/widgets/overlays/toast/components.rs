//! Compound Toast view components (`Provider`, `Viewport`, `Root`, `Title`, `Description`,
//! `Action`, `Close`) and context hook [`use_toast_controller`].

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::InteractionEvent;
use nativeview_reactive::{Callback, on_cleanup, provide_context, try_use_context, untrack};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{
    AriaLive, AriaRole, Interaction, Overlay, OverlayFlags, OverlayLayer,
};
use nativeview_view::{
    AnyModifier, AnyView, AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop,
    TypedEventModifier, View, component, table_effect, use_style_env,
};

use super::{ToastController, ToastPriority};
use crate::pressable::Pressable;

/// How far past a card and its buttons the pointer still holds the timer, in logical pixels.
///
/// [`Root`], [`Action`] and [`Close`] grow by it with `hit_outset`, so a `hit_outset` of your own
/// replaces it. What lies behind the grown area gets no clicks, so a [`Root`] only grows for a
/// pointer that can hover. On the web the area also lies over a neighbour that was painted before:
/// keep cards and buttons this far apart, as `gap-2` does, or give them a smaller `hit_outset`.
pub const HOLD_REACH_PX: f32 = 8.0;

/// Returns the nearest enclosing [`ToastController`], if mounted inside a [`Provider`].
#[inline]
pub fn use_toast_controller() -> Option<ToastController> {
    try_use_context::<ToastController>()
}

/// Puts the reach of `reach()` below `class`.
fn with_hold_reach(class: Prop<StyleSpec>, reach: impl Fn() -> f32 + 'static) -> Prop<StyleSpec> {
    let class = class.into_copy();
    Prop::Derived(Box::new(move || {
        StyleSpec::from_owned(TypedStyle::new().hit_outset(reach())).merge(class.get())
    }))
}

/// Root provider installing a [`ToastController`] in context.
#[component]
pub fn Provider(#[prop(default = 5)] max_visible: usize, children: AnyView) -> impl View {
    provide_context(ToastController::<()>::new(max_visible));
    children
}

#[derive(Clone)]
struct ToastViewportPauseTracker {
    hovered: Rc<Cell<bool>>,
    focus_count: Rc<Cell<u32>>,
    sync: Rc<dyn Fn(bool)>,
}

impl ToastViewportPauseTracker {
    fn set_hovered(&self, hovered: bool) {
        self.hovered.set(hovered);
        (self.sync)(hovered || self.focus_count.get() > 0);
    }

    fn on_focus(&self) {
        self.focus_count
            .set(self.focus_count.get().saturating_add(1));
        (self.sync)(true);
    }

    fn on_blur(&self) {
        self.focus_count
            .set(self.focus_count.get().saturating_sub(1));
        (self.sync)(self.hovered.get() || self.focus_count.get() > 0);
    }

    fn reset(&self) {
        self.hovered.set(false);
        self.focus_count.set(0);
        (self.sync)(false);
    }
}

fn push_focus_pause_with_tracker(mods: &mut ModifierList, tracker: ToastViewportPauseTracker) {
    let is_focused = Rc::new(Cell::new(false));
    let (f_flag, b_flag, c_flag) = (Rc::clone(&is_focused), Rc::clone(&is_focused), is_focused);
    let (t_focus, t_blur) = (tracker.clone(), tracker.clone());
    mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
        event: InteractionEvent::Focus,
        listener: Rc::new(move |_| {
            if !f_flag.replace(true) {
                t_focus.on_focus();
            }
        }),
    }));
    mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
        event: InteractionEvent::Blur,
        listener: Rc::new(move |_| {
            if b_flag.replace(false) {
                t_blur.on_blur();
            }
        }),
    }));
    on_cleanup(move || {
        if c_flag.replace(false) {
            tracker.on_blur();
        }
    });
}

fn push_focus_pause_modifiers(mods: &mut ModifierList) {
    if let Some(tracker) = try_use_context::<ToastViewportPauseTracker>() {
        push_focus_pause_with_tracker(mods, tracker);
    }
}

/// Top-layer region hosting active toasts (`OverlayLayer::Toast`, `OverlayFlags::MANUAL`, plus
/// `OverlayFlags::OPEN` whenever `open` is `true` or the enclosing [`ToastController`] is non-empty).
///
/// Hoisted above `OverlayLayer::Modal` in `TopLayerIndex` and Web top layer so toasts remain
/// interactive above open modal dialogs and sheets. Automatically pauses auto-dismiss timers while
/// focused or hovered, up to [`HOLD_REACH_PX`] beside a [`Root`] and its buttons, and resets
/// `paused` of the [`ToastController`] to `false` on unmount. An `on_pause_change` that was created in
/// the scope that unmounts is not called then: resume your own queue in an `on_cleanup`.
#[component]
pub fn Viewport(
    #[prop(default)] open: OptProp<bool>,
    #[prop(optional, strip_option, into)] on_pause_change: Option<Callback<bool>>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let ctrl = use_toast_controller();
    let open_copy = open.into_copy();
    let nv_copy = nv_style.into_copy();
    let mut mods = ModifierList::new();

    let is_open = Prop::Derived(Box::new(move || {
        open_copy
            .get()
            .unwrap_or_else(|| ctrl.is_none_or(|c| !c.is_empty()))
    }));

    // Mount in `OverlayLayer::Toast` (`MANUAL`) so toasts promote above open modals without
    // hijacking Escape or light-dismiss from modals/popovers.
    mods.push(AnyModifier::new(table_effect(
        is_open,
        move |tx, node, &active| {
            let flags = if active {
                OverlayFlags::OPEN | OverlayFlags::MANUAL
            } else {
                OverlayFlags::MANUAL
            };
            tx.edit::<Overlay>(node)
                .layer(OverlayLayer::Toast)
                .options(flags);
            #[cfg(feature = "web-html")]
            {
                use nativeview_web_html::{HtmlSemantics, PopoverMode};
                tx.edit::<HtmlSemantics>(node)
                    .popover(Some(PopoverMode::Manual))
                    .data_nv_open(active);
            }
        },
    )));

    if on_pause_change.is_some() || ctrl.is_some() {
        let sync: Rc<dyn Fn(bool)> = Rc::new(move |paused| {
            if let Some(cb) = on_pause_change {
                let _ = cb.try_call(paused);
            } else if let Some(c) = ctrl {
                c.set_paused(paused);
            }
        });
        let tracker = ToastViewportPauseTracker {
            hovered: Rc::new(Cell::new(false)),
            focus_count: Rc::new(Cell::new(0)),
            sync,
        };
        provide_context(tracker.clone());

        let t_enter = tracker.clone();
        mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
            event: InteractionEvent::PointerEnter,
            listener: Rc::new(move |_| t_enter.set_hovered(true)),
        }));
        let t_leave = tracker.clone();
        mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
            event: InteractionEvent::PointerLeave,
            listener: Rc::new(move |_| t_leave.set_hovered(false)),
        }));
        push_focus_pause_with_tracker(&mut mods, tracker.clone());
        on_cleanup(move || {
            tracker.reset();
        });
    }
    mods.extend_list(with);

    let mut node = Node::new()
        .test_id(test_id)
        .data_slot("toast-viewport")
        .aria(
            AriaProps::new()
                .role(AriaRole::Region)
                .label(accessibility_label),
        )
        .class(class)
        .with(mods);
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}

/// Single toast item container emitting reactive `status`/`polite` or `alert`/`assertive` ARIA
/// semantics (updating live when a keyed toast transitions severity, e.g. `loading` -> `danger`).
#[component]
pub fn Root(
    #[prop(default)] priority: Prop<ToastPriority>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let priority_copy = priority.into_copy();
    let nv_copy = nv_style.into_copy();
    // A finger does not hover, so there the page keeps its touches right up to the card.
    let class = with_hold_reach(class, || {
        if use_style_env().coarse_pointer {
            0.0
        } else {
            HOLD_REACH_PX
        }
    });
    let mut mods = ModifierList::new();
    push_focus_pause_modifiers(&mut mods);
    mods.extend_list(with);
    let mut node = Node::new()
        .test_id(test_id)
        .data_slot("toast-root")
        .aria(
            AriaProps::new()
                .role(move || match priority_copy.get() {
                    ToastPriority::Polite => AriaRole::Status,
                    ToastPriority::Assertive => AriaRole::Alert,
                })
                .live(move || match priority_copy.get() {
                    ToastPriority::Polite => AriaLive::Polite,
                    ToastPriority::Assertive => AriaLive::Assertive,
                }),
        )
        .class(class)
        .with(mods);
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}

/// Toast title slot (`data-slot="toast-title"`).
#[component]
pub fn Title(#[prop(default)] class: Prop<StyleSpec>, children: AnyView) -> impl View {
    Node::new()
        .data_slot("toast-title")
        .class(class)
        .child(children)
}

/// Toast description slot (`data-slot="toast-description"`).
#[component]
pub fn Description(#[prop(default)] class: Prop<StyleSpec>, children: AnyView) -> impl View {
    Node::new()
        .data_slot("toast-description")
        .class(class)
        .child(children)
}

/// Interactive action button inside a toast (e.g. `"Undo"` or `"Retry"`).
///
/// Invokes `on_action` on press and, when `dismiss_on_press` is `true` and `toast_id` is `Some`,
/// dismisses the toast via `on_dismiss` or the enclosing [`ToastController`].
#[component]
pub fn Action(
    #[prop(optional, strip_option)] toast_id: Option<u64>,
    #[prop(default = true)] dismiss_on_press: bool,
    #[prop(optional, strip_option, into)] on_action: Option<Callback<()>>,
    #[prop(optional, strip_option, into)] on_dismiss: Option<Callback<u64>>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let ctrl = use_toast_controller();
    let on_press = Callback::new(move |()| {
        if let Some(cb) = on_action {
            let _ = cb.try_call(());
        }
        if dismiss_on_press && let Some(id) = toast_id {
            if let Some(cb) = on_dismiss {
                let _ = cb.try_call(id);
            } else if let Some(c) = ctrl {
                let _ = c.dismiss(id);
            }
        }
    });
    let mut mods = ModifierList::new();
    push_focus_pause_modifiers(&mut mods);
    mods.extend_list(with);
    Pressable::builder()
        .test_id(test_id)
        .data_slot("toast-action")
        .accessibility_label(accessibility_label)
        .on_press(on_press)
        .class(with_hold_reach(class, || HOLD_REACH_PX))
        .nv_style(nv_style)
        .with(mods)
        .children(children)
        .build()
}

/// Toast close button dismissing `toast_id` from `on_dismiss` or the enclosing [`ToastController`].
#[component]
pub fn Close(
    toast_id: u64,
    #[prop(optional, strip_option, into)] on_dismiss: Option<Callback<u64>>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let ctrl = use_toast_controller();
    let on_press = if let Some(cb) = on_dismiss {
        Some(Callback::new(move |()| {
            let _ = cb.try_call(toast_id);
        }))
    } else {
        ctrl.map(|c| {
            Callback::new(move |()| {
                let _ = c.dismiss(toast_id);
            })
        })
    };
    let mut mods = ModifierList::new();
    push_focus_pause_modifiers(&mut mods);
    mods.extend_list(with);
    let mut b = Pressable::builder()
        .test_id(test_id)
        .data_slot("toast-close")
        .accessibility_label(accessibility_label)
        .class(with_hold_reach(class, || HOLD_REACH_PX))
        .nv_style(nv_style)
        .with(mods)
        .children(children);
    if let Some(cb) = on_press {
        b = b.on_press(cb);
    }
    b.build()
}
