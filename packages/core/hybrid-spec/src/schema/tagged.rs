//! Algebraic tagged union IR (`#[nv_hybrid_tagged_enum]`, EXT-5).

use std::collections::BTreeSet;

use super::{HybridFieldSpec, HybridFileSpec, HybridType};

/// Payload fields of one variant in a `#[nv_hybrid_tagged_enum]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HybridTaggedVariantFields {
    /// Unit variant carrying no payload (`Empty`).
    Unit,
    /// Positional tuple variant (`Text(String)` or `Range(u32, u32)`).
    Tuple(Vec<HybridType>),
    /// Named-field struct variant (`Heading { level: u8, text: String }`).
    Struct(Vec<HybridFieldSpec>),
}

/// One variant of a `#[nv_hybrid_tagged_enum]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HybridTaggedVariantSpec {
    /// Variant identifier.
    pub name: String,
    /// Wire tag byte (`0..=255`).
    pub tag: u8,
    /// Variant payload shape.
    pub fields: HybridTaggedVariantFields,
    /// Optional documentation comment from the spec source.
    pub doc: Option<String>,
}

impl HybridTaggedVariantSpec {
    /// Iterates over every field type carried by this variant in wire order.
    pub fn field_types(&self) -> Vec<&HybridType> {
        match &self.fields {
            HybridTaggedVariantFields::Unit => Vec::new(),
            HybridTaggedVariantFields::Tuple(tys) => tys.iter().collect(),
            HybridTaggedVariantFields::Struct(fields) => fields.iter().map(|f| &f.ty).collect(),
        }
    }
}

/// Algebraic tagged union declared with `#[nv_hybrid_tagged_enum]` (EXT-5).
///
/// Encoded on the positional `nativeview-codec` wire as a `u8` tag followed by the active
/// variant's fields in declaration order (identical to `#[derive(NvCodec)]`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HybridTaggedEnumSpec {
    /// Tagged enum identifier.
    pub name: String,
    /// Declared variants in source order.
    pub variants: Vec<HybridTaggedVariantSpec>,
    /// Optional documentation comment from the spec source.
    pub doc: Option<String>,
}

impl HybridTaggedEnumSpec {
    /// Returns true if every variant payload transitively implements Rust `Eq` and `Hash`.
    pub fn supports_eq_and_hash(&self, file: &HybridFileSpec) -> bool {
        self.supports_eq_and_hash_inner(file, &mut BTreeSet::new())
    }

    pub(crate) fn supports_eq_and_hash_inner<'a>(
        &'a self,
        file: &'a HybridFileSpec,
        visited: &mut BTreeSet<&'a str>,
    ) -> bool {
        if !visited.insert(&self.name) {
            // Coinductive: recursive self-reference supports Eq/Hash if all other fields do.
            return true;
        }
        let ok = self.variants.iter().all(|v| match &v.fields {
            HybridTaggedVariantFields::Unit => true,
            HybridTaggedVariantFields::Tuple(tys) => {
                tys.iter().all(|t| t.supports_eq_and_hash_inner(file, visited))
            }
            HybridTaggedVariantFields::Struct(fields) => fields
                .iter()
                .all(|f| f.ty.supports_eq_and_hash_inner(file, visited)),
        });
        visited.remove(self.name.as_str());
        ok
    }
}
