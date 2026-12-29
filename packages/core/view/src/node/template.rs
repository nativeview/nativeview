//! Direct-to-`NodeStore` template interpreter (`StaticTemplate` / `StaticOp`) and container
//! mount helpers eliminating intermediate `Node`, `TextView`, `ElementCore`, `SmallVec<AnyView>`,
//! and per-child `AnyView` boxing from `view!` expansions.

use nativeview_reactive::{current_scope_id, on_node_cleanup_in_scope};
use nativeview_store::NodeId;
use nativeview_style::StyleSpec;
use smallvec::SmallVec;

use crate::context::{ChildTarget, MountCx, with_mount_cx};
use crate::prop::Prop;
use crate::region::RegionId;

use super::Node;
use super::class::mount_class_only;

/// Sentinel style index indicating no `ConstPackedStyle` on a [`StaticOp`].
pub const NO_STYLE: u16 = u16::MAX;

/// Compact bytecode instruction describing a static `NodeStore` subtree or dynamic slot.
#[repr(u8)]
#[derive(Clone, Copy)]
pub enum StaticOp {
    /// Allocate a container `Node` with optional `styles[style_idx]` (`NO_STYLE` = none) and
    /// push a child-collection frame onto the interpreter stack.
    OpenNode(u16),
    /// Pop the top container frame and commit its collected children (`set_children` or
    /// `mark_parent_dirty`).
    CloseNode,
    /// Allocate a childless `Node` / `LeafNode` with optional `styles[style_idx]`.
    Leaf(u16),
    /// Allocate a static `Text` node (`texts[text_idx]`) with optional `styles[style_idx]`.
    Text(u16, u16),
    /// Invoke dynamic slot `slots[slot_idx](cx, current_target)`.
    Slot(u16),
    /// `places[idx]` is where the next static node was written.
    #[cfg(feature = "origins")]
    Place(u16),
}

/// Compile-time static template table stored in `.rodata` and executed by [`mount_template`].
pub struct StaticTemplate {
    /// Sequence of static node and dynamic slot instructions.
    pub ops: &'static [StaticOp],
    /// Static text literal table indexed by [`StaticOp::Text`].
    pub texts: &'static [&'static str],
    /// Compile-time `tw!(...)` style factory table indexed by [`StaticOp`].
    pub styles: &'static [fn() -> StyleSpec],
    /// Places indexed by [`StaticOp::Place`].
    #[cfg(feature = "origins")]
    pub places: &'static [crate::origins::Place],
}

/// Allocates one bare `NodeStore` node, registers its scope cleanup, optionally sets static
/// `TextContent` and applies a `ConstPackedStyle` — with zero `ElementCore`, `ErasedClass`,
/// `FastOp`, or `AnyView` heap allocations.
pub(crate) fn mount_bare_node(
    cx: &mut MountCx<'_>,
    target: &mut ChildTarget<'_>,
    style: Option<fn() -> StyleSpec>,
    text: Option<&'static str>,
) -> NodeId {
    let node = cx.tx.create();
    #[cfg(any(test, feature = "probe"))]
    {
        cx.probe.nodes_mounted += 1;
    }
    target.push_node(cx, node);

    let scope = current_scope_id();
    cx.set_node_scope(node, scope);
    #[cfg(feature = "devtools")]
    {
        let parent = target.parent(cx);
        cx.bind_component_node(node, scope, parent);
    }
    on_node_cleanup_in_scope(scope, scope, move |payload, _| {
        let _ = with_mount_cx(payload, |cx| {
            cx.destroy_node(node);
        });
    });

    if let Some(text) = text {
        #[cfg(feature = "origins")]
        {
            let shown = crate::origins::ShownOps::of_text(text);
            shown.apply(cx, node);
            shown.follow_later(cx, node, scope);
        }
        #[cfg(not(feature = "origins"))]
        super::write_text(&mut cx.tx, node, text);
    }
    if let Some(style_fn) = style {
        mount_class_only(Prop::Static(style_fn()), cx, node, scope);
    }

    node
}

#[inline(always)]
fn resolve_style(styles: &'static [fn() -> StyleSpec], idx: u16) -> Option<fn() -> StyleSpec> {
    if idx == NO_STYLE {
        None
    } else {
        Some(styles[idx as usize])
    }
}

/// A container that is open: its node, its children so far, and its region when it has one.
type OpenNode = (NodeId, SmallVec<[NodeId; 8]>, Option<RegionId>);

/// Mounts into the innermost open container, or into `target` when none is open.
#[inline(always)]
fn innermost<R>(
    stack: &mut SmallVec<[OpenNode; 8]>,
    target: &mut ChildTarget<'_>,
    mount: impl FnOnce(&mut ChildTarget<'_>) -> R,
) -> R {
    match stack.last_mut() {
        Some((parent, children, promoted)) => {
            mount(&mut ChildTarget::direct(*parent, children, promoted))
        }
        None => mount(target),
    }
}

/// Callback signature for one dynamic template slot mounted during [`mount_template`].
pub type TemplateSlotFn<'a> = dyn FnMut(&mut MountCx<'_>, &mut ChildTarget<'_>) + 'a;

/// Executes a compile-time [`StaticTemplate`] directly into `NodeStore` with zero intermediate
/// `Node` / `TextView` / `AnyView` allocations and a single non-generic interpreter function.
#[cfg_attr(target_arch = "wasm32", inline(never))]
pub fn mount_template(
    cx: &mut MountCx<'_>,
    target: &mut ChildTarget<'_>,
    tpl: &'static StaticTemplate,
    slots: &mut [&mut TemplateSlotFn<'_>],
) {
    let mut stack: SmallVec<[OpenNode; 8]> = SmallVec::new();
    #[cfg(feature = "origins")]
    let mut place = None;

    for &op in tpl.ops {
        if cx.scope_is_faulted() {
            break;
        }
        #[cfg(feature = "origins")]
        let _element = place.take().map(crate::origins::enter_at);
        match op {
            #[cfg(feature = "origins")]
            StaticOp::Place(idx) => place = Some(tpl.places[idx as usize]),
            StaticOp::OpenNode(style_idx) => {
                let style = resolve_style(tpl.styles, style_idx);
                let id = innermost(&mut stack, target, |target| {
                    mount_bare_node(cx, target, style, None)
                });
                stack.push((id, SmallVec::new(), None));
            }
            StaticOp::CloseNode => {
                if let Some((id, buf, promoted)) = stack.pop() {
                    if promoted.is_some() {
                        cx.regions.mark_parent_dirty(id);
                    } else if !buf.is_empty() {
                        cx.tx.set_children(id, &buf);
                    }
                }
            }
            StaticOp::Leaf(style_idx) => {
                let style = resolve_style(tpl.styles, style_idx);
                innermost(&mut stack, target, |target| {
                    mount_bare_node(cx, target, style, None)
                });
            }
            StaticOp::Text(text_idx, style_idx) => {
                let text = Some(tpl.texts[text_idx as usize]);
                let style = resolve_style(tpl.styles, style_idx);
                innermost(&mut stack, target, |target| {
                    mount_bare_node(cx, target, style, text)
                });
            }
            StaticOp::Slot(slot_idx) => {
                innermost(&mut stack, target, |target| {
                    (slots[slot_idx as usize])(cx, target)
                });
            }
        }
    }

    // Commit any frames still open on early fault exit so already-mounted nodes stay attached.
    while let Some((id, buf, promoted)) = stack.pop() {
        if promoted.is_some() {
            cx.regions.mark_parent_dirty(id);
        } else if !buf.is_empty() {
            cx.tx.set_children(id, &buf);
        }
    }
}

/// Mounts a configured [`Node`] and executes `mount_children` directly against its stack-buffered
/// [`ChildTarget`] — avoiding `SmallVec<[AnyView; 4]>` and per-child `AnyView::new` boxing.
#[inline]
pub fn mount_node_with_children(
    cx: &mut MountCx<'_>,
    target: &mut ChildTarget<'_>,
    node: Node,
    mount_children: impl FnOnce(&mut MountCx<'_>, &mut ChildTarget<'_>),
) {
    let id = node.core.mount_node(cx, target);
    let mut buf: SmallVec<[NodeId; 8]> = SmallVec::new();
    let mut promoted: Option<RegionId> = None;
    {
        let mut child_target = ChildTarget::direct(id, &mut buf, &mut promoted);
        if !node.children.is_empty() {
            for child in node.children {
                if cx.scope_is_faulted() {
                    break;
                }
                crate::view::View::mount(child, cx, &mut child_target);
            }
        }
        if !cx.scope_is_faulted() {
            mount_children(cx, &mut child_target);
        }
    }
    if promoted.is_some() {
        cx.regions.mark_parent_dirty(id);
    } else if !buf.is_empty() {
        cx.tx.set_children(id, &buf);
    }
}
