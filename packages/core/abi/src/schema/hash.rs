//! Target-independent compile-time XXH64 schema fingerprinting for [`AbiFileDescriptor`].

use super::{AbiFieldDescriptor, AbiFileDescriptor, AbiParamDescriptor, AbiRecordDescriptor};

pub(crate) const fn hash_tag_str(h: &mut crate::Xxh64Hasher, s: &str) {
    h.update_u64(s.len() as u64);
    h.update(s.as_bytes());
}

const fn hash_opt_str(h: &mut crate::Xxh64Hasher, v: Option<&str>) {
    match v {
        Some(s) => {
            h.update(&[1]);
            hash_tag_str(h, s);
        }
        None => h.update(&[0]),
    }
}

const fn hash_opt_usize(h: &mut crate::Xxh64Hasher, v: Option<usize>) {
    match v {
        Some(n) => {
            h.update(&[1]);
            h.update_u64(n as u64);
        }
        None => h.update(&[0]),
    }
}

const fn hash_fields(h: &mut crate::Xxh64Hasher, fields: &[AbiFieldDescriptor]) {
    h.update_u64(fields.len() as u64);
    let mut i = 0;
    while i < fields.len() {
        let f = &fields[i];
        hash_tag_str(h, f.name);
        hash_tag_str(h, f.abi_type());
        hash_opt_usize(h, f.expected_offset);
        hash_opt_usize(h, f.expected_offset_64);
        i += 1;
    }
}

const fn hash_params_and_ret(
    h: &mut crate::Xxh64Hasher,
    params: &[AbiParamDescriptor],
    return_type: &str,
) {
    h.update_u64(params.len() as u64);
    let mut j = 0;
    while j < params.len() {
        hash_tag_str(h, params[j].name);
        hash_tag_str(h, params[j].ty);
        j += 1;
    }
    hash_tag_str(h, return_type);
}

/// Target-independent compile-time XXH64 fingerprint of an [`AbiFileDescriptor`].
///
/// Never hashes target-dependent `size`, `align`, `field.offset`, or `slots_offset`, so the
/// resulting digest is identical across LP64, LLP64, ILP32, i386 System V, and `wasm32`.
pub const fn hash_abi_descriptor_into(h: &mut crate::Xxh64Hasher, desc: &AbiFileDescriptor) {
    hash_opt_str(h, desc.namespace);
    h.update_u64(desc.consts.len() as u64);
    let mut i = 0;
    while i < desc.consts.len() {
        let c = &desc.consts[i];
        hash_tag_str(h, "const");
        hash_tag_str(h, c.name);
        hash_tag_str(h, c.ty);
        h.update_u64(c.value);
        i += 1;
    }

    h.update_u64(desc.aliases.len() as u64);
    i = 0;
    while i < desc.aliases.len() {
        let a = &desc.aliases[i];
        hash_tag_str(h, "alias");
        hash_tag_str(h, a.name);
        hash_tag_str(h, a.target);
        i += 1;
    }

    h.update_u64(desc.callbacks.len() as u64);
    i = 0;
    while i < desc.callbacks.len() {
        let cb = &desc.callbacks[i];
        hash_tag_str(h, "callback");
        hash_tag_str(h, cb.name);
        hash_params_and_ret(h, cb.params, cb.return_type);
        i += 1;
    }

    h.update_u64(desc.enums.len() as u64);
    i = 0;
    while i < desc.enums.len() {
        let e = &desc.enums[i];
        hash_tag_str(h, "enum");
        hash_tag_str(h, e.name);
        hash_tag_str(h, e.repr);
        h.update_u64(e.variants.len() as u64);
        let mut j = 0;
        while j < e.variants.len() {
            hash_tag_str(h, e.variants[j].name);
            h.update_u64(e.variants[j].value as u64);
            j += 1;
        }
        i += 1;
    }

    h.update_u64(desc.records.len() as u64);
    i = 0;
    while i < desc.records.len() {
        match &desc.records[i] {
            AbiRecordDescriptor::Struct(s) => {
                hash_tag_str(h, "struct");
                hash_tag_str(h, s.name);
                hash_opt_usize(h, s.explicit_align);
                hash_opt_usize(h, s.expected_size);
                hash_opt_usize(h, s.expected_size_64);
                hash_fields(h, s.fields);
            }
            AbiRecordDescriptor::Union(u) => {
                hash_tag_str(h, "union");
                hash_tag_str(h, u.name);
                hash_opt_usize(h, u.explicit_align);
                hash_opt_usize(h, u.expected_size);
                hash_opt_usize(h, u.expected_size_64);
                hash_fields(h, u.fields);
            }
        }
        i += 1;
    }

    h.update_u64(desc.vtables.len() as u64);
    i = 0;
    while i < desc.vtables.len() {
        let v = &desc.vtables[i];
        hash_tag_str(h, "vtable");
        hash_tag_str(h, v.name);
        hash_opt_str(h, v.module_name);
        match v.interface_id {
            Some(id) => {
                h.update(&[1]);
                h.update_u64(id.raw() as u64);
            }
            None => h.update(&[0]),
        }
        hash_fields(h, v.header_fields);
        h.update_u64(v.methods.len() as u64);
        let mut j = 0;
        while j < v.methods.len() {
            let m = &v.methods[j];
            hash_tag_str(h, m.name);
            h.update(&[m.optional as u8]);
            hash_params_and_ret(h, m.params, m.return_type);
            j += 1;
        }
        i += 1;
    }
}

/// Computes the deterministic, target-independent compile-time XXH64 fingerprint of
/// [`super::core_abi_descriptor`] directly from the `#[derive(NvAbi)]` metadata (zero hardcoded hex).
pub const fn compute_core_abi_schema_hash() -> u64 {
    let mut h = crate::Xxh64Hasher::new(0);
    hash_tag_str(&mut h, "nv.core_abi.v3");
    hash_abi_descriptor_into(&mut h, &super::core_abi_descriptor());
    h.digest()
}
