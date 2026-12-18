//! Deterministic XXH64 schema hashing and transitive type-reference expansion.

use std::collections::BTreeSet;

use nativeview_hash::Xxh64Hasher;

use super::{
    HybridAliasSpec, HybridEnumSpec, HybridFileSpec, HybridMethodSpec, HybridStructSpec,
    HybridTaggedEnumSpec, HybridTaggedVariantFields,
};

pub(crate) fn hash_str(h: &mut Xxh64Hasher, s: &str) {
    h.update_u32(s.len() as u32);
    h.update(s.as_bytes());
}

pub(super) fn hash_method(
    h: &mut Xxh64Hasher,
    m: &HybridMethodSpec,
    ref_structs: &mut BTreeSet<String>,
    ref_enums: &mut BTreeSet<String>,
    ref_tagged: &mut BTreeSet<String>,
    ref_handles: &mut BTreeSet<String>,
) {
    hash_str(h, "method");
    hash_str(h, &m.name);
    h.update(&[u8::from(m.is_async), u8::from(m.optional)]);
    if m.batchable {
        hash_str(h, "batchable");
    }
    h.update_u32(m.params.len() as u32);
    for p in &m.params {
        hash_str(h, &p.name);
        hash_str(h, &p.ty.canonical_signature());
        p.ty.collect_all_refs(ref_structs, ref_enums, ref_tagged, ref_handles);
    }
    hash_str(h, &m.return_type.canonical_signature());
    m.return_type
        .collect_all_refs(ref_structs, ref_enums, ref_tagged, ref_handles);
}

pub(super) fn hash_alias(h: &mut Xxh64Hasher, a: &HybridAliasSpec) {
    hash_str(h, "alias");
    hash_str(h, &a.name);
    hash_str(h, &a.target.canonical_signature());
    if let Some(close) = &a.close_method {
        hash_str(h, "close");
        hash_str(h, close);
    }
}

pub(super) fn hash_enum(h: &mut Xxh64Hasher, e: &HybridEnumSpec) {
    hash_str(h, "enum");
    hash_str(h, &e.name);
    hash_str(h, e.repr_str());
    for v in &e.variants {
        hash_str(h, &v.name);
        h.update(&v.value.to_le_bytes());
    }
}

pub(super) fn hash_tagged_enum(h: &mut Xxh64Hasher, te: &HybridTaggedEnumSpec) {
    hash_str(h, "tagged_enum");
    hash_str(h, &te.name);
    h.update_u32(te.variants.len() as u32);
    for v in &te.variants {
        hash_str(h, &v.name);
        h.update(&[v.tag]);
        match &v.fields {
            HybridTaggedVariantFields::Unit => hash_str(h, "unit"),
            HybridTaggedVariantFields::Tuple(tys) => {
                hash_str(h, "tuple");
                h.update_u32(tys.len() as u32);
                for ty in tys {
                    hash_str(h, &ty.canonical_signature());
                }
            }
            HybridTaggedVariantFields::Struct(fields) => {
                hash_str(h, "struct");
                h.update_u32(fields.len() as u32);
                for f in fields {
                    hash_str(h, &f.name);
                    hash_str(h, &f.ty.canonical_signature());
                }
            }
        }
    }
}

pub(super) fn hash_struct(h: &mut Xxh64Hasher, s: &HybridStructSpec) {
    hash_str(h, if s.is_union { "union" } else { "struct" });
    hash_str(h, &s.name);
    if let Some(align) = s.align {
        hash_str(h, "align");
        h.update_u64(align as u64);
    }
    if let Some(sz) = s.expected_size {
        hash_str(h, "size");
        h.update_u64(sz as u64);
    }
    if let Some(sz64) = s.expected_size_64 {
        hash_str(h, "size64");
        h.update_u64(sz64 as u64);
    }
    for f in &s.fields {
        hash_str(h, &f.name);
        hash_str(h, &f.ty.canonical_signature());
        if let Some(off) = f.offset {
            hash_str(h, "offset");
            h.update_u64(off as u64);
        }
        if let Some(off64) = f.offset_64 {
            hash_str(h, "offset64");
            h.update_u64(off64 as u64);
        }
    }
}

pub(super) fn expand_transitive_refs(
    file: &HybridFileSpec,
    mut pending_structs: BTreeSet<String>,
    mut seen_enums: BTreeSet<String>,
    mut pending_tagged: BTreeSet<String>,
    mut seen_handles: BTreeSet<String>,
) -> (
    BTreeSet<String>,
    BTreeSet<String>,
    BTreeSet<String>,
    BTreeSet<String>,
) {
    let mut seen_structs = BTreeSet::new();
    let mut seen_tagged = BTreeSet::new();
    loop {
        let mut progressed = false;
        while let Some(name) = pending_structs.pop_first() {
            if !seen_structs.insert(name.clone()) {
                continue;
            }
            progressed = true;
            if let Some(s) = file.find_struct(&name) {
                for f in &s.fields {
                    let mut cs = BTreeSet::new();
                    let mut ct = BTreeSet::new();
                    f.ty.collect_all_refs(&mut cs, &mut seen_enums, &mut ct, &mut seen_handles);
                    for n in cs {
                        if !seen_structs.contains(&n) {
                            pending_structs.insert(n);
                        }
                    }
                    for n in ct {
                        if !seen_tagged.contains(&n) {
                            pending_tagged.insert(n);
                        }
                    }
                }
            }
        }
        while let Some(name) = pending_tagged.pop_first() {
            if !seen_tagged.insert(name.clone()) {
                continue;
            }
            progressed = true;
            if let Some(te) = file.find_tagged_enum(&name) {
                for v in &te.variants {
                    for ty in v.field_types() {
                        let mut cs = BTreeSet::new();
                        let mut ct = BTreeSet::new();
                        ty.collect_all_refs(&mut cs, &mut seen_enums, &mut ct, &mut seen_handles);
                        for n in cs {
                            if !seen_structs.contains(&n) {
                                pending_structs.insert(n);
                            }
                        }
                        for n in ct {
                            if !seen_tagged.contains(&n) {
                                pending_tagged.insert(n);
                            }
                        }
                    }
                }
            }
        }
        if !progressed {
            break;
        }
    }
    (seen_structs, seen_enums, seen_tagged, seen_handles)
}

pub(super) fn hash_transitive_types(
    h: &mut Xxh64Hasher,
    file: &HybridFileSpec,
    pending_structs: BTreeSet<String>,
    seen_enums: BTreeSet<String>,
    pending_tagged: BTreeSet<String>,
    seen_handles: BTreeSet<String>,
) {
    let (seen_structs, seen_enums, seen_tagged, seen_handles) = expand_transitive_refs(
        file,
        pending_structs,
        seen_enums,
        pending_tagged,
        seen_handles,
    );
    for a_name in seen_handles {
        if let Some(a) = file.find_alias(&a_name) {
            hash_alias(h, a);
        }
    }
    for e_name in seen_enums {
        if let Some(e) = file.find_enum(&e_name) {
            hash_enum(h, e);
        }
    }
    for te_name in seen_tagged {
        if let Some(te) = file.find_tagged_enum(&te_name) {
            hash_tagged_enum(h, te);
        }
    }
    for s_name in seen_structs {
        if let Some(s) = file.find_struct(&s_name) {
            hash_struct(h, s);
        }
    }
}
