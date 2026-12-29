//! Normalized entity identifiers, typed field values, foreign-key references, field-level patch
//! operations, and symmetric bounded binary codec helpers for [`super::EntityCache`] and
//! [`crate::outbox::MutationQueue`].

use core::borrow::Borrow;
use std::collections::{BTreeMap, BTreeSet};

use nativeview_codec::{ByteReader, ByteWriter, CodecError, DEFAULT_MAX_BYTES, DEFAULT_MAX_ITEMS};
use nativeview_rpc::{MaybeSend, MaybeSync};

/// Prefix identifying client-generated temporary entity IDs awaiting server assignment.
pub const TEMP_ID_PREFIX: &str = "tmp:";

/// Maximum nested container depth enforced symmetrically by both encoder and decoder.
pub const MAX_ENTITY_VALUE_DEPTH: usize = 32;

/// Stable string identifier for a row inside a relational entity table.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EntityId(pub String);

impl EntityId {
    /// Creates an [`EntityId`] from any string-like value.
    #[inline]
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    /// Creates a client-generated temporary entity ID prefixed with `"tmp:"`.
    #[inline]
    pub fn temp(suffix: impl AsRef<str>) -> Self {
        let s = suffix.as_ref();
        if s.starts_with(TEMP_ID_PREFIX) {
            Self(s.to_owned())
        } else {
            Self(format!("{TEMP_ID_PREFIX}{s}"))
        }
    }

    /// Returns `true` when this ID is a client-generated temporary ID (`"tmp:..."`).
    #[inline]
    pub fn is_temp(&self) -> bool {
        self.0.starts_with(TEMP_ID_PREFIX)
    }

    /// Borrows the underlying identifier string.
    #[inline]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<&str> for EntityId {
    #[inline]
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}

impl From<String> for EntityId {
    #[inline]
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl Borrow<str> for EntityId {
    #[inline]
    fn borrow(&self) -> &str {
        self.0.as_str()
    }
}

impl AsRef<str> for EntityId {
    #[inline]
    fn as_ref(&self) -> &str {
        self.0.as_str()
    }
}

/// Composite `(table, id)` key addressing one normalized row in [`super::EntityCache`].
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RecordKey {
    /// Relational table name (e.g. `"projects"`, `"tasks"`).
    pub table: String,
    /// Primary key of the row inside `table`.
    pub id: EntityId,
}

impl RecordKey {
    /// Creates a new composite record key.
    #[inline]
    pub fn new(table: impl Into<String>, id: impl Into<EntityId>) -> Self {
        Self {
            table: table.into(),
            id: id.into(),
        }
    }
}

/// Typed field value stored in a normalized [`super::EntityRow`] or queued mutation.
///
/// Foreign keys stored as [`EntityValue::Ref`] participate automatically in atomic
/// `tmp:` -> server ID rewriting across dependent queued mutations and cached rows.
#[derive(Debug, Clone)]
pub enum EntityValue {
    /// Explicit null / empty field value.
    Null,
    /// Boolean value.
    Bool(bool),
    /// Signed 64-bit integer value.
    Int(i64),
    /// 64-bit floating-point value (compared bitwise for deterministic equality).
    Float(f64),
    /// UTF-8 string value.
    Text(String),
    /// Opaque binary payload.
    Bytes(Vec<u8>),
    /// Foreign-key reference to another row's [`EntityId`] (rewritten automatically on `tmp:`
    /// commit).
    Ref(EntityId),
    /// Ordered list of nested values.
    List(Vec<EntityValue>),
    /// Deterministic string-keyed map of nested values.
    Map(BTreeMap<String, EntityValue>),
}

impl From<&str> for EntityValue {
    #[inline]
    fn from(value: &str) -> Self {
        Self::Text(value.to_owned())
    }
}

impl From<String> for EntityValue {
    #[inline]
    fn from(value: String) -> Self {
        Self::Text(value)
    }
}

impl PartialEq for EntityValue {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Null, Self::Null) => true,
            (Self::Bool(a), Self::Bool(b)) => a == b,
            (Self::Int(a), Self::Int(b)) => a == b,
            (Self::Float(a), Self::Float(b)) => a.to_bits() == b.to_bits(),
            (Self::Text(a), Self::Text(b)) => a == b,
            (Self::Bytes(a), Self::Bytes(b)) => a == b,
            (Self::Ref(a), Self::Ref(b)) => a == b,
            (Self::List(a), Self::List(b)) => a == b,
            (Self::Map(a), Self::Map(b)) => a == b,
            _ => false,
        }
    }
}

impl Eq for EntityValue {}

impl EntityValue {
    /// Collects every temporary [`EntityId`] (`tmp:...`) referenced anywhere inside this value.
    pub fn collect_temp_refs(&self, out: &mut BTreeSet<EntityId>) {
        match self {
            Self::Ref(id) if id.is_temp() => {
                out.insert(id.clone());
            }
            Self::List(items) => {
                for item in items {
                    item.collect_temp_refs(out);
                }
            }
            Self::Map(map) => {
                for val in map.values() {
                    val.collect_temp_refs(out);
                }
            }
            _ => {}
        }
    }

    /// Rewrites every [`EntityValue::Ref`] matching `tmp_id` to `server_id`. Returns `true` if
    /// any reference was updated.
    pub fn rewrite_temp_id(&mut self, tmp_id: &EntityId, server_id: &EntityId) -> bool {
        match self {
            Self::Ref(id) if id == tmp_id => {
                *id = server_id.clone();
                true
            }
            Self::List(items) => {
                let mut changed = false;
                for item in items {
                    if item.rewrite_temp_id(tmp_id, server_id) {
                        changed = true;
                    }
                }
                changed
            }
            Self::Map(map) => {
                let mut changed = false;
                for val in map.values_mut() {
                    if val.rewrite_temp_id(tmp_id, server_id) {
                        changed = true;
                    }
                }
                changed
            }
            _ => false,
        }
    }

    /// Returns this value as a `&str` if it is [`EntityValue::Text`].
    #[inline]
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Text(s) => Some(s.as_str()),
            _ => None,
        }
    }

    /// Returns this value as an [`EntityId`] reference if it is [`EntityValue::Ref`].
    #[inline]
    pub fn as_ref_id(&self) -> Option<&EntityId> {
        match self {
            Self::Ref(id) => Some(id),
            _ => None,
        }
    }

    /// Returns this value as a `bool` if it is [`EntityValue::Bool`].
    #[inline]
    pub const fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }

    /// Returns this value as an `i64` if it is [`EntityValue::Int`].
    #[inline]
    pub const fn as_int(&self) -> Option<i64> {
        match self {
            Self::Int(n) => Some(*n),
            _ => None,
        }
    }

    /// Encodes this value into `w` enforcing identical depth/item/byte bounds as [`Self::decode`].
    pub fn encode(&self, w: &mut ByteWriter) -> Result<(), CodecError> {
        self.encode_depth(w, 0)
    }

    pub(crate) fn encode_depth(&self, w: &mut ByteWriter, depth: usize) -> Result<(), CodecError> {
        if depth > MAX_ENTITY_VALUE_DEPTH {
            return Err(CodecError::DepthExceeded {
                max: MAX_ENTITY_VALUE_DEPTH,
            });
        }
        match self {
            Self::Null => w.write_u8(0),
            Self::Bool(b) => {
                w.write_u8(1);
                w.write_u8(u8::from(*b));
            }
            Self::Int(n) => {
                w.write_u8(2);
                w.write_i64(*n);
            }
            Self::Float(f) => {
                w.write_u8(3);
                w.write_u64(f.to_bits());
            }
            Self::Text(s) => {
                w.write_u8(4);
                w.write_str_max(s, DEFAULT_MAX_BYTES)?;
            }
            Self::Bytes(b) => {
                w.write_u8(5);
                w.write_bytes_max(b, DEFAULT_MAX_BYTES)?;
            }
            Self::Ref(id) => {
                w.write_u8(6);
                w.write_str_max(id.as_str(), DEFAULT_MAX_BYTES)?;
            }
            Self::List(items) => {
                w.write_u8(7);
                w.write_len_max(items.len(), DEFAULT_MAX_ITEMS)?;
                for item in items {
                    item.encode_depth(w, depth + 1)?;
                }
            }
            Self::Map(map) => {
                w.write_u8(8);
                encode_field_map_depth(map, w, depth + 1)?;
            }
        }
        Ok(())
    }

    /// Decodes a tagged [`EntityValue`] from `r` with symmetric bounded depth and strict bool
    /// validation (`read_bool`).
    pub fn decode(r: &mut ByteReader<'_>, depth: usize) -> Result<Self, CodecError> {
        if depth > MAX_ENTITY_VALUE_DEPTH {
            return Err(CodecError::DepthExceeded {
                max: MAX_ENTITY_VALUE_DEPTH,
            });
        }
        let tag = r.read_u8()?;
        match tag {
            0 => Ok(Self::Null),
            1 => Ok(Self::Bool(r.read_bool()?)),
            2 => Ok(Self::Int(r.read_i64()?)),
            3 => Ok(Self::Float(f64::from_bits(r.read_u64()?))),
            4 => Ok(Self::Text(r.read_string(DEFAULT_MAX_BYTES)?)),
            5 => Ok(Self::Bytes(r.read_bytes(DEFAULT_MAX_BYTES)?.to_vec())),
            6 => Ok(Self::Ref(EntityId(r.read_string(DEFAULT_MAX_BYTES)?))),
            7 => {
                let len = r.read_len(DEFAULT_MAX_ITEMS, 1)?;
                let mut items = Vec::with_capacity(len);
                for _ in 0..len {
                    items.push(Self::decode(r, depth + 1)?);
                }
                Ok(Self::List(items))
            }
            8 => Ok(Self::Map(decode_field_map(r, depth + 1)?)),
            other => Err(CodecError::BadEnum {
                ty: "EntityValue",
                raw: i64::from(other),
            }),
        }
    }
}

/// Deterministic map of field names to [`EntityValue`]s for a row.
pub type FieldMap = BTreeMap<String, EntityValue>;

/// Sparse field-level patch operation applied to an existing row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FieldOp {
    /// Sets the field to a new [`EntityValue`].
    Set(EntityValue),
    /// Removes the field from the row's field map.
    Delete,
}

impl FieldOp {
    /// Collects temporary foreign-key references inside this operation.
    pub fn collect_temp_refs(&self, out: &mut BTreeSet<EntityId>) {
        if let Self::Set(val) = self {
            val.collect_temp_refs(out);
        }
    }

    /// Rewrites matching temporary references inside this operation.
    pub fn rewrite_temp_id(&mut self, tmp_id: &EntityId, server_id: &EntityId) -> bool {
        match self {
            Self::Set(val) => val.rewrite_temp_id(tmp_id, server_id),
            Self::Delete => false,
        }
    }

    /// Encodes this [`FieldOp`] into `w`.
    pub fn encode(&self, w: &mut ByteWriter) -> Result<(), CodecError> {
        match self {
            Self::Set(val) => {
                w.write_u8(1);
                val.encode_depth(w, 0)?;
            }
            Self::Delete => w.write_u8(0),
        }
        Ok(())
    }

    /// Decodes a [`FieldOp`] from `r`.
    pub fn decode(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        match r.read_u8()? {
            0 => Ok(Self::Delete),
            1 => Ok(Self::Set(EntityValue::decode(r, 0)?)),
            tag => Err(CodecError::BadEnum {
                ty: "FieldOp",
                raw: i64::from(tag),
            }),
        }
    }
}

/// Sparse field-level patch mapping field names to [`FieldOp`]s.
pub type FieldPatch = BTreeMap<String, FieldOp>;

/// Encodes a [`FieldMap`] into `w` enforcing symmetric depth and item bounds.
pub fn encode_field_map(map: &FieldMap, w: &mut ByteWriter) -> Result<(), CodecError> {
    encode_field_map_depth(map, w, 0)
}

fn encode_field_map_depth(
    map: &FieldMap,
    w: &mut ByteWriter,
    depth: usize,
) -> Result<(), CodecError> {
    if depth > MAX_ENTITY_VALUE_DEPTH {
        return Err(CodecError::DepthExceeded {
            max: MAX_ENTITY_VALUE_DEPTH,
        });
    }
    w.write_len_max(map.len(), DEFAULT_MAX_ITEMS)?;
    for (k, v) in map {
        w.write_str_max(k, DEFAULT_MAX_BYTES)?;
        v.encode_depth(w, depth)?;
    }
    Ok(())
}

/// Decodes a [`FieldMap`] from `r` enforcing symmetric depth and item bounds.
pub fn decode_field_map(r: &mut ByteReader<'_>, depth: usize) -> Result<FieldMap, CodecError> {
    if depth > MAX_ENTITY_VALUE_DEPTH {
        return Err(CodecError::DepthExceeded {
            max: MAX_ENTITY_VALUE_DEPTH,
        });
    }
    let len = r.read_len(DEFAULT_MAX_ITEMS, 5)?;
    let mut map = BTreeMap::new();
    for _ in 0..len {
        let k = r.read_string(DEFAULT_MAX_BYTES)?;
        let v = EntityValue::decode(r, depth)?;
        map.insert(k, v);
    }
    Ok(map)
}

/// Encodes a [`FieldPatch`] into `w`.
pub fn encode_field_patch(patch: &FieldPatch, w: &mut ByteWriter) -> Result<(), CodecError> {
    w.write_len_max(patch.len(), DEFAULT_MAX_ITEMS)?;
    for (k, op) in patch {
        w.write_str_max(k, DEFAULT_MAX_BYTES)?;
        op.encode(w)?;
    }
    Ok(())
}

/// Decodes a [`FieldPatch`] from `r`.
pub fn decode_field_patch(r: &mut ByteReader<'_>) -> Result<FieldPatch, CodecError> {
    let len = r.read_len(DEFAULT_MAX_ITEMS, 5)?;
    let mut patch = BTreeMap::new();
    for _ in 0..len {
        let k = r.read_string(DEFAULT_MAX_BYTES)?;
        let op = FieldOp::decode(r)?;
        patch.insert(k, op);
    }
    Ok(patch)
}

/// Domain-neutral typed entity stored directly inside [`super::EntityCache`] and
/// [`super::EntityStore`] with zero [`FieldMap`] marshaling on hot paths.
pub trait Entity: Clone + MaybeSend + MaybeSync + 'static {
    /// Canonical relational table name (e.g. `"tasks"`, `"projects"`, `"documents"`).
    const TABLE: &'static str;

    /// Extracts this entity's primary key.
    fn entity_id(&self) -> EntityId;

    /// Rewrites any embedded temporary foreign-key or self-ID matching `tmp` to `server`.
    ///
    /// Returns `true` if one or more fields changed so dependent records invalidate their
    /// materialized caches and emit dirty notifications on atomic `tmp:` promotion.
    #[inline]
    fn rewrite_temp_id(&mut self, _tmp: &EntityId, _server: &EntityId) -> bool {
        false
    }
}

/// Optional relational adapter trait extending [`Entity`] so strongly typed Rust structs can also
/// convert cleanly to and from normalized [`FieldMap`] rows for sparse patches, 3-way conflict
/// merges, and persistent `NVMQ` outbox mutations.
pub trait EntityRecord: Entity + Sized {
    /// Converts this record into a normalized [`FieldMap`].
    fn to_fields(&self) -> FieldMap;

    /// Reconstructs a typed record from `(id, fields)`.
    fn from_fields(id: &EntityId, fields: &FieldMap) -> Option<Self>;
}
