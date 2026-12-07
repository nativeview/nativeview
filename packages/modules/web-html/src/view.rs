//! Direct `nativeview-view` builders and modifiers for [`WebHtml`] (`nv.web_html`) and
//! [`StreamBoundary`] (`nv.stream_boundary`) (`feature = "view"`).
//!
//! Writes directly into `NodeStore` via `&mut Transaction` (zero VDOM), honoring the
//! `NodeStore` table layout and SSR streaming contracts.

use std::borrow::Cow;

use nativeview_store::{NodeId, Transaction};
use nativeview_style::TypedStyle;
use nativeview_view::{
    table_effect, ChildTarget, IntoOptTextProp, IntoProp, IntoTextProp, LeafNode, Modifier,
    MountCx, Node, OptTextProp, Prop, TextProp, View,
};

use crate::stream_boundary::{StreamBoundary as StreamBoundaryTable, StreamSlotRole};
use crate::WebHtml;

fn apply_text_prop(
    prop: TextProp,
    cx: &mut MountCx<'_>,
    node: NodeId,
    mut write: impl FnMut(&mut Transaction<'_>, NodeId, &str) + 'static,
) {
    match prop {
        TextProp::Static(cow) => write(&mut cx.tx, node, cow.as_ref()),
        reactive => {
            let copy = reactive.into_copy();
            table_effect(copy, move |tx, n, cow: &Cow<'static, str>| {
                write(tx, n, cow.as_ref());
            })
            .apply(cx, node);
        }
    }
}

fn apply_opt_text_prop(
    prop: OptTextProp,
    cx: &mut MountCx<'_>,
    node: NodeId,
    mut write: impl FnMut(&mut Transaction<'_>, NodeId, Option<&str>) + 'static,
) {
    match prop {
        OptTextProp::Static(opt) => write(&mut cx.tx, node, opt.as_deref()),
        reactive => {
            let copy = reactive.into_copy();
            table_effect(copy, move |tx, n, opt: &Option<Cow<'static, str>>| {
                write(tx, n, opt.as_deref());
            })
            .apply(cx, node);
        }
    }
}

// ===========================================================================
// Direct Modifiers
// ===========================================================================

/// Direct [`Modifier`] attaching [`WebHtml`] (`tag`, `html`) onto a [`LeafNode`].
pub struct WebHtmlModifier {
    tag: OptTextProp,
    html: TextProp,
}

impl WebHtmlModifier {
    /// Creates a [`WebHtmlModifier`] writing `tag` and trusted `html` onto a node.
    #[inline]
    pub fn new<M1, M2>(tag: impl IntoOptTextProp<M1>, html: impl IntoTextProp<M2>) -> Self {
        Self {
            tag: tag.into_opt_text_prop(),
            html: html.into_text_prop(),
        }
    }
}

impl Modifier for WebHtmlModifier {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        apply_opt_text_prop(self.tag, cx, node, |tx, n, tag| {
            tx.edit::<WebHtml>(n).tag(tag.unwrap_or(""));
        });
        apply_text_prop(self.html, cx, node, |tx, n, html| {
            tx.edit::<WebHtml>(n).html(html);
        });
    }
}

/// Creates a direct [`WebHtmlModifier`] writing `WebHtml { tag, html }` into `Transaction`.
#[inline]
pub fn web_html_modifier<M1, M2>(
    tag: impl IntoOptTextProp<M1>,
    html: impl IntoTextProp<M2>,
) -> WebHtmlModifier {
    WebHtmlModifier::new(tag, html)
}

/// Direct [`Modifier`] writing [`crate::StreamBoundary::stream_slot`] and
/// [`crate::StreamBoundary::slot_role`] (`data-nv-stream-slot` + `data-nv-slot-role`) into `Transaction`.
pub struct StreamSlotModifier {
    slot_id: TextProp,
    role: Prop<StreamSlotRole>,
}

impl StreamSlotModifier {
    /// Creates a [`StreamSlotModifier`] for `slot_id` and `role`.
    #[inline]
    pub fn new<M1, M2>(
        slot_id: impl IntoTextProp<M1>,
        role: impl IntoProp<StreamSlotRole, M2>,
    ) -> Self {
        Self {
            slot_id: slot_id.into_text_prop(),
            role: role.into_prop(),
        }
    }
}

impl Modifier for StreamSlotModifier {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        if let (TextProp::Static(id), Prop::Static(role)) = (&self.slot_id, &self.role) {
            let id_str = id.as_ref();
            cx.tx
                .edit::<StreamBoundaryTable>(node)
                .stream_slot(id_str)
                .slot_role((!id_str.is_empty()).then_some(*role));
            return;
        }
        let latest_role = std::rc::Rc::new(std::cell::Cell::new(StreamSlotRole::Output));
        match self.role {
            Prop::Static(role) => {
                latest_role.set(role);
            }
            reactive => {
                let role_cell = std::rc::Rc::clone(&latest_role);
                table_effect(reactive, move |tx, n, role| {
                    role_cell.set(*role);
                    let has_slot = tx
                        .store()
                        .try_row::<StreamBoundaryTable>(n)
                        .is_some_and(|r| !r.stream_slot().is_empty());
                    if has_slot {
                        tx.edit::<StreamBoundaryTable>(n).slot_role(Some(*role));
                    }
                })
                .apply(cx, node);
            }
        }
        let role_cell = latest_role;
        apply_text_prop(self.slot_id, cx, node, move |tx, n, id| {
            let role = (!id.is_empty()).then(|| role_cell.get());
            tx.edit::<StreamBoundaryTable>(n)
                .stream_slot(id)
                .slot_role(role);
        });
    }
}

/// Creates a direct [`StreamSlotModifier`] writing `StreamBoundary { stream_slot, slot_role }`.
#[inline]
pub fn stream_slot_modifier<M1, M2>(
    slot_id: impl IntoTextProp<M1>,
    role: impl IntoProp<StreamSlotRole, M2>,
) -> StreamSlotModifier {
    StreamSlotModifier::new(slot_id, role)
}

/// Direct [`Modifier`] writing [`crate::StreamBoundary::suspense`] (`data-nv-suspense`) into `Transaction`.
pub struct SuspenseBoundaryModifier {
    slot_id: TextProp,
}

impl SuspenseBoundaryModifier {
    /// Creates a [`SuspenseBoundaryModifier`] for `slot_id`.
    #[inline]
    pub fn new<M>(slot_id: impl IntoTextProp<M>) -> Self {
        Self {
            slot_id: slot_id.into_text_prop(),
        }
    }
}

impl Modifier for SuspenseBoundaryModifier {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        apply_text_prop(self.slot_id, cx, node, |tx, n, id| {
            tx.edit::<StreamBoundaryTable>(n).suspense(id);
        });
    }
}

/// Creates a direct [`SuspenseBoundaryModifier`] writing `StreamBoundary { suspense: slot_id }`.
#[inline]
pub fn suspense_boundary_modifier<M>(slot_id: impl IntoTextProp<M>) -> SuspenseBoundaryModifier {
    SuspenseBoundaryModifier::new(slot_id)
}

// ===========================================================================
// View Builders
// ===========================================================================

/// Trusted-HTML leaf node ([`LeafNode`] + [`WebHtml`] table).
///
/// Compile-time child-free so callers cannot accidentally attach `NodeStore` children to a node
/// whose inner DOM is owned by `WebHtml::html`.
///
/// # Examples
///
/// ```rust
/// use nativeview_web_html::RawHtml;
///
/// let _article = RawHtml::new("<p>Trusted markup</p>").tag("article");
/// ```
pub struct RawHtml {
    tag: OptTextProp,
    html: TextProp,
    leaf: LeafNode,
}

/// Ergonomic alias for [`RawHtml`].
pub use self::RawHtml as WebHtmlView;

impl RawHtml {
    /// Creates a [`RawHtml`] leaf defaulting to wrapper tag `"div"` (`tag = ""`).
    #[inline]
    pub fn new<M>(html: impl IntoTextProp<M>) -> Self {
        Self {
            tag: OptTextProp::Static(None),
            html: html.into_text_prop(),
            leaf: LeafNode::new(),
        }
    }

    /// Sets the wrapper HTML tag (e.g. `"article"`, `"section"`).
    #[inline]
    pub fn tag<M>(mut self, tag: impl IntoOptTextProp<M>) -> Self {
        self.tag = tag.into_opt_text_prop();
        self
    }

    /// Applies a [`TypedStyle`] onto this leaf node.
    #[inline]
    pub fn style<M>(mut self, style: impl IntoProp<TypedStyle, M>) -> Self {
        self.leaf = self.leaf.style(style);
        self
    }

    /// Sets `DebugId::test_id` onto this leaf node.
    #[inline]
    pub fn test_id<M>(mut self, id: impl IntoOptTextProp<M>) -> Self {
        self.leaf = self.leaf.test_id(id);
        self
    }

    /// Attaches an additional [`Modifier`] onto this leaf node.
    #[inline]
    pub fn with<Mod: Modifier + 'static>(mut self, modifier: Mod) -> Self {
        self.leaf = self.leaf.with(modifier);
        self
    }
}

impl View for RawHtml {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        self.leaf
            .with(WebHtmlModifier {
                tag: self.tag,
                html: self.html,
            })
            .mount(cx, target);
    }
}

/// Declarative Shadow DOM streaming slot container ([`Node`] + [`StreamBoundary`]).
///
/// Emits `StreamBoundary { stream_slot, slot_role }` (`data-nv-stream-slot` + `data-nv-slot-role`)
/// around Stage-1 fallback children or `StreamSlotRole::Input` form controls.
pub struct StreamSlot {
    slot_id: TextProp,
    role: Prop<StreamSlotRole>,
    node: Node,
}

impl StreamSlot {
    /// Creates a [`StreamSlot`] container defaulting to [`StreamSlotRole::Output`].
    #[inline]
    pub fn new<M>(slot_id: impl IntoTextProp<M>) -> Self {
        Self {
            slot_id: slot_id.into_text_prop(),
            role: Prop::Static(StreamSlotRole::Output),
            node: Node::new(),
        }
    }

    /// Overrides the streaming slot role (`Output` vs `Input`).
    #[inline]
    pub fn role<M>(mut self, role: impl IntoProp<StreamSlotRole, M>) -> Self {
        self.role = role.into_prop();
        self
    }

    /// Appends one fallback/input child [`View`] inside this streaming slot.
    #[inline]
    pub fn child<V: View + 'static>(mut self, child: V) -> Self {
        self.node = self.node.child(child);
        self
    }

    /// Appends fallback/input child [`View`]s inside this streaming slot.
    #[inline]
    pub fn children<V: View + 'static>(mut self, children: V) -> Self {
        self.node = self.node.children(children);
        self
    }

    /// Applies a [`TypedStyle`] onto this slot container.
    #[inline]
    pub fn style<M>(mut self, style: impl IntoProp<TypedStyle, M>) -> Self {
        self.node = self.node.style(style);
        self
    }

    /// Sets `DebugId::test_id` onto this slot container.
    #[inline]
    pub fn test_id<M>(mut self, id: impl IntoOptTextProp<M>) -> Self {
        self.node = self.node.test_id(id);
        self
    }

    /// Attaches an additional [`Modifier`] onto this slot container.
    #[inline]
    pub fn with<Mod: Modifier + 'static>(mut self, modifier: Mod) -> Self {
        self.node = self.node.with(modifier);
        self
    }
}

impl View for StreamSlot {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        self.node
            .with(StreamSlotModifier {
                slot_id: self.slot_id,
                role: self.role,
            })
            .mount(cx, target);
    }
}

/// Container [`Node`] wrapper carrying `StreamBoundary { suspense }` (`data-nv-suspense`) and
/// optional streaming slot metadata (`stream_slot` + `slot_role`) for SSR streaming boundaries.
pub struct StreamBoundaryView {
    suspense_id: OptTextProp,
    slot: Option<StreamSlotModifier>,
    node: Node,
}

/// Ergonomic alias inside `nativeview_web_html::view`.
pub use self::StreamBoundaryView as StreamBoundary;

impl StreamBoundaryView {
    /// Creates a `data-nv-suspense` boundary container wrapping child views.
    #[inline]
    pub fn new<M>(suspense_id: impl IntoTextProp<M>) -> Self {
        Self {
            suspense_id: suspense_id.into_text_prop().into_opt_text_prop(),
            slot: None,
            node: Node::new(),
        }
    }

    /// Creates a container streaming slot (`data-nv-stream-slot` + `data-nv-slot-role`) capable of
    /// hosting fallback children directly inside the `<slot>` element.
    #[inline]
    pub fn for_slot<M1, M2>(
        slot_id: impl IntoTextProp<M1>,
        role: impl IntoProp<StreamSlotRole, M2>,
    ) -> Self {
        Self {
            suspense_id: OptTextProp::Static(None),
            slot: Some(StreamSlotModifier::new(slot_id, role)),
            node: Node::new(),
        }
    }

    /// Attaches `data-nv-stream-slot` + `data-nv-slot-role` onto this boundary wrapper.
    #[inline]
    pub fn stream_slot<M1, M2>(
        mut self,
        slot_id: impl IntoTextProp<M1>,
        role: impl IntoProp<StreamSlotRole, M2>,
    ) -> Self {
        self.slot = Some(StreamSlotModifier::new(slot_id, role));
        self
    }

    /// Appends one child [`View`] inside this boundary container.
    #[inline]
    pub fn child<V: View + 'static>(mut self, child: V) -> Self {
        self.node = self.node.child(child);
        self
    }

    /// Appends child [`View`]s inside this boundary container.
    #[inline]
    pub fn children<V: View + 'static>(mut self, children: V) -> Self {
        self.node = self.node.children(children);
        self
    }

    /// Applies a [`TypedStyle`] onto this boundary wrapper.
    #[inline]
    pub fn style<M>(mut self, style: impl IntoProp<TypedStyle, M>) -> Self {
        self.node = self.node.style(style);
        self
    }

    /// Sets `DebugId::test_id` onto this boundary wrapper.
    #[inline]
    pub fn test_id<M>(mut self, id: impl IntoOptTextProp<M>) -> Self {
        self.node = self.node.test_id(id);
        self
    }

    /// Attaches an additional [`Modifier`] onto this boundary wrapper.
    #[inline]
    pub fn with<Mod: Modifier + 'static>(mut self, modifier: Mod) -> Self {
        self.node = self.node.with(modifier);
        self
    }
}

impl View for StreamBoundaryView {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let mut node = self.node;
        match self.suspense_id {
            OptTextProp::Static(None) => {}
            other => {
                node = node.with(SuspenseIdModifier(other));
            }
        }
        if let Some(slot_mod) = self.slot {
            node = node.with(slot_mod);
        }
        node.mount(cx, target);
    }
}

struct SuspenseIdModifier(OptTextProp);

impl Modifier for SuspenseIdModifier {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        apply_opt_text_prop(self.0, cx, node, |tx, n, id| {
            tx.edit::<StreamBoundaryTable>(n)
                .suspense(id.unwrap_or(""));
        });
    }
}
