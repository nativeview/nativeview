//! Keep keyboard focus in view without moving a pointer's target between
//! down and release. Focus and press state are local to this mounted toolbar.
use nativeview_abi::{InteractionEvent, NodeId};
use nativeview_primitives::{
    ScrollIntoViewBehavior, ScrollIntoViewController, ScrollIntoViewOptions,
    use_scroll_into_view_controller,
};
use nativeview_reactive::{StoredValue, on_cleanup};
use nativeview_view::{Modifier, MountCx, Node};

#[derive(Clone, Copy)]
pub(super) struct StripFocus {
    pub(super) scroll: ScrollIntoViewController,
    focused: StoredValue<Option<NodeId>>,
    pressed: StoredValue<Option<NodeId>>,
}

impl StripFocus {
    pub(super) fn new() -> Self {
        Self {
            scroll: use_scroll_into_view_controller(
                ScrollIntoViewOptions::nearest()
                    .padding(super::RING_SPACE)
                    .behavior(ScrollIntoViewBehavior::Instant),
            ),
            focused: StoredValue::new(None),
            pressed: StoredValue::new(None),
        }
    }

    /// The two strips can trade responsibility for horizontal scrolling.
    /// Resolve both ancestors so a strip that just expanded also resets its offset.
    pub(super) fn restore(self) -> bool {
        if self.pressed.get().is_some() {
            return true;
        }
        if let Some(node) = self.focused.get() {
            self.scroll.scroll_to_node(node);
            return true;
        }
        false
    }

    pub(super) fn control(self, key: impl Into<String>) -> Node {
        let mut node = Node::new()
            .with(self.scroll.item(key))
            .with(self)
            .on_pointer(InteractionEvent::PointerDown, move |cx| {
                self.scroll.cancel();
                self.pressed.set(Some(cx.current_target()));
            })
            .on_focus(move |cx| {
                let target = cx.current_target();
                self.focused.set(Some(target));
                // Programmatic and accessibility focus can lack the keyboard
                // flag too. Suppress only the press that caused this focus.
                if self.pressed.get() != Some(target) {
                    self.pressed.set(None);
                    self.scroll.scroll_to_node(target);
                }
            })
            .on_blur(move |cx| self.forget(cx.current_target()));
        for event in [
            InteractionEvent::PointerUp,
            InteractionEvent::PointerCancel,
            InteractionEvent::PointerLeave,
        ] {
            node = node.on_pointer(event, move |cx| {
                if self.pressed.get() == Some(cx.current_target()) {
                    self.pressed.set(None);
                }
            });
        }
        node
    }

    fn forget(self, id: NodeId) {
        for slot in [self.focused, self.pressed] {
            let _ = slot.try_write(|current| {
                if *current == Some(id) {
                    *current = None;
                }
            });
        }
    }
}

impl Modifier for StripFocus {
    fn apply(self, _: &mut MountCx<'_>, node: NodeId) {
        // A plugin can disappear while focused without ever receiving blur.
        on_cleanup(move || self.forget(node));
    }
}
