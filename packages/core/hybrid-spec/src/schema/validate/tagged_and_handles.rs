//! Validation for EXT-4 serializable handles (`close = "..."`), EXT-5 `#[nv_hybrid_tagged_enum]`,
//! and infinite-size recursive value-type cycle detection across structs and tagged enums.

use std::collections::{BTreeMap, BTreeSet};

use super::idents::{ident_key, validate_ident, validate_top_level_ident};
use super::types::validate_type;
use super::*;

pub(super) fn register_tagged_enums<'a>(
    tagged_enums: &'a [HybridTaggedEnumSpec],
    type_names: &mut BTreeSet<&'a str>,
) -> Result<BTreeMap<&'a str, &'a HybridTaggedEnumSpec>, SpecError> {
    let mut map = BTreeMap::new();
    for te in tagged_enums {
        validate_top_level_ident("tagged enum", &te.name)?;
        if !type_names.insert(te.name.as_str()) {
            return Err(SpecError::validation(format!(
                "duplicate type name '{}'",
                te.name
            )));
        }
        if te.variants.is_empty() {
            return Err(SpecError::validation(format!(
                "tagged enum '{}' must declare at least one variant",
                te.name
            )));
        }
        let mut variant_names = BTreeSet::new();
        let mut variant_tags = BTreeSet::new();
        for v in &te.variants {
            validate_ident("tagged enum variant", &v.name)?;
            if !variant_names.insert(ident_key(&v.name)) {
                return Err(SpecError::validation(format!(
                    "duplicate variant '{}' in tagged enum '{}'",
                    v.name, te.name
                )));
            }
            if !variant_tags.insert(v.tag) {
                return Err(SpecError::validation(format!(
                    "duplicate wire tag {} in tagged enum '{}'",
                    v.tag, te.name
                )));
            }
            match &v.fields {
                HybridTaggedVariantFields::Unit => {}
                HybridTaggedVariantFields::Tuple(tys) => {
                    if tys.is_empty() {
                        return Err(SpecError::validation(format!(
                            "tagged enum '{}' variant '{}' tuple payload cannot be empty",
                            te.name, v.name
                        )));
                    }
                }
                HybridTaggedVariantFields::Struct(fields) => {
                    if fields.is_empty() {
                        return Err(SpecError::validation(format!(
                            "tagged enum '{}' variant '{}' struct payload cannot be empty",
                            te.name, v.name
                        )));
                    }
                    let mut field_names = BTreeSet::new();
                    for f in fields {
                        validate_ident("tagged enum variant field", &f.name)?;
                        if !field_names.insert(ident_key(&f.name)) {
                            return Err(SpecError::validation(format!(
                                "duplicate field '{}' in tagged enum '{}' variant '{}'",
                                f.name, te.name, v.name
                            )));
                        }
                    }
                }
            }
        }
        map.insert(te.name.as_str(), te);
    }
    Ok(map)
}

pub(super) fn validate_tagged_enum_fields(
    tagged_enums: &[HybridTaggedEnumSpec],
    enum_map: &BTreeMap<&str, &HybridEnumSpec>,
    tagged_enum_map: &BTreeMap<&str, &HybridTaggedEnumSpec>,
    struct_map: &BTreeMap<&str, &HybridStructSpec>,
    alias_names: &BTreeSet<&str>,
) -> Result<(), SpecError> {
    for te in tagged_enums {
        for v in &te.variants {
            match &v.fields {
                HybridTaggedVariantFields::Unit => {}
                HybridTaggedVariantFields::Tuple(tys) => {
                    for (idx, ty) in tys.iter().enumerate() {
                        validate_type(
                            ty,
                            false,
                            enum_map,
                            tagged_enum_map,
                            struct_map,
                            alias_names,
                            &format!("tagged enum '{}' variant '{}' field {}", te.name, v.name, idx),
                        )?;
                    }
                }
                HybridTaggedVariantFields::Struct(fields) => {
                    for f in fields {
                        validate_type(
                            &f.ty,
                            false,
                            enum_map,
                            tagged_enum_map,
                            struct_map,
                            alias_names,
                            &format!("tagged enum '{}' variant '{}' field '{}'", te.name, v.name, f.name),
                        )?;
                    }
                }
            }
        }
    }
    Ok(())
}

pub(super) fn validate_handle_closers(spec: &HybridFileSpec) -> Result<(), SpecError> {
    for alias in &spec.aliases {
        let Some(close_name) = alias.close_method.as_deref() else {
            continue;
        };
        if !alias.is_serializable_handle() {
            return Err(SpecError::validation(format!(
                "handle alias '{}': `close = \"{close_name}\"` is only valid on `u64` handles",
                alias.name
            )));
        }
        validate_ident("handle close method", close_name)?;
        if spec.modules.is_empty() {
            continue;
        }
        let found = spec
            .modules
            .iter()
            .flat_map(|m| m.methods.iter())
            .find(|mt| mt.name == close_name);
        let Some(method) = found else {
            return Err(SpecError::validation(format!(
                "handle '{}': `close = \"{close_name}\"` does not match any module method",
                alias.name
            )));
        };
        if method.is_async {
            return Err(SpecError::validation(format!(
                "handle '{}': `close = \"{close_name}\"` must reference a synchronous method (destructors/finalizers cannot await)",
                alias.name
            )));
        }
        let valid_params = matches!(
            method.params.as_slice(),
            [only] if matches!(&only.ty, HybridType::Handle(h) if h == &alias.name)
        );
        if !valid_params {
            return Err(SpecError::validation(format!(
                "handle '{}': `close = \"{close_name}\"` must take exactly one parameter of type `{}`",
                alias.name, alias.name
            )));
        }
        if !matches!(method.ok_type(), HybridType::Void) {
            return Err(SpecError::validation(format!(
                "handle '{}': `close = \"{close_name}\"` must return `()` or `Result<(), E>`",
                alias.name
            )));
        }
    }
    Ok(())
}

/// Rejects cyclic value-embedded structs/tagged-enums (`struct A { b: B }`, `enum E { A(E) }`,
/// or through `Option<B>` / `[B; N]`), which have infinite size in Rust and C++20.
/// `Box<T>` and `Vec<T>` introduce heap indirection and break direct value-size cycles.
pub(super) fn detect_recursive_value_types(
    struct_map: &BTreeMap<&str, &HybridStructSpec>,
    tagged_enum_map: &BTreeMap<&str, &HybridTaggedEnumSpec>,
) -> Result<(), SpecError> {
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Mark {
        Visiting,
        Visited,
    }

    fn dfs<'a>(
        name: &'a str,
        struct_map: &BTreeMap<&'a str, &'a HybridStructSpec>,
        tagged_enum_map: &BTreeMap<&'a str, &'a HybridTaggedEnumSpec>,
        marks: &mut BTreeMap<&'a str, Mark>,
        stack: &mut Vec<&'a str>,
    ) -> Result<(), SpecError> {
        if let Some(mark) = marks.get(name) {
            if *mark == Mark::Visiting {
                stack.push(name);
                return Err(SpecError::validation(format!(
                    "recursive infinite-size value type cycle detected (break recursion with `Box<T>` or `Vec<T>`): {}",
                    stack.join(" -> ")
                )));
            }
            return Ok(());
        }
        marks.insert(name, Mark::Visiting);
        stack.push(name);
        if let Some(spec) = struct_map.get(name) {
            for field in &spec.fields {
                collect_direct_value_edges(&field.ty, &mut |target| {
                    dfs(target, struct_map, tagged_enum_map, marks, stack)
                })?;
            }
        } else if let Some(te) = tagged_enum_map.get(name) {
            for v in &te.variants {
                for ty in v.field_types() {
                    collect_direct_value_edges(ty, &mut |target| {
                        dfs(target, struct_map, tagged_enum_map, marks, stack)
                    })?;
                }
            }
        }
        stack.pop();
        marks.insert(name, Mark::Visited);
        Ok(())
    }

    fn collect_direct_value_edges<'a, F>(ty: &'a HybridType, f: &mut F) -> Result<(), SpecError>
    where
        F: FnMut(&'a str) -> Result<(), SpecError>,
    {
        match ty {
            HybridType::Struct(name) | HybridType::TaggedEnum(name) => f(name.as_str()),
            HybridType::Optional(inner) | HybridType::FixedArray { elem: inner, .. } => {
                collect_direct_value_edges(inner, f)
            }
            // `Box<T>` and `Vec<T>` introduce heap indirection and break direct value-size cycles.
            _ => Ok(()),
        }
    }

    let mut marks = BTreeMap::new();
    let mut stack = Vec::new();
    for &name in struct_map.keys() {
        dfs(name, struct_map, tagged_enum_map, &mut marks, &mut stack)?;
    }
    for &name in tagged_enum_map.keys() {
        dfs(name, struct_map, tagged_enum_map, &mut marks, &mut stack)?;
    }
    Ok(())
}
