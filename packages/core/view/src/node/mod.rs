//! Core node primitives: container [`Node`], child-free [`LeafNode`], and single-node [`Text`].

mod anchor;
mod fast_lanes;

use nativeview_reactive::{
    create_effect_with_payload_in_scope, current_scope_id, on_node_cleanup_in_scope,
};
use nativeview_store::NodeId;
use nativeview_style::{StyleOverrideMask, TypedStyle};
use nativeview_tables::tables::TextContent;
use smallvec::SmallVec;

use crate::context::{with_mount_cx, ChildTarget, MountCx};
use crate::modifier::{Modifier, ModifierList};
use crate::prop::{IntoTextProp, OptProp, Prop, TextProp};
use crate::region::RegionId;
use crate::view::{AnyView, View};

/// Static, required-reactive, or optional-reactive style slot on [`ElementCore`].
#[derive(Default)]
pub(crate) enum ElementStyle {
    #[default]
    None,
    Required(Prop<TypedStyle>),
    Optional(OptProp<TypedStyle>),
}

fn apply_reactive_style_opt(
    payload: &mut dyn core::any::Any,
    node: NodeId,
    next: Option<&TypedStyle>,
    prev: &mut Option<TypedStyle>,
    prev_overrides: &mut Option<StyleOverrideMask>,
) {
    let mut applied = false;
    let mut next_overrides = None;
    let _ = with_mount_cx(payload, |cx| {
        if !cx.tx.store().is_live(node) {
            return;
        }
        let overrides = cx.style_overrides(node).copied();
        match next {
            Some(style) => {
                if let Some(ref old) = *prev {
                    old.clear_diff_from(Some(style), &mut cx.tx, node, overrides.as_ref());
                }
                style.apply_to_tx_with_prev_and_overrides(
                    prev.as_ref(),
                    prev_overrides.as_ref(),
                    &mut cx.tx,
                    node,
                    overrides.as_ref(),
                );
                next_overrides = overrides;
                applied = true;
            }
            None => {
                if let Some(ref old) = *prev {
                    old.clear_diff_from(None, &mut cx.tx, node, overrides.as_ref());
                    next_overrides = overrides;
                    applied = true;
                }
            }
        }
    });
    if applied {
        *prev = next.cloned();
        *prev_overrides = next_overrides;
    }
}

/// Shared configuration backing both [`Node`] and [`LeafNode`] with zero duplicated logic.
#[derive(Default)]
pub(crate) struct ElementCore {
    pub(crate) style: ElementStyle,
    pub(crate) override_mask: StyleOverrideMask,
    pub(crate) modifiers: ModifierList,
}

impl ElementCore {
    /// Allocates one `NodeStore` node, registers its lifecycle cleanup, records standalone
    /// [`StyleOverrideMask`] BEFORE applying `.style(...)`, applies `.style(...)`, and runs all
    /// attached modifiers.
    pub(crate) fn mount_node(
        self,
        cx: &mut MountCx<'_>,
        target: &mut ChildTarget<'_>,
    ) -> NodeId {
        let node = cx.tx.create();
        #[cfg(any(test, feature = "probe"))]
        {
            cx.probe.nodes_mounted += 1;
        }
        target.push_node(cx, node);

        let scope = current_scope_id();
        cx.set_node_scope(node, scope);
        on_node_cleanup_in_scope(scope, scope, move |payload, _| {
            let _ = with_mount_cx(payload, |cx| {
                cx.destroy_node(node);
            });
        });

        // CRITICAL: Record fast-lane `StyleOverrideMask` and apply modifiers BEFORE `.style(...)`
        // so module modifiers calling `cx.mark_style_override*` (e.g. `AdaptiveBgOverride`,
        // `ScrollProps`) take effect before static `.style(...)` writes unmasked fields.
        if !self.override_mask.is_empty() {
            cx.merge_style_override(node, &self.override_mask);
        }

        self.modifiers.apply(cx, node);
        if cx.scope_is_faulted() {
            return node;
        }

        match self.style {
            ElementStyle::None | ElementStyle::Optional(OptProp::Static(None)) => {}
            ElementStyle::Required(Prop::Static(style))
            | ElementStyle::Optional(OptProp::Static(Some(style))) => {
                let overrides = cx.style_overrides(node).copied();
                style.apply_to_tx_with_prev(None, &mut cx.tx, node, overrides.as_ref());
            }
            ElementStyle::Required(reactive_style) => {
                let mut prev: Option<TypedStyle> = None;
                let mut prev_overrides: Option<StyleOverrideMask> = None;
                create_effect_with_payload_in_scope(scope, move |payload| {
                    reactive_style.with(|next| {
                        apply_reactive_style_opt(
                            payload,
                            node,
                            Some(next),
                            &mut prev,
                            &mut prev_overrides,
                        );
                    });
                });
            }
            ElementStyle::Optional(reactive_style) => {
                let mut prev: Option<TypedStyle> = None;
                let mut prev_overrides: Option<StyleOverrideMask> = None;
                create_effect_with_payload_in_scope(scope, move |payload| {
                    reactive_style.with(|next| {
                        apply_reactive_style_opt(
                            payload,
                            node,
                            next,
                            &mut prev,
                            &mut prev_overrides,
                        );
                    });
                });
            }
        }

        node
    }
}

/// Container node accepting children via `.child(...)` / `.children(...)`.
///
/// Static containers pay **zero `ChildGroup` overhead**: children are buffered in a stack
/// `SmallVec<[NodeId; 8]>` and committed once via `tx.set_children(node, &buf)`. Dynamic control
/// flow (`Show`, `Match`, `For`, `SuspenseBoundary`, `ErrorBoundary`) lazily promotes the parent
/// into a [`RegionId`] on first use.
#[derive(Default)]
pub struct Node {
    pub(crate) core: ElementCore,
    children: SmallVec<[AnyView; 4]>,
}

impl Node {
    /// Creates a new empty container [`Node`].
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends one child [`View`] to this container.
    #[inline]
    pub fn child<V: View + 'static>(mut self, child: V) -> Self {
        self.children.push(AnyView::new(child));
        self
    }

    /// Appends a [`View`] (tuple, `Vec`, `Option`, control flow, etc.) as children.
    #[inline]
    pub fn children<V: View + 'static>(mut self, children: V) -> Self {
        self.children.push(AnyView::new(children));
        self
    }
}

impl View for Node {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let node = self.core.mount_node(cx, target);
        if self.children.is_empty() {
            return;
        }
        let mut buf: SmallVec<[NodeId; 8]> = SmallVec::new();
        let mut promoted: Option<RegionId> = None;
        {
            let mut child_target = ChildTarget::direct(node, &mut buf, &mut promoted);
            for child in self.children {
                if cx.scope_is_faulted() {
                    break;
                }
                child.mount(cx, &mut child_target);
            }
        }
        if let Some(_root_region) = promoted {
            cx.regions.mark_parent_dirty(node);
        } else if !buf.is_empty() {
            cx.tx.set_children(node, &buf);
        }
    }
}

/// Leaf node that is compile-time impossible to attach children to (enforces `owns_children` for
/// `Island`, `TextInput`, `Chart`, `Image`, `Svg`, `Canvas`, and single-node leaf text).
#[derive(Default)]
pub struct LeafNode {
    pub(crate) core: ElementCore,
}

impl LeafNode {
    /// Creates a new child-free [`LeafNode`].
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }
}

impl View for LeafNode {
    #[inline]
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let _ = self.core.mount_node(cx, target);
    }
}

/// Single-node leaf text view mounted by [`Text`].
///
/// Shares every fast-lane style, layout, ARIA, identity, ref, conditional modifier, and event
/// builder with [`LeafNode`] and [`Node`] via `ElementCore`.
pub struct TextView {
    content: TextProp,
    pub(crate) core: ElementCore,
}

impl View for TextView {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let node = self.core.mount_node(cx, target);
        if cx.scope_is_faulted() {
            return;
        }
        match self.content {
            TextProp::Static(cow) => {
                cx.tx.edit::<TextContent>(node).text(cow.as_ref());
            }
            reactive_text => {
                let scope = current_scope_id();
                create_effect_with_payload_in_scope(scope, move |payload| {
                    reactive_text.with_str(|s| {
                        let _ = with_mount_cx(payload, |cx| {
                            if cx.tx.store().is_live(node) {
                                cx.tx.edit::<TextContent>(node).text(s);
                            }
                        });
                    });
                });
            }
        }
    }
}

/// Convenience helper mounting a single [`LeafNode`] + [`TextContent::text`] (reactive when
/// [`TextProp`] is reactive, static when static — 1 `NodeStore` node, zero wrapper!).
#[allow(non_snake_case)]
#[inline]
pub fn Text<M>(content: impl IntoTextProp<M>) -> TextView {
    TextView {
        content: content.into_text_prop(),
        core: ElementCore::default(),
    }
}
