//! Inline type-erased fast-lane element operations ([`FastOp`], [`ElementOp`]) and per-node
//! reactive effect batching so $K$ reactive fast-lane props on one `Node` / `LeafNode` / `TextView`
//! share a single `EffectSlot` and a single `with_mount_cx` lookup per flush.
//!
//! Each call site registers a tiny monomorphic vtable (`apply` + optional `drop` + `is_reactive`)
//! rather than dispatching through a megamorphic enum, so unused prop types (`Transform2D`,
//! `AnchorPlacement`, `MediaQuery`, `MaintainVisibleContentPosition`, `OptTextProp`, etc.) are
//! 100% dead-code-eliminated by LTO while preserving zero heap allocations on steady-state ticks
//! and inline (zero-Box) storage for small payloads (`<= 40` bytes).

mod payloads;

use core::mem::{align_of, needs_drop, size_of, MaybeUninit};
use std::borrow::Cow;

use nativeview_reactive::{create_effect_with_payload_in_scope, FlatStr, Memo, ReadSignal, ScopeId, Signal};
use nativeview_store::{NodeId, Transaction};
use smallvec::SmallVec;

use crate::context::{with_mount_cx, MountCx};
use crate::modifier::AnyModifier;
use crate::prop::{OptProp, OptTextProp, Prop, TextProp};

use self::payloads::*;

const INLINE_WORDS: usize = 5;
const INLINE_BYTES: usize = INLINE_WORDS * size_of::<u64>();
const INLINE_ALIGN: usize = align_of::<u64>();

#[repr(C, align(8))]
struct InlineStorage([MaybeUninit<u64>; INLINE_WORDS]);

struct FastOpVtable {
    apply: unsafe fn(*const u8, &mut Transaction<'_>, NodeId),
    drop: Option<unsafe fn(*mut u8)>,
    is_reactive: bool,
}

pub(super) trait FastPayload: 'static {
    const IS_REACTIVE: bool;
    fn apply(&self, tx: &mut Transaction<'_>, node: NodeId);
}

unsafe fn apply_inline<P: FastPayload>(ptr: *const u8, tx: &mut Transaction<'_>, node: NodeId) {
    // SAFETY: `ptr` points to a live, properly aligned `P` written into `InlineStorage` by `FastOp::from_payload`.
    let payload = unsafe { &*ptr.cast::<P>() };
    payload.apply(tx, node);
}

unsafe fn drop_inline<P: FastPayload>(ptr: *mut u8) {
    // SAFETY: `ptr` points to a live, properly aligned `P` in `InlineStorage`, dropped exactly once in `FastOp::drop`.
    unsafe { core::ptr::drop_in_place(ptr.cast::<P>()) };
}

unsafe fn apply_boxed<P: FastPayload>(ptr: *const u8, tx: &mut Transaction<'_>, node: NodeId) {
    // SAFETY: `ptr` holds a non-null `*mut P` produced by `Box::into_raw` in `FastOp::from_payload`.
    let raw = unsafe { *ptr.cast::<*mut P>() };
    // SAFETY: `raw` remains allocated and immutable until `drop_boxed::<P>` reclaims it.
    let payload = unsafe { &*raw };
    payload.apply(tx, node);
}

unsafe fn drop_boxed<P: FastPayload>(ptr: *mut u8) {
    // SAFETY: `ptr` holds a non-null `*mut P` produced by `Box::into_raw`, reclaimed once on drop.
    let raw = unsafe { *ptr.cast::<*mut P>() };
    // SAFETY: `raw` was allocated with `Box::new` and has not been freed yet.
    drop(unsafe { Box::from_raw(raw) });
}

/// Inline type-erased fast-lane `NodeStore` property operation stored directly inside
/// `ElementCore` with zero megamorphic enum dispatch.
#[doc(hidden)]
pub struct FastOp {
    storage: InlineStorage,
    vtable: &'static FastOpVtable,
}

impl Drop for FastOp {
    #[inline]
    fn drop(&mut self) {
        if let Some(drop_fn) = self.vtable.drop {
            // SAFETY: `self.storage` holds the initialized payload matching `self.vtable` and is dropped once.
            unsafe { drop_fn(self.storage.0.as_mut_ptr().cast::<u8>()) };
        }
    }
}

impl FastOp {
    #[inline]
    fn from_payload<P: FastPayload>(payload: P) -> Self {
        let mut storage = InlineStorage([MaybeUninit::uninit(); INLINE_WORDS]);
        if size_of::<P>() <= INLINE_BYTES && align_of::<P>() <= INLINE_ALIGN {
            // SAFETY: `P` fits within `INLINE_BYTES` and `align_of::<P>() <= INLINE_ALIGN`.
            unsafe {
                storage.0.as_mut_ptr().cast::<P>().write(payload);
            }
            let vtable = const {
                &FastOpVtable {
                    apply: apply_inline::<P>,
                    drop: if needs_drop::<P>() {
                        Some(drop_inline::<P>)
                    } else {
                        None
                    },
                    is_reactive: P::IS_REACTIVE,
                }
            };
            Self { storage, vtable }
        } else {
            let raw = Box::into_raw(Box::new(payload));
            // SAFETY: `*mut P` fits in `INLINE_BYTES` and `align_of::<*mut P>() <= INLINE_ALIGN`.
            unsafe {
                storage.0.as_mut_ptr().cast::<*mut P>().write(raw);
            }
            let vtable = const {
                &FastOpVtable {
                    apply: apply_boxed::<P>,
                    drop: Some(drop_boxed::<P>),
                    is_reactive: P::IS_REACTIVE,
                }
            };
            Self { storage, vtable }
        }
    }

    #[inline]
    pub(crate) fn static_copy<T: Copy + 'static>(
        val: T,
        write: fn(&mut Transaction<'_>, NodeId, T),
    ) -> Self {
        Self::from_payload(StaticCopy(val, write))
    }

    #[inline]
    pub(crate) fn signal_copy<T: Copy + 'static>(
        sig: ReadSignal<T>,
        write: fn(&mut Transaction<'_>, NodeId, T),
    ) -> Self {
        Self::from_payload(SignalCopy(sig, write))
    }

    #[inline]
    pub(crate) fn memo_copy<T: Copy + 'static>(
        memo: Memo<T>,
        write: fn(&mut Transaction<'_>, NodeId, T),
    ) -> Self {
        Self::from_payload(MemoCopy(memo, write))
    }

    #[inline]
    pub(crate) fn fn_copy<T: Copy + 'static, F: Fn() -> T + 'static>(
        f: F,
        write: fn(&mut Transaction<'_>, NodeId, T),
    ) -> Self {
        Self::from_payload(FnCopy(f, write))
    }

    #[inline]
    pub(crate) fn from_prop<T: Copy + 'static>(
        prop: Prop<T>,
        write: fn(&mut Transaction<'_>, NodeId, T),
    ) -> Self {
        match prop {
            Prop::Static(v) => Self::static_copy(v, write),
            reactive => Self::from_payload(PropCopy(reactive, write)),
        }
    }

    #[inline]
    pub(crate) fn signal_opt_copy<T: Copy + 'static>(
        sig: ReadSignal<Option<T>>,
        write: fn(&mut Transaction<'_>, NodeId, Option<T>),
    ) -> Self {
        Self::from_payload(SignalOptCopy(sig, write))
    }

    #[inline]
    pub(crate) fn signal_some_copy<T: Copy + 'static>(
        sig: ReadSignal<T>,
        write: fn(&mut Transaction<'_>, NodeId, Option<T>),
    ) -> Self {
        Self::from_payload(SignalSomeCopy(sig, write))
    }

    #[inline]
    pub(crate) fn memo_opt_copy<T: Copy + 'static>(
        memo: Memo<Option<T>>,
        write: fn(&mut Transaction<'_>, NodeId, Option<T>),
    ) -> Self {
        Self::from_payload(MemoOptCopy(memo, write))
    }

    #[inline]
    pub(crate) fn memo_some_copy<T: Copy + 'static>(
        memo: Memo<T>,
        write: fn(&mut Transaction<'_>, NodeId, Option<T>),
    ) -> Self {
        Self::from_payload(MemoSomeCopy(memo, write))
    }

    #[inline]
    pub(crate) fn from_opt_prop<T: Copy + 'static>(
        prop: OptProp<T>,
        write: fn(&mut Transaction<'_>, NodeId, Option<T>),
    ) -> Self {
        match prop {
            OptProp::Static(v) => Self::static_copy(v, write),
            reactive => Self::from_payload(OptPropCopy(reactive, write)),
        }
    }

    #[inline]
    pub(crate) fn static_str(s: &'static str, write: fn(&mut Transaction<'_>, NodeId, &str)) -> Self {
        Self::from_payload(StaticStr(s, write))
    }

    #[inline]
    pub(crate) fn static_string(s: String, write: fn(&mut Transaction<'_>, NodeId, &str)) -> Self {
        Self::from_payload(StaticString(s, write))
    }

    #[inline]
    pub(crate) fn static_cow(
        s: Cow<'static, str>,
        write: fn(&mut Transaction<'_>, NodeId, &str),
    ) -> Self {
        Self::from_payload(StaticCow(s, write))
    }

    #[inline]
    pub(crate) fn signal_flat_text(
        sig: Signal<FlatStr>,
        write: fn(&mut Transaction<'_>, NodeId, &str),
    ) -> Self {
        Self::from_payload(SignalFlatText(sig, write))
    }

    #[inline]
    pub(crate) fn signal_text<S: AsRef<str> + 'static>(
        sig: ReadSignal<S>,
        write: fn(&mut Transaction<'_>, NodeId, &str),
    ) -> Self {
        Self::from_payload(SignalText(sig, write))
    }

    #[inline]
    pub(crate) fn memo_text<S: AsRef<str> + 'static>(
        memo: Memo<S>,
        write: fn(&mut Transaction<'_>, NodeId, &str),
    ) -> Self {
        Self::from_payload(MemoText(memo, write))
    }

    #[inline]
    pub(crate) fn fn_text<S: Into<Cow<'static, str>> + 'static, F: Fn() -> S + 'static>(
        f: F,
        write: fn(&mut Transaction<'_>, NodeId, &str),
    ) -> Self {
        Self::from_payload(FnText(f, write))
    }

    #[inline]
    pub(crate) fn from_text_prop(
        prop: TextProp,
        write: fn(&mut Transaction<'_>, NodeId, &str),
    ) -> Self {
        match prop {
            TextProp::Static(c) => Self::static_cow(c, write),
            reactive => Self::from_payload(TextPropPayload(reactive, write)),
        }
    }

    #[inline]
    pub(crate) fn static_opt_some_str(
        s: &'static str,
        write: fn(&mut Transaction<'_>, NodeId, Option<&str>),
    ) -> Self {
        Self::from_payload(StaticOptSomeStr(s, write))
    }

    #[inline]
    pub(crate) fn static_opt_cow(
        s: Option<Cow<'static, str>>,
        write: fn(&mut Transaction<'_>, NodeId, Option<&str>),
    ) -> Self {
        Self::from_payload(StaticOptCow(s, write))
    }

    #[inline]
    pub(crate) fn signal_flat_opt_text(
        sig: Signal<FlatStr>,
        write: fn(&mut Transaction<'_>, NodeId, Option<&str>),
    ) -> Self {
        Self::from_payload(SignalFlatOptText(sig, write))
    }

    #[inline]
    pub(crate) fn signal_some_text<S: AsRef<str> + 'static>(
        sig: ReadSignal<S>,
        write: fn(&mut Transaction<'_>, NodeId, Option<&str>),
    ) -> Self {
        Self::from_payload(SignalSomeText(sig, write))
    }

    #[inline]
    pub(crate) fn signal_opt_text<S: AsRef<str> + 'static>(
        sig: ReadSignal<Option<S>>,
        write: fn(&mut Transaction<'_>, NodeId, Option<&str>),
    ) -> Self {
        Self::from_payload(SignalOptText(sig, write))
    }

    #[inline]
    pub(crate) fn memo_some_text<S: AsRef<str> + 'static>(
        memo: Memo<S>,
        write: fn(&mut Transaction<'_>, NodeId, Option<&str>),
    ) -> Self {
        Self::from_payload(MemoSomeText(memo, write))
    }

    #[inline]
    pub(crate) fn memo_opt_text<S: AsRef<str> + 'static>(
        memo: Memo<Option<S>>,
        write: fn(&mut Transaction<'_>, NodeId, Option<&str>),
    ) -> Self {
        Self::from_payload(MemoOptText(memo, write))
    }

    #[inline]
    pub(crate) fn fn_some_text<S: Into<Cow<'static, str>> + 'static, F: Fn() -> S + 'static>(
        f: F,
        write: fn(&mut Transaction<'_>, NodeId, Option<&str>),
    ) -> Self {
        Self::from_payload(FnSomeText(f, write))
    }

    #[inline]
    pub(crate) fn fn_opt_text<
        S: Into<Cow<'static, str>> + 'static,
        F: Fn() -> Option<S> + 'static,
    >(
        f: F,
        write: fn(&mut Transaction<'_>, NodeId, Option<&str>),
    ) -> Self {
        Self::from_payload(FnOptText(f, write))
    }

    #[inline]
    pub(crate) fn from_opt_text_prop(
        prop: OptTextProp,
        write: fn(&mut Transaction<'_>, NodeId, Option<&str>),
    ) -> Self {
        match prop {
            OptTextProp::Static(opt) => Self::static_opt_cow(opt, write),
            reactive => Self::from_payload(OptTextPropPayload(reactive, write)),
        }
    }

    /// Applies immediately onto `tx` when static (returning `None`), or returns `Some(self)` when
    /// reactive so the caller can batch it into a single per-node effect.
    pub(crate) fn apply_if_static(self, tx: &mut Transaction<'_>, node: NodeId) -> Option<Self> {
        if self.vtable.is_reactive {
            return Some(self);
        }
        // SAFETY: `self.storage` holds the initialized payload matching `self.vtable`.
        unsafe { (self.vtable.apply)(self.storage.0.as_ptr().cast::<u8>(), tx, node) };
        None
    }

    /// Evaluates a reactive fast-lane op (subscribing the active effect) and writes to `tx`.
    #[inline]
    pub(crate) fn apply_reactive(&self, tx: &mut Transaction<'_>, node: NodeId) {
        // SAFETY: `self.storage` holds the initialized payload matching `self.vtable`.
        unsafe { (self.vtable.apply)(self.storage.0.as_ptr().cast::<u8>(), tx, node) };
    }
}

/// Ordered per-element operation stored in [`super::ElementCore`].
pub(crate) enum ElementOp {
    /// Unboxed static or reactive fast-lane property write.
    Fast(FastOp),
    /// Known effect-free modifier (event listeners, `NodeRef`) that never needs to split a
    /// pending reactive `FastOp` batch.
    StaticMod(AnyModifier),
    /// Arbitrary modifier (`.with(...)`, `.when(...)`, `.aria(...)`, `.global_key_target(...)`)
    /// that may register reactive effects; flushes any pending `FastOp` batch first to preserve
    /// exact left-to-right effect creation order.
    Mod(AnyModifier),
}

/// Inline buffer collecting reactive [`FastOp`]s during a single node mount.
pub(crate) type ReactiveFastBatch = SmallVec<[FastOp; 4]>;

/// Registers all pending reactive [`FastOp`]s in `batch` as a **single** `EffectSlot` in `scope`.
///
/// Uses a lean single-op closure when `batch.len() == 1`, and an exact-fit `Box<[FastOp]>` slice
/// when `batch.len() >= 2` so long-lived effect closures never capture a stack-sized `SmallVec`.
pub(crate) fn flush_reactive_fast_batch(
    batch: &mut ReactiveFastBatch,
    node: NodeId,
    scope: ScopeId,
) {
    if batch.is_empty() {
        return;
    }
    if batch.len() == 1
        && let Some(op) = batch.pop()
    {
        let _eid = create_effect_with_payload_in_scope(scope, move |payload| {
            let _ = with_mount_cx(payload, |cx| {
                if cx.tx.store().is_live(node) && !cx.scope_is_faulted() {
                    op.apply_reactive(&mut cx.tx, node);
                }
            });
        });
        #[cfg(feature = "devtools")]
        nativeview_reactive::devtools::bind_effect_node(_eid, node.raw());
        return;
    }
    let ops: Box<[FastOp]> = core::mem::take(batch).into_boxed_slice();
    let _eid = create_effect_with_payload_in_scope(scope, move |payload| {
        let _ = with_mount_cx(payload, |cx| {
            if !cx.tx.store().is_live(node) {
                return;
            }
            apply_fast_batch_cx(&ops, cx, node);
        });
    });
    #[cfg(feature = "devtools")]
    nativeview_reactive::devtools::bind_effect_node(_eid, node.raw());
}

/// Applies all ops in `batch` onto `cx.tx` for `node`, stopping early if a prior op faults the
/// current reactive scope.
pub(crate) fn apply_fast_batch_cx(batch: &[FastOp], cx: &mut MountCx<'_>, node: NodeId) {
    for op in batch {
        if cx.scope_is_faulted() {
            return;
        }
        op.apply_reactive(&mut cx.tx, node);
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use nativeview_abi::{ColorRgba, FrameId, SurfaceId};
    use nativeview_reactive::{LocalSignal, Signal};
    use nativeview_store::Rgba;
    use nativeview_style::TypedStyle;
    use nativeview_tables::tables::Visual;
    use nativeview_tables::transform::Transform2D;
    use nativeview_tables::TestIdExt;

    use crate::{LeafNode, Node, ReactiveSurface};

    #[test]
    fn probe_verifies_single_effect_for_5_reactive_and_zero_for_5_static() {
        let mut reactive = ReactiveSurface::new(SurfaceId::ROOT, || {
            let op = Signal::new(0.5f32);
            let bg = LocalSignal::new(ColorRgba::rgb(1, 2, 3));
            let rad = Signal::new(4.0f32);
            let tf = LocalSignal::new(Transform2D::IDENTITY);
            let z = LocalSignal::new(Some(1i32));
            Node::new()
                .opacity(op)
                .bg(bg)
                .border_radius(rad)
                .transform(tf)
                .z_index(z)
        });
        reactive.reconcile(FrameId(1));
        assert_eq!(reactive.probe().effects_run, 1);

        let mut static_surf = ReactiveSurface::new(SurfaceId::ROOT, || {
            LeafNode::new()
                .opacity(0.5)
                .bg(ColorRgba::rgb(1, 2, 3))
                .border_radius(4.0)
                .transform(Transform2D::IDENTITY)
                .z_index(Some(1))
        });
        static_surf.reconcile(FrameId(1));
        assert_eq!(static_surf.probe().effects_run, 0);
    }

    #[test]
    fn oversized_fast_op_closure_boxes_and_drops_cleanly() {
        let drop_token = Rc::new(());
        let captured = Rc::clone(&drop_token);
        let pad = [7u64; 8]; // 64 bytes > INLINE_BYTES (40 bytes) -> hits boxed FastOp fallback
        let unmounted = Node::new()
            .class(TypedStyle::new().opacity(0.2))
            .opacity(move || {
                let _keep = (&captured, pad[0]);
                0.75f32
            });
        assert_eq!(Rc::strong_count(&drop_token), 2);
        drop(unmounted);
        assert_eq!(
            Rc::strong_count(&drop_token),
            1,
            "dropping unmounted Node must drop boxed FastOp and ErasedClass without leaking"
        );
    }

    #[test]
    fn style_class_and_style_opt_ordering_parity() {
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
            let red = ColorRgba::rgb(200, 10, 10);
            let blue = ColorRgba::rgb(10, 10, 200);
            Node::new()
                .child(
                    LeafNode::new()
                        .test_id("style-then-class")
                        .style(TypedStyle::new().bg(red).border_width(3.0))
                        .class(TypedStyle::new().bg(blue).radius(9.0)),
                )
                .child(
                    LeafNode::new()
                        .test_id("class-then-style")
                        .class(TypedStyle::new().bg(blue).radius(9.0))
                        .style(TypedStyle::new().bg(red).border_width(3.0)),
                )
                .child(
                    LeafNode::new()
                        .test_id("style-cleared-by-none")
                        .style(TypedStyle::new().bg(red))
                        .style_opt(None),
                )
                .child(
                    LeafNode::new()
                        .test_id("class-kept-when-style-opt-none")
                        .class(TypedStyle::new().bg(blue))
                        .style(TypedStyle::new().bg(red))
                        .style_opt(None),
                )
        });
        surface.reconcile(FrameId(1));
        assert_eq!(surface.probe().effects_run, 0);

        // `.style(...)` always overlays `.class(...)` regardless of builder call order.
        for tid in ["style-then-class", "class-then-style"] {
            let id = surface.store().find_by_test_id(tid).expect(tid);
            let vis = surface.store().row::<Visual>(id);
            assert_eq!(vis.background(), Rgba::rgb(200, 10, 10), "{tid}");
            assert!((vis.border_width() - 3.0).abs() < 1e-6, "{tid}");
            assert!((vis.border_radius() - 9.0).abs() < 1e-6, "{tid}");
        }

        let cleared = surface.store().find_by_test_id("style-cleared-by-none").expect("cleared");
        assert!(surface.store().try_row::<Visual>(cleared).is_none());

        let kept = surface
            .store()
            .find_by_test_id("class-kept-when-style-opt-none")
            .expect("kept");
        assert_eq!(
            surface.store().row::<Visual>(kept).background(),
            Rgba::rgb(10, 10, 200)
        );
    }
}
