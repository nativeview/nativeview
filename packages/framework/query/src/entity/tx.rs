//! Declarative [`EntityOptimisticTx`] builder and [`EntityOptimisticHandle`] for
//! [`super::EntityStore`].

use core::any::{Any, TypeId};

use nativeview_rpc::{MaybeSend, MaybeSync};

use crate::types::{into_shared_any, MutationId, Shared};

use super::payload::{
    typed_to_fields, Patched, StoredOverlay, TypedOverlayKind, TypedPatchFn, TypedValue,
};
use super::types::{EntityRow, OptimisticOverlay, OverlayKind};
use super::value::{Entity, EntityId, EntityRecord, FieldMap, FieldPatch, RecordKey};

/// Opaque handle returned by [`super::EntityStore::apply_optimistic`], tracking every `(table, id)`
/// cell touched by the transaction so rollback and settlement execute in O(touched records).
#[derive(Debug, Clone)]
pub struct EntityOptimisticHandle {
    pub(crate) mutation_id: MutationId,
    pub(crate) touched: Vec<RecordKey>,
}

impl EntityOptimisticHandle {
    /// Returns the globally unique [`MutationId`] assigned to this optimistic transaction.
    #[inline]
    pub const fn mutation_id(&self) -> MutationId {
        self.mutation_id
    }

    /// Returns how many distinct entity records received an overlay from this transaction.
    #[inline]
    pub fn touched_count(&self) -> usize {
        self.touched.len()
    }

    /// Returns the slice of [`RecordKey`]s touched by this transaction.
    #[inline]
    pub fn touched_records(&self) -> &[RecordKey] {
        &self.touched
    }
}

pub(crate) enum PendingEntityOp {
    TypedInsert {
        table: String,
        id: EntityId,
        value: TypedValue,
        fields: Option<FieldMap>,
    },
    TypedPatch {
        table: String,
        id: EntityId,
        type_id: TypeId,
        apply: TypedPatchFn,
    },
    TypedDelete {
        table: String,
        id: EntityId,
    },
    FieldOverlay {
        table: String,
        id: EntityId,
        kind: OverlayKind,
    },
}

impl PendingEntityOp {
    pub(crate) fn into_stored(self, mutation_id: MutationId) -> (String, EntityId, StoredOverlay) {
        match self {
            Self::TypedInsert { table, id, value, fields } => (
                table,
                id,
                StoredOverlay::Typed {
                    mutation_id,
                    kind: TypedOverlayKind::Insert { value, fields },
                },
            ),
            Self::TypedPatch {
                table,
                id,
                type_id,
                apply,
            } => (
                table,
                id,
                StoredOverlay::Typed {
                    mutation_id,
                    kind: TypedOverlayKind::Patch { type_id, apply },
                },
            ),
            Self::TypedDelete { table, id } => (
                table,
                id,
                StoredOverlay::Typed {
                    mutation_id,
                    kind: TypedOverlayKind::Delete,
                },
            ),
            Self::FieldOverlay { table, id, kind } => {
                let ov = OptimisticOverlay {
                    mutation_id,
                    owner_tag: 0,
                    table: table.clone(),
                    id: id.clone(),
                    kind,
                };
                (table, id, StoredOverlay::Field(ov))
            }
        }
    }
}

/// Declarative builder for recording typed and field-level optimistic entity overlays strictly
/// outside the [`super::EntityStore`] lock.
pub struct EntityOptimisticTx<'a> {
    pub(crate) ops: Vec<PendingEntityOp>,
    _marker: core::marker::PhantomData<&'a ()>,
}

impl<'a> EntityOptimisticTx<'a> {
    #[inline]
    pub(crate) fn new() -> Self {
        Self {
            ops: Vec::new(),
            _marker: core::marker::PhantomData,
        }
    }

    /// Returns `true` when no optimistic operations have been recorded yet.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.ops.is_empty()
    }

    /// Optimistically inserts a typed [`Entity`] into `E::TABLE` (commonly using a `tmp:` ID).
    ///
    /// Whoever reads records by their fields does not see it. See [`insert_record`](Self::insert_record).
    pub fn insert<E: Entity>(&mut self, item: E) -> &mut Self {
        self.ops.push(PendingEntityOp::TypedInsert {
            table: E::TABLE.to_owned(),
            id: item.entity_id(),
            value: TypedValue::new(item),
            fields: None,
        });
        self
    }

    /// Optimistically inserts an [`EntityRecord`] into `R::TABLE` (commonly using a `tmp:` ID), for those who read it
    /// as a type and for those who read its fields.
    pub fn insert_record<R: EntityRecord>(&mut self, item: R) -> &mut Self {
        self.ops.push(PendingEntityOp::TypedInsert {
            table: R::TABLE.to_owned(),
            id: item.entity_id(),
            fields: Some(item.to_fields()),
            value: TypedValue::new_record(item),
        });
        self
    }

    /// Optimistically patches the typed [`Entity`] at `(E::TABLE, id)` via `f`.
    ///
    /// The closure `f` runs strictly outside the [`super::EntityStore`] lock on a cloned value so
    /// re-entrant reads never deadlock and concurrent sibling mutations rebase cleanly.
    pub fn patch<E: Entity + Clone>(
        &mut self,
        id: impl Into<EntityId>,
        f: impl Fn(&mut E) + MaybeSend + MaybeSync + 'static,
    ) -> &mut Self {
        let apply: TypedPatchFn = Shared::new(
            move |typed: Option<&dyn Any>, _row: Option<&EntityRow>| {
                #[expect(
                    clippy::disallowed_methods,
                    reason = "type-erased entity optimistic patch layer"
                )]
                let cur = typed?.downcast_ref::<E>()?;
                let mut next = cur.clone();
                f(&mut next);
                Some(Patched { value: into_shared_any(next), fields: None, to_fields: None })
            },
        );
        self.ops.push(PendingEntityOp::TypedPatch {
            table: E::TABLE.to_owned(),
            id: id.into(),
            type_id: TypeId::of::<E>(),
            apply,
        });
        self
    }

    /// Optimistically patches the relational [`EntityRecord`] at `(R::TABLE, id)` via `f`.
    ///
    /// Works seamlessly over typed entities, [`super::EntityStore::upsert_record`] rows, and
    /// relational [`super::EntityRow`] snapshots or [`super::RealtimeRowPatch`] rows: when the
    /// baseline is field-backed, [`EntityRecord::from_fields`] decodes it strictly outside the
    /// store lock before running `f`, and subsequent server patches rebase cleanly.
    pub fn patch_record<R: EntityRecord + Clone>(
        &mut self,
        id: impl Into<EntityId>,
        f: impl Fn(&mut R) + MaybeSend + MaybeSync + 'static,
    ) -> &mut Self {
        let apply: TypedPatchFn = Shared::new(
            move |typed: Option<&dyn Any>, row: Option<&EntityRow>| {
                let mut next = if let Some(cur) = typed.and_then(|any| {
                    #[expect(
                        clippy::disallowed_methods,
                        reason = "type-erased entity record optimistic patch layer"
                    )]
                    any.downcast_ref::<R>()
                }) {
                    cur.clone()
                } else {
                    let row = row?;
                    R::from_fields(&row.id, &row.fields)?
                };
                let before = next.to_fields();
                f(&mut next);
                let fields = Some([before, next.to_fields()]);
                Some(Patched { value: into_shared_any(next), fields, to_fields: Some(typed_to_fields::<R>) })
            },
        );
        self.ops.push(PendingEntityOp::TypedPatch {
            table: R::TABLE.to_owned(),
            id: id.into(),
            type_id: TypeId::of::<R>(),
            apply,
        });
        self
    }

    /// Optimistically deletes the record at `(E::TABLE, id)` until settled or rolled back.
    pub fn delete<E: Entity>(&mut self, id: impl Into<EntityId>) -> &mut Self {
        self.ops.push(PendingEntityOp::TypedDelete {
            table: E::TABLE.to_owned(),
            id: id.into(),
        });
        self
    }

    /// Optimistically applies a sparse relational [`FieldPatch`] to `(table, id)`.
    pub fn patch_fields(
        &mut self,
        table: impl Into<String>,
        id: impl Into<EntityId>,
        patch: FieldPatch,
    ) -> &mut Self {
        self.ops.push(PendingEntityOp::FieldOverlay {
            table: table.into(),
            id: id.into(),
            kind: OverlayKind::Patch { patch },
        });
        self
    }

    /// Optimistically inserts a relational [`FieldMap`] row at `(table, id)`.
    pub fn insert_fields(
        &mut self,
        table: impl Into<String>,
        id: impl Into<EntityId>,
        fields: FieldMap,
    ) -> &mut Self {
        self.ops.push(PendingEntityOp::FieldOverlay {
            table: table.into(),
            id: id.into(),
            kind: OverlayKind::Insert { fields },
        });
        self
    }

    /// Optimistically deletes the record at `(table, id)` by table name.
    pub fn delete_raw(
        &mut self,
        table: impl Into<String>,
        id: impl Into<EntityId>,
    ) -> &mut Self {
        self.ops.push(PendingEntityOp::FieldOverlay {
            table: table.into(),
            id: id.into(),
            kind: OverlayKind::Delete,
        });
        self
    }
}
