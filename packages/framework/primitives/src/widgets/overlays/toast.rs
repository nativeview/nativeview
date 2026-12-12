//! Unstyled headless Toast primitive (`toast::{Provider, Viewport, Root, Title, Description,
//! Action, Close, ToastController, ToastRecord, ToastPriority, use_toast_controller}`).

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use nativeview_abi::InteractionEvent;
use nativeview_reactive::{provide_context, try_use_context, untrack, Callback, LocalSignal};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaLive, AriaRole, Interaction};
use nativeview_view::{
    component, AnyModifier, AnyView, AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop,
    TypedEventModifier, View,
};

use crate::pressable::Pressable;

static NEXT_TOAST_ID: AtomicU64 = AtomicU64::new(1);

/// Live-region announcement priority for a toast notification.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ToastPriority {
    /// Announced politely when idle (`aria-live="polite"`, `role="status"`).
    #[default]
    Polite = 0,
    /// Announced immediately (`aria-live="assertive"`, `role="alert"`).
    Assertive = 1,
}

/// One queued toast notification record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToastRecord {
    /// Unique monotonic toast identifier.
    pub id: u64,
    /// Primary toast title.
    pub title: String,
    /// Optional body description.
    pub description: Option<String>,
    /// ARIA live-region priority.
    pub priority: ToastPriority,
}

/// Reactive headless toast queue controller supporting push, dismiss, clear, and pause-on-hover.
#[derive(Clone)]
pub struct ToastController {
    items: Rc<RefCell<Vec<ToastRecord>>>,
    revision: LocalSignal<u32>,
    paused: LocalSignal<bool>,
    max_visible: usize,
}

impl ToastController {
    /// Creates a new [`ToastController`] keeping at most `max_visible` active toasts.
    #[must_use]
    pub fn new(max_visible: usize) -> Self {
        Self {
            items: Rc::new(RefCell::new(Vec::new())),
            revision: LocalSignal::new(0),
            paused: LocalSignal::new(false),
            max_visible: max_visible.max(1),
        }
    }

    /// Pushes a new toast and returns its unique id.
    pub fn push(
        &self,
        title: impl Into<String>,
        description: Option<String>,
        priority: ToastPriority,
    ) -> u64 {
        let id = NEXT_TOAST_ID.fetch_add(1, Ordering::Relaxed);
        {
            let mut list = self.items.borrow_mut();
            list.push(ToastRecord {
                id,
                title: title.into(),
                description,
                priority,
            });
            while list.len() > self.max_visible {
                list.remove(0);
            }
        }
        self.bump();
        id
    }

    /// Dismisses the toast with `id`; returns `true` if found.
    pub fn dismiss(&self, id: u64) -> bool {
        let removed = {
            let mut list = self.items.borrow_mut();
            let before = list.len();
            list.retain(|t| t.id != id);
            list.len() != before
        };
        if removed {
            self.bump();
        }
        removed
    }

    /// Clears all queued toasts.
    pub fn clear(&self) {
        self.items.borrow_mut().clear();
        self.bump();
    }

    /// Snapshot of currently active toasts (subscribing reactively to queue changes).
    #[must_use]
    pub fn items(&self) -> Vec<ToastRecord> {
        let _ = self.revision.get();
        self.items.borrow().clone()
    }

    /// Whether auto-dismiss timers are currently paused (e.g. pointer hovering viewport).
    #[inline]
    pub fn is_paused(&self) -> bool {
        self.paused.get()
    }

    /// Updates pause state.
    #[inline]
    pub fn set_paused(&self, paused: bool) {
        self.paused.set_if_changed(paused);
    }

    fn bump(&self) {
        let next = untrack(|| self.revision.get()).wrapping_add(1);
        self.revision.set(next);
    }
}

/// Returns the nearest enclosing [`ToastController`], if mounted inside a [`Provider`].
#[inline]
pub fn use_toast_controller() -> Option<ToastController> {
    try_use_context::<ToastController>()
}

/// Root provider installing a [`ToastController`] in context.
#[component]
pub fn Provider(
    #[prop(default = 5)] max_visible: usize,
    children: AnyView,
) -> impl View {
    provide_context(ToastController::new(max_visible));
    children
}

/// Region hosting active toasts; pauses auto-dismiss timers while pointer hovers.
#[component]
pub fn Viewport(
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let ctrl = use_toast_controller();
    let nv_copy = nv_style.into_copy();
    let mut mods = ModifierList::new();
    if let Some(c) = ctrl {
        let c_enter = c.clone();
        mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
            event: InteractionEvent::PointerEnter,
            listener: Rc::new(move |_| c_enter.set_paused(true)),
        }));
        mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
            event: InteractionEvent::PointerLeave,
            listener: Rc::new(move |_| c.set_paused(false)),
        }));
    }
    mods.extend_list(with);

    let mut node = Node::new()
        .data_slot("toast-viewport")
        .aria(AriaProps::new().role(AriaRole::Region).label(accessibility_label))
        .class(class)
        .with(mods);
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}

/// Single toast item container emitting `status`/`polite` or `alert`/`assertive` ARIA semantics.
#[component]
pub fn Root(
    #[prop(default)] priority: ToastPriority,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let nv_copy = nv_style.into_copy();
    let (role, live) = match priority {
        ToastPriority::Polite => (AriaRole::Status, AriaLive::Polite),
        ToastPriority::Assertive => (AriaRole::Alert, AriaLive::Assertive),
    };
    let mut node = Node::new()
        .data_slot("toast-root")
        .aria(AriaProps::new().role(role).live(live))
        .class(class)
        .with(with);
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}

/// Toast title slot (`data-slot="toast-title"`).
#[component]
pub fn Title(#[prop(default)] class: Prop<StyleSpec>, children: AnyView) -> impl View {
    Node::new().data_slot("toast-title").class(class).child(children)
}

/// Toast description slot (`data-slot="toast-description"`).
#[component]
pub fn Description(#[prop(default)] class: Prop<StyleSpec>, children: AnyView) -> impl View {
    Node::new()
        .data_slot("toast-description")
        .class(class)
        .child(children)
}

/// Toast close button dismissing `toast_id` from the enclosing [`ToastController`].
#[component]
pub fn Close(
    toast_id: u64,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    children: AnyView,
) -> impl View {
    let ctrl = use_toast_controller();
    let on_press = ctrl.map(|c| {
        Callback::new(move |()| {
            let _ = c.dismiss(toast_id);
        })
    });
    let mut b = Pressable::builder()
        .data_slot("toast-close")
        .accessibility_label(accessibility_label)
        .class(class)
        .children(children);
    if let Some(cb) = on_press {
        b = b.on_press(cb);
    }
    b.build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toast_controller_caps_queue_and_dismisses() {
        let rt = nativeview_reactive::ReactiveRuntime::new();
        rt.run(|| {
            let ctrl = ToastController::new(2);
            let a = ctrl.push("One", None, ToastPriority::Polite);
            let b = ctrl.push("Two", Some("details".into()), ToastPriority::Assertive);
            let c = ctrl.push("Three", None, ToastPriority::Polite);
            let items = ctrl.items();
            assert_eq!(items.len(), 2);
            assert_eq!(items[0].id, b);
            assert_eq!(items[1].id, c);
            assert!(!ctrl.dismiss(a));
            assert!(ctrl.dismiss(b));
            assert_eq!(ctrl.items().len(), 1);
        });
    }
}
