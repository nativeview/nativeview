//! Core node primitives: container [`Node`], child-free [`LeafNode`], and single-node [`Text`].

mod anchor;
mod class;
mod data;
mod fast_lanes;
mod fast_ops;
mod list;
mod style_lanes;
pub(crate) mod template;

use core::mem::ManuallyDrop;
use core::ptr::NonNull;

use nativeview_reactive::{
    ScopeId, create_effect_with_payload_in_scope, current_scope_id, on_node_cleanup_in_scope,
};
use nativeview_store::{NodeId, Transaction};
use nativeview_style::{IntoStyleSpec, StyleOverrideMask, TypedStyle};
use nativeview_tables::tables::TextContent;
use smallvec::SmallVec;

use crate::context::{ChildTarget, MountCx, with_mount_cx};
use crate::modifier::{AnyModifier, Modifier};
use crate::origins;
use crate::origins::WrittenBy;
use crate::prop::{IntoTextProp, OptProp, Prop};
use crate::region::RegionId;
use crate::view::{AnyView, View};

pub use self::data::NodeDataExt;
#[doc(hidden)]
pub use self::fast_ops::FastOp;
#[cfg(feature = "origins")]
pub(crate) use self::fast_ops::SharedOp;
use self::fast_ops::{ElementOp, ReactiveFastBatch, flush_reactive_fast_batch};
pub use self::list::{ListItem, ListMarker, OrderedList, UnorderedList};

/// Static, required-reactive, or optional-reactive style slot on [`ElementCore`].
#[derive(Default)]
pub(crate) enum ElementStyle {
    #[default]
    None,
    Static(TypedStyle),
    Required(Prop<TypedStyle>),
    Optional(OptProp<TypedStyle>),
}

/// Type-erased `Box<Prop<StyleSpec>>` owned by [`ElementCore`] so nodes that never call
/// `.class(...)` do not statically reference `StyleSpec`, `PackedStyle`, or theme resolution.
pub(crate) struct ErasedClass {
    ptr: NonNull<()>,
    drop_fn: unsafe fn(NonNull<()>),
}

impl ErasedClass {
    #[inline]
    pub(crate) fn from_boxed<T: 'static>(value: T) -> Self {
        unsafe fn drop_boxed<T>(ptr: NonNull<()>) {
            // SAFETY: `ptr` was allocated via `Box::into_raw(Box::new(value))` for type `T`.
            drop(unsafe { Box::from_raw(ptr.cast::<T>().as_ptr()) });
        }
        let raw = Box::into_raw(Box::new(value));
        // SAFETY: `Box::into_raw` is guaranteed non-null.
        let ptr = unsafe { NonNull::new_unchecked(raw.cast::<()>()) };
        Self {
            ptr,
            drop_fn: drop_boxed::<T>,
        }
    }

    /// Reclaims the boxed `T` stored by [`Self::from_boxed`].
    ///
    /// # Safety
    /// `self` must have been constructed by [`Self::from_boxed`] with the exact same type `T`.
    #[inline]
    pub(crate) unsafe fn into_inner<T: 'static>(self) -> T {
        let this = ManuallyDrop::new(self);
        // SAFETY: Caller guarantees `T` matches `from_boxed::<T>`; `ManuallyDrop` suppresses `Drop`.
        *unsafe { Box::from_raw(this.ptr.cast::<T>().as_ptr()) }
    }
}

impl Drop for ErasedClass {
    #[inline]
    fn drop(&mut self) {
        // SAFETY: `self.ptr` was allocated by `from_boxed` matching `self.drop_fn` and is dropped once.
        unsafe { (self.drop_fn)(self.ptr) };
    }
}

pub(crate) type MountStyleHook =
    fn(Option<ErasedClass>, ElementStyle, &mut MountCx<'_>, NodeId, ScopeId);

#[inline]
pub(crate) fn resync_scroll_if_attached(cx: &mut MountCx<'_>, node: NodeId, had_scroll: bool) {
    if !had_scroll && cx.tx.store().has::<nativeview_tables::tables::Scroll>(node) {
        cx.events.resync_table_listeners(
            &mut cx.tx,
            node,
            <nativeview_tables::tables::Scroll as nativeview_store::NvTable>::DESC.key,
        );
    }
}

/// Applies `style` once: it does not change by itself.
#[inline]
#[cfg_attr(
    not(feature = "origins"),
    expect(unused_variables, reason = "nothing is edited")
)]
pub(crate) fn mount_once<S: IntoStyleSpec>(
    cx: &mut MountCx<'_>,
    node: NodeId,
    scope: ScopeId,
    style: S,
    apply: impl FnOnce(&S, &mut Transaction<'_>, Option<&StyleOverrideMask>),
) {
    let had_scroll = cx.tx.store().has::<nativeview_tables::tables::Scroll>(node);
    let overrides = cx.style_overrides(node).copied();
    apply(&style, &mut cx.tx, overrides.as_ref());
    resync_scroll_if_attached(cx, node, had_scroll);
    #[cfg(feature = "origins")]
    crate::origins::follow_later(cx, node, scope, style.into_style_spec());
}

pub(crate) fn apply_reactive_style_cx(
    cx: &mut MountCx<'_>,
    node: NodeId,
    next: Option<&TypedStyle>,
    prev: &mut Option<TypedStyle>,
    prev_overrides: &mut Option<StyleOverrideMask>,
) {
    if !cx.tx.store().is_live(node) {
        return;
    }
    let overrides = cx.style_overrides(node).copied();
    if overrides == *prev_overrides && prev.as_ref() == next {
        #[cfg(feature = "origins")]
        if let (Some(old), Some(next)) = (prev.as_mut(), next) {
            next.takes_over(old, &mut cx.tx, node);
            old.clone_from(next);
        }
        return;
    }
    let had_scroll = cx.tx.store().has::<nativeview_tables::tables::Scroll>(node);
    let mut applied = false;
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
            applied = true;
        }
        None => {
            if let Some(ref old) = *prev {
                old.clear_diff_from(None, &mut cx.tx, node, overrides.as_ref());
                applied = true;
            }
        }
    }
    if applied {
        resync_scroll_if_attached(cx, node, had_scroll);
        *prev = next.cloned();
        *prev_overrides = overrides;
    }
}

pub(crate) fn apply_reactive_style_opt(
    payload: &mut dyn core::any::Any,
    node: NodeId,
    next: Option<&TypedStyle>,
    prev: &mut Option<TypedStyle>,
    prev_overrides: &mut Option<StyleOverrideMask>,
) {
    #[cfg(feature = "origins")]
    let edited = next.and_then(crate::origins::edited_style_now);
    #[cfg(feature = "origins")]
    let next = edited.as_ref().or(next);
    let _ = with_mount_cx(payload, |cx| {
        apply_reactive_style_cx(cx, node, next, prev, prev_overrides);
    });
}

/// Static-only `.style(TypedStyle::...)` mount hook: calls [`TypedStyle::apply_initial_to_tx`]
/// directly and never references `clear_diff_from`, reactive effects, `ThemeScope`, or `.class`.
pub(crate) fn mount_static_style_only(
    _class: Option<ErasedClass>,
    style: ElementStyle,
    cx: &mut MountCx<'_>,
    node: NodeId,
    scope: ScopeId,
) {
    if let ElementStyle::Static(style) = style {
        mount_typed_once(cx, node, scope, style);
    }
}

pub(crate) fn mount_typed_once(
    cx: &mut MountCx<'_>,
    node: NodeId,
    scope: ScopeId,
    style: TypedStyle,
) {
    mount_once(cx, node, scope, style, |style, tx, overrides| {
        style.apply_initial_to_tx(tx, node, overrides);
    });
}

/// Static or reactive `.style(...)` / `.style_opt(...)` mount hook with zero `.class(...)`
/// or `ThemeScope` references.
pub(crate) fn mount_style_only(
    _class: Option<ErasedClass>,
    style: ElementStyle,
    cx: &mut MountCx<'_>,
    node: NodeId,
    scope: ScopeId,
) {
    match style {
        ElementStyle::None | ElementStyle::Optional(OptProp::Static(None)) => {}
        ElementStyle::Static(style)
        | ElementStyle::Required(Prop::Static(style))
        | ElementStyle::Optional(OptProp::Static(Some(style))) => {
            mount_typed_once(cx, node, scope, style);
        }
        ElementStyle::Required(reactive_style) => {
            let mut prev: Option<TypedStyle> = None;
            let mut prev_overrides: Option<StyleOverrideMask> = None;
            let _eid = create_effect_with_payload_in_scope(scope, move |payload| {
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
            #[cfg(feature = "devtools")]
            nativeview_reactive::devtools::bind_effect_node(_eid, node);
        }
        ElementStyle::Optional(reactive_style) => {
            let mut prev: Option<TypedStyle> = None;
            let mut prev_overrides: Option<StyleOverrideMask> = None;
            let _eid = create_effect_with_payload_in_scope(scope, move |payload| {
                reactive_style.with(|next| {
                    apply_reactive_style_opt(payload, node, next, &mut prev, &mut prev_overrides);
                });
            });
            #[cfg(feature = "devtools")]
            nativeview_reactive::devtools::bind_effect_node(_eid, node);
        }
    }
}

/// Shared configuration backing [`Node`], [`LeafNode`], and [`TextView`] with zero duplicated logic.
#[derive(Default)]
pub(crate) struct ElementCore {
    pub(crate) style_hook: Option<MountStyleHook>,
    pub(crate) class: Option<ErasedClass>,
    pub(crate) style: ElementStyle,
    pub(crate) override_mask: StyleOverrideMask,
    pub(crate) ops: SmallVec<[ElementOp; 2]>,
    #[cfg(feature = "origins")]
    pub(crate) origin: crate::origins::ElementOrigin,
}

impl ElementCore {
    /// Element written at the caller's source location.
    #[inline]
    #[origins(callers)]
    pub(crate) fn here() -> Self {
        Self {
            #[cfg(feature = "origins")]
            origin: crate::origins::ElementOrigin::here(),
            ..Self::default()
        }
    }

    /// Element that was not written as one. Everything on it leads to `by`.
    #[cfg_attr(
        not(feature = "origins"),
        expect(unused_variables, reason = "nothing is recorded")
    )]
    pub(crate) fn added(by: WrittenBy) -> Self {
        Self {
            #[cfg(feature = "origins")]
            origin: crate::origins::ElementOrigin::added(by),
            ..Self::default()
        }
    }

    /// Appends an unboxed static or reactive fast-lane property operation.
    #[inline]
    #[origins(callers)]
    pub(crate) fn push_fast(&mut self, op: FastOp) {
        #[cfg(feature = "origins")]
        self.origin.op();
        self.ops.push(ElementOp::Fast(op));
    }

    /// Appends a known effect-free modifier (event listener, `NodeRef`) that never splits a
    /// pending reactive fast-lane batch.
    #[inline]
    #[origins(callers)]
    pub(crate) fn push_static_mod<M: Modifier + 'static>(&mut self, modifier: M) {
        #[cfg(feature = "origins")]
        self.origin.op();
        self.ops
            .push(ElementOp::StaticMod(AnyModifier::new(modifier)));
    }

    /// Appends an arbitrary modifier that may register reactive effects.
    #[inline]
    #[origins(callers)]
    pub(crate) fn push_mod<M: Modifier + 'static>(&mut self, modifier: M) {
        #[cfg(feature = "origins")]
        self.origin.op();
        self.ops.push(ElementOp::Mod(AnyModifier::new(modifier)));
    }

    /// Allocates one `NodeStore` node, registers its lifecycle cleanup, records standalone
    /// [`StyleOverrideMask`] BEFORE applying `.style(...)`, applies static modifiers immediately,
    /// and batches reactive fast-lane props into a single per-node reactive effect (keeping
    /// reactive `.style(...)`/`.class(...)` in its own effect) while preserving exact
    /// left-to-right ordering around arbitrary modifiers.
    pub(crate) fn mount_node(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) -> NodeId {
        let node = {
            #[cfg(feature = "origins")]
            let _element = self.origin.enter();
            cx.tx.create()
        };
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

        // CRITICAL: Record fast-lane `StyleOverrideMask` and apply modifiers BEFORE `.style(...)`
        // so module modifiers calling `cx.mark_style_override*` (e.g. `AdaptiveBgOverride`,
        // `ScrollProps`) take effect before static `.style(...)` writes unmasked fields.
        if !self.override_mask.is_empty() {
            cx.merge_style_override(node, &self.override_mask);
        }

        let mut reactive_batch = ReactiveFastBatch::new();
        #[cfg(feature = "origins")]
        let mut places = self.origin.op_places();
        #[cfg(feature = "origins")]
        let mut shown = crate::origins::ShownOps::default();
        for op in self.ops {
            if cx.scope_is_faulted() {
                return node;
            }
            #[cfg(feature = "origins")]
            let _op = places.next().map(crate::origins::enter_at);
            match op {
                ElementOp::Fast(op) => {
                    let op = op.of_writer();
                    #[cfg(feature = "origins")]
                    shown.push(&op);
                    if op.is_reactive() {
                        reactive_batch.push(op);
                    } else {
                        op.apply(&mut cx.tx, node);
                    }
                }
                ElementOp::StaticMod(m) => {
                    m.apply(cx, node);
                }
                ElementOp::Mod(m) => {
                    flush_reactive_fast_batch(&mut reactive_batch, node, scope);
                    m.apply(cx, node);
                }
            }
        }
        if cx.scope_is_faulted() {
            return node;
        }

        flush_reactive_fast_batch(&mut reactive_batch, node, scope);
        #[cfg(feature = "origins")]
        shown.follow_later(cx, node, scope);
        if let Some(mount_style) = self.style_hook {
            mount_style(self.class, self.style, cx, node, scope);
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
    pub(crate) children: SmallVec<[AnyView; 4]>,
}

impl Node {
    /// Creates a new empty container [`Node`].
    #[inline]
    #[origins(callers)]
    pub fn new() -> Self {
        Self {
            core: ElementCore::here(),
            children: SmallVec::new(),
        }
    }

    /// Box that a control needs around what the app wrote. Everything on it leads to `by`, the
    /// control in the source.
    pub(crate) fn added(by: WrittenBy) -> Self {
        Self {
            core: ElementCore::added(by),
            children: SmallVec::new(),
        }
    }

    /// Appends one child [`View`] to this container.
    #[origins(callers)]
    pub fn child<V: View + 'static>(mut self, child: V) -> Self {
        self.children.push(AnyView::new(child));
        self
    }

    /// Appends an already type-erased [`AnyView`] child without re-boxing it.
    pub fn child_any(mut self, child: AnyView) -> Self {
        self.children.push(child);
        self
    }

    /// Appends a [`View`] (tuple, `Vec`, `Option`, control flow, etc.) as children.
    #[origins(callers)]
    pub fn children<V: View + 'static>(mut self, children: V) -> Self {
        self.children.push(AnyView::new(children));
        self
    }

    /// Mounts this [`Node`] shell (and any builder `.child(...)` children into a dedicated
    /// leading child group) and returns its opened [`NodeId`] so live templates can attach or
    /// reparent template children after builder children without clobbering them.
    #[doc(hidden)]
    pub fn mount_open(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) -> NodeId {
        let node = self.core.mount_node(cx, target);
        if !self.children.is_empty() {
            let root = cx.regions.create_root_group(node);
            let builder_group = cx.regions.create_child_group(root);
            let mut child_target = ChildTarget::region(builder_group, None);
            for child in self.children {
                if cx.scope_is_faulted() {
                    break;
                }
                child.mount(cx, &mut child_target);
            }
            cx.regions.mark_parent_dirty(node);
        }
        node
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
    #[origins(callers)]
    pub fn new() -> Self {
        Self {
            core: ElementCore::here(),
        }
    }

    /// Child-free node that a control or live template added on behalf of `by`.
    #[cfg(feature = "origins")]
    pub(crate) fn added(by: WrittenBy) -> Self {
        Self {
            core: ElementCore::added(by),
        }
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
    content: FastOp,
    pub(crate) core: ElementCore,
}

impl View for TextView {
    fn mount(mut self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        #[cfg(feature = "origins")]
        self.core.origin.op_of_element();
        self.core.ops.push(ElementOp::Fast(self.content));
        let _ = self.core.mount_node(cx, target);
    }
}

pub(crate) fn write_text(tx: &mut Transaction<'_>, node: NodeId, text: &str) {
    tx.edit::<TextContent>(node).text(text);
}

/// Convenience helper mounting a single [`LeafNode`] + [`TextContent::text`] (reactive when
/// [`TextProp`](crate::prop::TextProp) is reactive, static when static — 1 `NodeStore` node,
/// zero wrapper!).
#[allow(non_snake_case)]
#[inline]
#[origins(callers)]
pub fn Text<M>(content: impl IntoTextProp<M>) -> TextView {
    TextView {
        content: content.into_text_fast_op(write_text),
        core: ElementCore::here(),
    }
}

/// A string among the children of an element. It leads to where it was given.
pub(crate) fn text_child<M>(content: impl IntoTextProp<M>) -> TextView {
    TextView {
        core: ElementCore::added(WrittenBy::now()),
        ..Text(content)
    }
}
