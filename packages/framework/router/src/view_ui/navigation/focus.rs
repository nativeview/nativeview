//! Focus handoff between a drawer and its originating controls.

use nativeview_abi::InteractionEvent;
use nativeview_engine::focus_query::{is_focusable_node, is_focusable_self};
use nativeview_engine::semantics::StaticSemanticOracle;
use nativeview_reactive::{
    LocalSignal, ScopeId, create_child_scope, current_scope_id, in_scope, is_scope_active,
    provide_context, try_use_context,
};
use nativeview_store::{NodeId, NodeStore, Transaction};
use nativeview_tables::tables::{FocusRequestToken, Interaction, Scroll};
use nativeview_view::{
    AnyView, ChildTarget, Modifier, MountCx, Node, TypedEventModifier, View, table_effect,
};
use std::{cell::Cell, rc::Rc};

use super::DrawerController;

pub(super) fn request_focus(tx: &mut Transaction<'_>, node: NodeId) {
    let previous = tx
        .store()
        .try_row::<Interaction>(node)
        .map_or(FocusRequestToken::None, |i| i.focus_request());
    tx.edit::<Interaction>(node).focus_request(previous.next());
}

pub(super) fn focus_when(active: impl Fn() -> bool + 'static) -> impl Modifier {
    table_effect(active, |tx, node, &requested| {
        if requested {
            tx.edit::<Interaction>(node)
                .focusable(true)
                .tab_index(Some(-1));
            request_focus(tx, node);
        }
    })
}

/// The control in the content of one drawer that held the focus last, with the scope that owns it:
/// a suspended or removed one gets nothing back. The app store has no current-focus column and
/// Focus does not bubble, so every control reports by itself.
///
/// As a context it names the innermost drawer around some content. That content belongs to the
/// drawers further out as well, so each origin passes on what it learns.
#[derive(Clone, Copy)]
pub(super) struct FocusOrigin(LocalSignal<Origin>);

#[derive(Clone, Copy)]
struct Origin {
    last: Option<(ScopeId, NodeId)>,
    outer: Option<FocusOrigin>,
}

impl DrawerController {
    /// Lets this drawer return the focus to a control that a `Show` or `Match` creates later.
    ///
    /// Closing a drawer gives the focus back to the control that had it when the drawer opened. A
    /// drawer watches the controls it is built with and those of every routed screen by itself.
    /// Attach this one with `.with(drawer.focus_source())` where the late control is built, on the
    /// controller of the drawer it opens: in nested drawers that need not be the nearest one. A
    /// drawer around this one learns of the focus too.
    ///
    /// The focus goes to the drawer's content instead when the control is gone, hidden, disabled
    /// or inert by the time the drawer closes.
    ///
    /// ```
    /// use nativeview_reactive::Signal;
    /// use nativeview_router::try_use_drawer;
    /// use nativeview_view::{Node, Show, Text, View};
    ///
    /// fn menu_button(compact: Signal<bool>) -> impl View {
    ///     let drawer = try_use_drawer().expect("inside of a DrawerNavigator");
    ///     Show::new(compact, move || {
    ///         Node::new()
    ///             .on_press(move |_| {
    ///                 drawer.open();
    ///             })
    ///             .with(drawer.focus_source())
    ///             .child(Text("Menu"))
    ///     })
    /// }
    /// ```
    pub fn focus_source(self) -> impl Modifier {
        let scope = current_scope_id();
        TypedEventModifier::<Interaction> {
            event: InteractionEvent::Focus,
            listener: Rc::new(move |cx| {
                if !self.can_handle_back() {
                    self.origin.record(scope, cx.target());
                }
            }),
        }
    }
}

impl FocusOrigin {
    /// The origin of a drawer mounted here, inside of the content of the drawers around it.
    pub fn new() -> Self {
        Self(LocalSignal::new(Origin {
            last: None,
            outer: try_use_context(),
        }))
    }

    fn record(self, scope: ScopeId, node: NodeId) {
        let mut next = Some(self);
        while let Some(origin) = next {
            let outer = origin.0.try_write(|origin| {
                // Nested mounts observe a control each, the innermost first: it knows best when
                // the control goes away.
                if !origin
                    .last
                    .is_some_and(|(owner, last)| last == node && is_scope_active(owner))
                {
                    origin.last = Some((scope, node));
                }
                origin.outer
            });
            next = outer.ok().flatten();
        }
    }

    fn observe(self, cx: &mut MountCx<'_>, mount: impl FnOnce(&mut MountCx<'_>)) {
        let scope = current_scope_id();
        let listener: nativeview_view::EventListener =
            Rc::new(move |cx| self.record(scope, cx.target()));
        super::observe_mount::<Interaction>(cx, mount, |cx, node| {
            if is_focusable_self(cx.store(), node) {
                TypedEventModifier::<Interaction> {
                    event: InteractionEvent::Focus,
                    listener: listener.clone(),
                }
                .apply(cx, node);
            }
        });
    }

    fn target(self, store: &NodeStore) -> Option<NodeId> {
        let (scope, node) = self.0.try_with_untracked(|origin| origin.last).ok()??;
        (is_scope_active(scope) && is_focusable_node(store, &StaticSemanticOracle, node))
            .then_some(node)
    }
}

pub(crate) fn observe_screen(cx: &mut MountCx<'_>, mount: impl FnOnce(&mut MountCx<'_>)) {
    let scroll = crate::try_use_tab_bar().filter(|bar| bar.bottom);
    let render = |cx: &mut MountCx<'_>| {
        if let Some(bar) = scroll {
            super::observe_mount::<Scroll>(cx, mount, |cx, node| {
                if cx
                    .store()
                    .try_row::<Scroll>(node)
                    .is_some_and(|s| s.axes().allow().1)
                {
                    bar.scroll_source().apply(cx, node);
                }
            });
        } else {
            mount(cx);
        }
    };
    if let Some(origin) = try_use_context::<FocusOrigin>() {
        origin.observe(cx, render);
    } else {
        render(cx);
    }
}

pub(super) struct DrawerContent {
    pub shell: Node,
    pub content: AnyView,
    pub drawer: DrawerController,
}

impl View for DrawerContent {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let Some(scope) = create_child_scope(current_scope_id()) else {
            return;
        };
        in_scope(scope, || {
            let drawer = self.drawer;
            let origin = drawer.origin;
            provide_context(origin);
            let was_open = Cell::new(false);
            let main = self
                .shell
                .with(table_effect(
                    move || drawer.can_handle_back(),
                    move |tx, main, &open| {
                        if was_open.replace(open) && !open {
                            if let Some(node) = origin.target(tx.store()) {
                                request_focus(tx, node);
                            } else {
                                tx.edit::<Interaction>(main)
                                    .focusable(true)
                                    .tab_index(Some(-1));
                                request_focus(tx, main);
                            }
                        }
                    },
                ))
                .child(self.content);
            origin.observe(cx, |cx| main.mount(cx, target));
        });
    }
}
