//! Buttons and links that work with the keyboard too.

use std::borrow::Cow;

use nativeview_abi::InteractionEvent;
use nativeview_primitives::is_activation_key;
use nativeview_store::NodeId;
use nativeview_tables::tables::{AriaRole, Interaction};
use nativeview_view::{AriaProps, Modifier, MountCx, Node};

/// Can be reached with Tab.
pub(crate) struct Reachable;

impl Modifier for Reachable {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        cx.tx.edit::<Interaction>(node).focusable(true).tab_index(Some(0));
    }
}

/// Makes `node` a `role` that runs `run` on a press, and on Enter or Space.
pub(crate) fn pressable(
    node: Node,
    role: AriaRole,
    label: impl Into<Cow<'static, str>>,
    run: impl Fn() + Clone + 'static,
) -> Node {
    let label: Cow<'static, str> = label.into();
    let by_key = run.clone();
    node.aria(AriaProps::new().role(role).label(label))
        .with(Reachable)
        .on_press(move |_| run())
        .on_key(InteractionEvent::KeyDown, move |cx| {
            if is_activation_key(cx.event()) {
                cx.prevent_default();
                by_key();
            }
        })
}
