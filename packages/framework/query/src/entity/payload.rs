//! Typed entity payload boxes ([`TypedValue`]), dual-mode [`RowPayload`] / [`ServerRecord`]
//! storage, and per-record [`StoredOverlay`] variants for [`super::cell::RecordCell`].

use core::any::{Any, TypeId};

use crate::types::{into_shared_any, MutationId, Shared, SharedAny};

use super::types::{EntityRow, OptimisticOverlay, OverlayKind};
use super::value::{Entity, EntityId, EntityRecord, FieldMap};

/// Type-erased transform closure for one typed optimistic patch layer.
///
/// Receives the current typed value (if materialized) and the current relational [`EntityRow`]
/// (if backed by relational fields) so both `Entity` patches and `EntityRecord` patches over
/// field-backed rows fold strictly outside the store lock.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) type TypedPatchFn = Shared<
    dyn Fn(Option<&dyn Any>, Option<&EntityRow>) -> Option<Patched> + Send + Sync + 'static,
>;

/// Type-erased transform closure for one typed optimistic patch layer.
#[cfg(target_arch = "wasm32")]
pub(crate) type TypedPatchFn =
    Shared<dyn Fn(Option<&dyn Any>, Option<&EntityRow>) -> Option<Patched> + 'static>;

/// What a typed optimistic patch makes of a record.
pub(crate) struct Patched {
    pub(crate) value: SharedAny,
    /// The fields before and after, if the type can say them ([`EntityRecord`]).
    pub(crate) fields: Option<[FieldMap; 2]>,
    /// How to get them from a later value.
    pub(crate) to_fields: Option<ToFieldsFn>,
}

/// Optional type-erased field serializer preserving relational consistency when a dual-payload
/// [`super::EntityRecord`] server baseline is patched via typed [`super::EntityStore::patch_server`].
pub(crate) type ToFieldsFn = fn(&dyn Any) -> Option<FieldMap>;

pub(crate) fn typed_to_fields<R: EntityRecord>(any: &dyn Any) -> Option<FieldMap> {
    #[expect(
        clippy::disallowed_methods,
        reason = "syncing typed EntityRecord server baseline back to relational FieldMap"
    )]
    any.downcast_ref::<R>().map(EntityRecord::to_fields)
}

/// Copy-on-write typed entity box preserving `TypeId` and a type-specific `rewrite_temp_id`
/// function pointer so atomic `tmp:` promotions rewrite typed foreign keys even while UI snapshots
/// hold previous `Shared<E>` handles.
#[derive(Clone)]
pub(crate) struct TypedValue {
    pub(crate) type_id: TypeId,
    pub(crate) value: SharedAny,
    rewrite_fn: fn(&mut SharedAny, &EntityId, &EntityId) -> bool,
    to_fields_fn: Option<ToFieldsFn>,
}

fn rewrite_typed_any<E: Entity>(
    any: &mut SharedAny,
    tmp_id: &EntityId,
    server_id: &EntityId,
) -> bool {
    let placeholder = into_shared_any(());
    let owned = core::mem::replace(any, placeholder);
    let mut typed = match owned.downcast::<E>() {
        Ok(t) => t,
        Err(orig) => {
            *any = orig;
            return false;
        }
    };
    if let Some(inner) = Shared::get_mut(&mut typed) {
        let changed = inner.rewrite_temp_id(tmp_id, server_id);
        *any = typed;
        return changed;
    }
    let mut cloned = (*typed).clone();
    let changed = cloned.rewrite_temp_id(tmp_id, server_id);
    *any = if changed {
        into_shared_any(cloned)
    } else {
        typed
    };
    changed
}

impl TypedValue {
    #[inline]
    pub(crate) fn new<E: Entity>(item: E) -> Self {
        Self {
            type_id: TypeId::of::<E>(),
            value: into_shared_any(item),
            rewrite_fn: rewrite_typed_any::<E>,
            to_fields_fn: None,
        }
    }

    /// Constructs a [`TypedValue`] for a relational [`EntityRecord`], guaranteeing that
    /// `to_fields_fn` is populated so dual-payload rows always stay field-synchronized.
    #[inline]
    pub(crate) fn new_record<R: EntityRecord>(item: R) -> Self {
        Self {
            type_id: TypeId::of::<R>(),
            value: into_shared_any(item),
            rewrite_fn: rewrite_typed_any::<R>,
            to_fields_fn: Some(typed_to_fields::<R>),
        }
    }

    /// Wraps an existing `Shared<R>` into a dual-payload [`TypedValue`] without cloning `R`.
    #[inline]
    pub(crate) fn from_shared_record<R: EntityRecord>(shared: Shared<R>) -> Self {
        let value: SharedAny = shared;
        Self {
            type_id: TypeId::of::<R>(),
            value,
            rewrite_fn: rewrite_typed_any::<R>,
            to_fields_fn: Some(typed_to_fields::<R>),
        }
    }

    #[inline]
    pub(crate) fn new_preserving_fields_fn<E: Entity>(
        item: E,
        to_fields_fn: Option<ToFieldsFn>,
    ) -> Self {
        Self {
            type_id: TypeId::of::<E>(),
            value: into_shared_any(item),
            rewrite_fn: rewrite_typed_any::<E>,
            to_fields_fn,
        }
    }

    #[inline]
    pub(crate) const fn to_fields_fn(&self) -> Option<ToFieldsFn> {
        self.to_fields_fn
    }

    #[inline]
    pub(crate) fn into_value(self) -> SharedAny {
        self.value
    }

    #[inline]
    pub(crate) fn rewrite_temp_id(&mut self, tmp_id: &EntityId, server_id: &EntityId) -> bool {
        (self.rewrite_fn)(&mut self.value, tmp_id, server_id)
    }
}

pub(crate) enum RowPayload {
    Fields {
        row: EntityRow,
        typed: Option<TypedValue>,
    },
    Typed(TypedValue),
}

impl RowPayload {
    #[inline]
    pub(crate) fn into_typed_any(self) -> Option<SharedAny> {
        match self {
            Self::Fields { typed, .. } => typed.map(TypedValue::into_value),
            Self::Typed(tv) => Some(tv.into_value()),
        }
    }
}

pub(crate) struct ServerRecord {
    pub(crate) version: u64,
    pub(crate) deleted: bool,
    pub(crate) payload: RowPayload,
}

impl ServerRecord {
    #[inline]
    pub(crate) fn from_row(row: EntityRow) -> Self {
        Self {
            version: row.version,
            deleted: row.deleted,
            payload: RowPayload::Fields { row, typed: None },
        }
    }

    /// Constructs a dual-payload server record from an [`EntityRow`] and its typed
    /// [`EntityRecord`], structurally guaranteeing `to_fields_fn` is populated.
    #[inline]
    pub(crate) fn from_record<R: EntityRecord>(row: EntityRow, value: R) -> Self {
        Self {
            version: row.version,
            deleted: row.deleted,
            payload: RowPayload::Fields {
                row,
                typed: Some(TypedValue::new_record(value)),
            },
        }
    }

    #[inline]
    pub(crate) fn from_typed(val: TypedValue, version: u64) -> Self {
        Self {
            version,
            deleted: false,
            payload: RowPayload::Typed(val),
        }
    }

    #[inline]
    pub(crate) fn as_entity_row(&self) -> Option<&EntityRow> {
        match &self.payload {
            RowPayload::Fields { row, .. } => Some(row),
            RowPayload::Typed(_) => None,
        }
    }

    #[inline]
    pub(crate) fn into_typed_any(self) -> Option<SharedAny> {
        self.payload.into_typed_any()
    }
}

pub(crate) enum TypedOverlayKind {
    Insert {
        value: TypedValue,
        /// Its fields, if the type can say them.
        fields: Option<FieldMap>,
    },
    Patch {
        type_id: TypeId,
        apply: TypedPatchFn,
    },
    Delete,
}

pub(crate) enum StoredOverlay {
    Field(OptimisticOverlay),
    Typed {
        mutation_id: MutationId,
        kind: TypedOverlayKind,
    },
}

impl StoredOverlay {
    #[inline]
    pub(crate) const fn mutation_id(&self) -> MutationId {
        match self {
            Self::Field(o) => o.mutation_id,
            Self::Typed { mutation_id, .. } => *mutation_id,
        }
    }

    #[inline]
    pub(crate) const fn as_field(&self) -> Option<&OptimisticOverlay> {
        match self {
            Self::Field(o) => Some(o),
            Self::Typed { .. } => None,
        }
    }

    #[inline]
    pub(crate) fn is_typed_patch(&self) -> bool {
        matches!(
            self,
            Self::Typed {
                kind: TypedOverlayKind::Patch { .. },
                ..
            }
        )
    }

    #[inline]
    pub(crate) fn into_typed_any(self) -> Option<SharedAny> {
        match self {
            Self::Typed {
                kind: TypedOverlayKind::Insert { value, .. },
                ..
            } => Some(value.into_value()),
            Self::Field(_) | Self::Typed { .. } => None,
        }
    }

    /// Adds what this overlay changes to the fields of the record. A typed patch is left out, because its closure must
    /// not run under the lock.
    pub(crate) fn apply_to(&self, id: &EntityId, row: &mut Option<EntityRow>) {
        match self {
            Self::Field(overlay) => overlay.kind.apply_to(id, row),
            Self::Typed { kind, .. } => match kind {
                // A type that cannot say its fields has none. What was there before is not this record.
                TypedOverlayKind::Insert { fields, .. } => {
                    *row = fields.clone().map(|fields| EntityRow::new(id.clone(), fields, 0));
                }
                TypedOverlayKind::Patch { .. } => {}
                TypedOverlayKind::Delete => OverlayKind::Delete.apply_to(id, row),
            },
        }
    }
}
