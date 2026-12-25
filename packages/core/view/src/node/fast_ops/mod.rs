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

#[cfg(not(target_arch = "wasm32"))]
use core::cell::UnsafeCell;
#[cfg(not(target_arch = "wasm32"))]
use core::marker::PhantomData;
#[cfg(not(target_arch = "wasm32"))]
use core::mem::{align_of, needs_drop, size_of, MaybeUninit};
use std::borrow::Cow;

use nativeview_reactive::{create_effect_with_payload_in_scope, FlatStr, Memo, ReadSignal, ScopeId, Signal};
use nativeview_store::{NodeId, Transaction};
use smallvec::SmallVec;

use crate::context::{with_mount_cx, MountCx};
use crate::modifier::AnyModifier;
use crate::origins::WrittenBy;
use crate::prop::{OptProp, OptTextProp, Prop, TextProp};

use self::payloads::*;

#[cfg(not(target_arch = "wasm32"))]
const INLINE_WORDS: usize = 5;
#[cfg(not(target_arch = "wasm32"))]
const INLINE_BYTES: usize = INLINE_WORDS * size_of::<u64>();
#[cfg(not(target_arch = "wasm32"))]
const INLINE_ALIGN: usize = align_of::<InlineStorage>();

#[cfg(not(target_arch = "wasm32"))]
#[repr(C, align(8))]
struct InlineStorage(UnsafeCell<[MaybeUninit<u64>; INLINE_WORDS]>);

#[cfg(not(target_arch = "wasm32"))]
struct FastOpVtable {
    apply: unsafe fn(*const u8, &mut Transaction<'_>, NodeId),
    drop: Option<unsafe fn(*mut u8)>,
    is_reactive: bool,
}

pub(super) trait FastPayload: 'static {
    const IS_REACTIVE: bool;
    fn apply(&self, tx: &mut Transaction<'_>, node: NodeId);
}

#[cfg(target_arch = "wasm32")]
trait DynFastPayload: 'static {
    fn apply(&self, tx: &mut Transaction<'_>, node: NodeId);
}

#[cfg(target_arch = "wasm32")]
impl<P: FastPayload> DynFastPayload for P {
    #[inline]
    fn apply(&self, tx: &mut Transaction<'_>, node: NodeId) {
        FastPayload::apply(self, tx, node);
    }
}

#[cfg(not(target_arch = "wasm32"))]
unsafe fn apply_inline<P: FastPayload>(ptr: *const u8, tx: &mut Transaction<'_>, node: NodeId) {
    // SAFETY: `ptr` points to a live, properly aligned `P` written into `InlineStorage` by `FastOp::from_payload`.
    let payload = unsafe { &*ptr.cast::<P>() };
    payload.apply(tx, node);
}

#[cfg(not(target_arch = "wasm32"))]
unsafe fn drop_inline<P: FastPayload>(ptr: *mut u8) {
    // SAFETY: `ptr` points to a live, properly aligned `P` in `InlineStorage`, dropped exactly once in `FastOp::drop`.
    unsafe { core::ptr::drop_in_place(ptr.cast::<P>()) };
}

#[cfg(not(target_arch = "wasm32"))]
unsafe fn apply_boxed<P: FastPayload>(ptr: *const u8, tx: &mut Transaction<'_>, node: NodeId) {
    // SAFETY: `ptr` holds a non-null `*mut P` produced by `Box::into_raw` in `FastOp::from_payload`.
    let raw = unsafe { *ptr.cast::<*mut P>() };
    // SAFETY: `raw` remains allocated and valid for shared access until `drop_boxed::<P>` reclaims it.
    let payload = unsafe { &*raw };
    payload.apply(tx, node);
}

#[cfg(not(target_arch = "wasm32"))]
unsafe fn drop_boxed<P: FastPayload>(ptr: *mut u8) {
    // SAFETY: `ptr` holds a non-null `*mut P` produced by `Box::into_raw`, reclaimed once on drop.
    let raw = unsafe { *ptr.cast::<*mut P>() };
    // SAFETY: `raw` was allocated with `Box::new` and has not been freed yet.
    drop(unsafe { Box::from_raw(raw) });
}

/// Inline type-erased fast-lane `NodeStore` property operation stored directly inside
/// `ElementCore` with zero megamorphic enum dispatch.
#[cfg(not(target_arch = "wasm32"))]
#[doc(hidden)]
pub struct FastOp {
    storage: InlineStorage,
    vtable: &'static FastOpVtable,
    /// Prevent `FastOp` from auto-implementing `Send` or `Sync`: type-erased payloads may
    /// contain `!Send`/`!Sync` state (`Rc`, `Cell`, `OnceCell`, `LocalSignal`, closures).
    _not_send_sync: PhantomData<*const ()>,
    /// Modifier this write belongs to.
    written_by: WrittenBy,
}

/// Type-erased fast-lane `NodeStore` property operation on `wasm32`: stores a boxed trait object
/// directly without byte-punned `InlineStorage` casts while preserving dead-code elimination,
/// zero steady-state tick allocations, and `!Send`/`!Sync`.
#[cfg(target_arch = "wasm32")]
#[doc(hidden)]
pub struct FastOp {
    payload: Box<dyn DynFastPayload>,
    is_reactive: bool,
    /// Modifier this write belongs to.
    written_by: WrittenBy,
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for FastOp {
    #[inline]
    fn drop(&mut self) {
        if let Some(drop_fn) = self.vtable.drop {
            // SAFETY: `self.storage` holds the initialized payload matching `self.vtable` and is dropped once.
            unsafe { drop_fn(self.storage.0.get_mut().as_mut_ptr().cast::<u8>()) };
        }
    }
}

impl FastOp {
    #[cfg(not(target_arch = "wasm32"))]
    #[inline]
    fn from_payload<P: FastPayload>(payload: P) -> Self {
        let mut storage = InlineStorage(UnsafeCell::new([MaybeUninit::uninit(); INLINE_WORDS]));
        if size_of::<P>() <= INLINE_BYTES && align_of::<P>() <= INLINE_ALIGN {
            // SAFETY: `P` fits within `INLINE_BYTES` and `align_of::<P>() <= INLINE_ALIGN`.
            unsafe {
                storage.0.get_mut().as_mut_ptr().cast::<P>().write(payload);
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
            Self {
                storage,
                vtable,
                _not_send_sync: PhantomData,
                written_by: WrittenBy::CALLER,
            }
        } else {
            const {
                assert!(size_of::<*mut P>() <= INLINE_BYTES && align_of::<*mut P>() <= INLINE_ALIGN);
            }
            let raw = Box::into_raw(Box::new(payload));
            // SAFETY: `*mut P` fits in `INLINE_BYTES` and `align_of::<*mut P>() <= INLINE_ALIGN`.
            unsafe {
                storage
                    .0
                    .get_mut()
                    .as_mut_ptr()
                    .cast::<*mut P>()
                    .write(raw);
            }
            let vtable = const {
                &FastOpVtable {
                    apply: apply_boxed::<P>,
                    drop: Some(drop_boxed::<P>),
                    is_reactive: P::IS_REACTIVE,
                }
            };
            Self {
                storage,
                vtable,
                _not_send_sync: PhantomData,
                written_by: WrittenBy::CALLER,
            }
        }
    }

    #[cfg(target_arch = "wasm32")]
    #[inline]
    fn from_payload<P: FastPayload>(payload: P) -> Self {
        Self {
            payload: Box::new(payload),
            is_reactive: P::IS_REACTIVE,
            written_by: WrittenBy::CALLER,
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
        Self::from_payload(SourceCopy(sig, write))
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
        Self::from_payload(SourceCopy(sig, write))
    }

    #[inline]
    pub(crate) fn signal_some_copy<T: Copy + 'static>(
        sig: ReadSignal<T>,
        write: fn(&mut Transaction<'_>, NodeId, Option<T>),
    ) -> Self {
        Self::from_payload(SourceSomeCopy(sig, write))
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

    /// A text that is written once, and made again when somebody edits its place.
    #[cfg(feature = "origins")]
    pub(crate) fn made_text(make: Box<dyn Fn() -> String>, write: fn(&mut Transaction<'_>, NodeId, &str)) -> Self {
        Self::from_payload(MadeText(make, write))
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

    /// Whether the value can change by itself, so that the caller batches the op into the effect of
    /// the node.
    #[inline]
    pub(crate) fn is_reactive(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        return self.vtable.is_reactive;
        #[cfg(target_arch = "wasm32")]
        return self.is_reactive;
    }

    /// The modifier that this op belongs to.
    #[cfg(feature = "origins")]
    pub(crate) fn written_by(&self) -> WrittenBy {
        self.written_by
    }

    /// The op of the modifier that writes now.
    #[inline]
    pub(crate) fn of_writer(mut self) -> SharedOp {
        self.written_by = WrittenBy::now();
        SharedOp::from(self)
    }

    /// Writes the value to `tx`. A reactive one subscribes the active effect.
    #[inline]
    pub(crate) fn apply(&self, tx: &mut Transaction<'_>, node: NodeId) {
        let _writer = self.written_by.enter();
        self.write(tx, node);
    }

    /// Writes the value again after somebody edited its place, where nothing else was set on top of
    /// it.
    #[cfg(feature = "origins")]
    pub(crate) fn apply_edited(&self, tx: &mut Transaction<'_>, node: NodeId) {
        use nativeview_store::origins::{enter, Writer};

        let _writer = self.written_by.place().map(|place| enter(Writer::Edited(place)));
        self.write(tx, node);
    }

    #[inline]
    fn write(&self, tx: &mut Transaction<'_>, node: NodeId) {
        #[cfg(not(target_arch = "wasm32"))]
        // SAFETY: `self.storage` holds the initialized payload matching `self.vtable`.
        unsafe {
            (self.vtable.apply)(self.storage.0.get().cast::<u8>(), tx, node)
        };
        #[cfg(target_arch = "wasm32")]
        self.payload.apply(tx, node);
    }
}

/// A [`FastOp`] that stays after the mount: with the effect of its node, and where places are
/// recorded also with [`crate::origins::ShownOps`], which runs it again after an edit.
#[cfg(feature = "origins")]
pub(crate) type SharedOp = std::rc::Rc<FastOp>;
#[cfg(not(feature = "origins"))]
pub(crate) type SharedOp = FastOp;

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
pub(crate) type ReactiveFastBatch = SmallVec<[SharedOp; 4]>;

/// Registers all pending reactive [`FastOp`]s in `batch` as a **single** `EffectSlot` in `scope`.
///
/// Uses a lean single-op closure when `batch.len() == 1`, and an exact-fit `Box<[SharedOp]>` slice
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
                    op.apply(&mut cx.tx, node);
                }
            });
        });
        #[cfg(feature = "devtools")]
        nativeview_reactive::devtools::bind_effect_node(_eid, node);
        return;
    }
    let ops: Box<[SharedOp]> = core::mem::take(batch).into_boxed_slice();
    let _eid = create_effect_with_payload_in_scope(scope, move |payload| {
        let _ = with_mount_cx(payload, |cx| {
            if !cx.tx.store().is_live(node) {
                return;
            }
            apply_fast_batch_cx(&ops, cx, node);
        });
    });
    #[cfg(feature = "devtools")]
    nativeview_reactive::devtools::bind_effect_node(_eid, node);
}

/// Applies all ops in `batch` onto `cx.tx` for `node`, stopping early if a prior op faults the
/// current reactive scope.
pub(crate) fn apply_fast_batch_cx(batch: &[SharedOp], cx: &mut MountCx<'_>, node: NodeId) {
    for op in batch {
        if cx.scope_is_faulted() {
            return;
        }
        op.apply(&mut cx.tx, node);
    }
}

#[cfg(test)]
mod tests;
