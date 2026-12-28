//! Declarative [`OptimisticTx`] builder and opaque [`OptimisticHandle`] token.

use nativeview_rpc::{
    encode_args, CacheTag, CodecError, MaybeSend, MaybeSync, ProcId, Procedure, Query, RpcCodec,
    Tag64, TagSink,
};

use crate::types::{into_shared_any, MutationId, QueryHandle, Shared};

use super::layer::OptimisticLayer;

/// Opaque handle returned by an optimistic update transaction, tracking all touched query slots
/// so the caller (or `execute_action`) can settle or roll back in O(touched slots).
#[derive(Debug, Clone)]
pub struct OptimisticHandle {
    pub(crate) mutation_id: MutationId,
    pub(crate) touched: Vec<QueryHandle>,
}

impl OptimisticHandle {
    /// Returns the monotonic [`MutationId`] assigned to this optimistic transaction.
    #[inline]
    pub fn mutation_id(&self) -> MutationId {
        self.mutation_id
    }

    /// Returns how many live query slots received an optimistic layer from this transaction.
    #[inline]
    pub fn touched_count(&self) -> usize {
        self.touched.len()
    }

    /// Returns the slice of [`QueryHandle`]s touched by this optimistic transaction.
    #[inline]
    pub fn touched_handles(&self) -> &[QueryHandle] {
        &self.touched
    }
}

pub(crate) enum PendingPatchOp {
    ExactKey {
        proc_id: ProcId,
        encoded_args: bytes::Bytes,
        make_layer: Box<dyn Fn(MutationId) -> OptimisticLayer>,
    },
    UpsertKey {
        proc_id: ProcId,
        proc_name: &'static str,
        encoded_args: bytes::Bytes,
        tags: TagSink,
        make_layer: Box<dyn Fn(MutationId) -> OptimisticLayer>,
    },
    ByTag {
        proc_id: ProcId,
        tag: Tag64,
        make_layer: Box<dyn Fn(MutationId) -> OptimisticLayer>,
    },
    AllOfProc {
        proc_id: ProcId,
        make_layer: Box<dyn Fn(MutationId) -> OptimisticLayer>,
    },
}

/// Declarative builder for recording typed optimistic patch layers against cached queries.
///
/// Built outside the cache lock so user closures never run while the cache is borrowed/locked.
pub struct OptimisticTx<'a, C> {
    codec: &'a C,
    pub(crate) ops: Vec<PendingPatchOp>,
}

impl<'a, C> OptimisticTx<'a, C> {
    #[inline]
    pub(crate) fn new(codec: &'a C) -> Self {
        Self {
            codec,
            ops: Vec::new(),
        }
    }

    /// Schedules an optimistic patch on the exact cached query `(P, args)`.
    /// Returns `Err(CodecError)` if encoding `args` fails rather than silently dropping the patch.
    pub fn update_query<P>(
        &mut self,
        args: &P::Args,
        transform: impl Fn(&P::Output) -> P::Output + MaybeSend + MaybeSync + Clone + 'static,
    ) -> Result<&mut Self, CodecError>
    where
        P: Procedure<Effect = Query>,
        C: RpcCodec<P::Args>,
    {
        let encoded_args = encode_args::<P, C>(self.codec, args)?;
        self.ops.push(PendingPatchOp::ExactKey {
            proc_id: P::ID,
            encoded_args,
            make_layer: Box::new(move |id| {
                OptimisticLayer::typed::<P::Output, _>(id, transform.clone())
            }),
        });
        Ok(self)
    }

    /// Schedules an optimistic upsert on `(P, args)` that works even when the slot is not yet
    /// cached or has no committed value yet (allocating the slot with `P::tags(args)` as needed).
    ///
    /// `transform` receives `None` when no committed/prior value exists and `Some(&current)` when
    /// one does, allowing instant creation or update of detail/list caches with clean rollback.
    pub fn upsert_query<P>(
        &mut self,
        args: &P::Args,
        transform: impl Fn(Option<&P::Output>) -> P::Output + MaybeSend + MaybeSync + Clone + 'static,
    ) -> Result<&mut Self, CodecError>
    where
        P: Procedure<Effect = Query>,
        C: RpcCodec<P::Args>,
    {
        let encoded_args = encode_args::<P, C>(self.codec, args)?;
        let mut tags = TagSink::new();
        P::tags(args, &mut tags);
        self.ops.push(PendingPatchOp::UpsertKey {
            proc_id: P::ID,
            proc_name: P::NAME,
            encoded_args,
            tags,
            make_layer: Box::new(move |id| {
                OptimisticLayer::upsert::<P::Output, _>(id, transform.clone())
            }),
        });
        Ok(self)
    }

    /// Schedules an optimistic seed value on `(P, args)` without requiring `P::Output: Clone`.
    ///
    /// Allocates the cache slot with `P::tags(args)` if it does not exist yet. Rolling back the
    /// transaction removes the seeded value cleanly (restoring `None` on previously unloaded slots).
    pub fn seed_query<P>(
        &mut self,
        args: &P::Args,
        value: P::Output,
    ) -> Result<&mut Self, CodecError>
    where
        P: Procedure<Effect = Query>,
        C: RpcCodec<P::Args>,
    {
        let encoded_args = encode_args::<P, C>(self.codec, args)?;
        let mut tags = TagSink::new();
        P::tags(args, &mut tags);
        let shared = into_shared_any(value);
        self.ops.push(PendingPatchOp::UpsertKey {
            proc_id: P::ID,
            proc_name: P::NAME,
            encoded_args,
            tags,
            make_layer: Box::new(move |id| OptimisticLayer::seed(id, Shared::clone(&shared))),
        });
        Ok(self)
    }

    /// Schedules an optimistic patch on every cached query of procedure `P` carrying `tag`.
    pub fn update_queries_by_tag<P>(
        &mut self,
        tag: impl CacheTag,
        transform: impl Fn(&P::Output) -> P::Output + MaybeSend + MaybeSync + Clone + 'static,
    ) -> &mut Self
    where
        P: Procedure<Effect = Query>,
    {
        self.ops.push(PendingPatchOp::ByTag {
            proc_id: P::ID,
            tag: tag.tag64(),
            make_layer: Box::new(move |id| {
                OptimisticLayer::typed::<P::Output, _>(id, transform.clone())
            }),
        });
        self
    }

    /// Schedules an optimistic patch on every currently cached query of procedure `P` (regardless of
    /// filter arguments, e.g. updating an item across all open/closed list views).
    pub fn update_each<P>(
        &mut self,
        transform: impl Fn(&P::Output) -> P::Output + MaybeSend + MaybeSync + Clone + 'static,
    ) -> &mut Self
    where
        P: Procedure<Effect = Query>,
    {
        self.ops.push(PendingPatchOp::AllOfProc {
            proc_id: P::ID,
            make_layer: Box::new(move |id| {
                OptimisticLayer::typed::<P::Output, _>(id, transform.clone())
            }),
        });
        self
    }
}
