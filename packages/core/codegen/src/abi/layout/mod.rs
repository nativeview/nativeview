//! ABI type spellings and the C layout of every record on 32-bit and 64-bit targets.
//!
//! `#[derive(NvAbi)]` records `rustc`'s field offsets for the build target only. Hosts also run on
//! 32-bit targets, so this module recomputes every record's C layout for the three data models NV
//! runs on, from the field types:
//!
//! - **LP64 / LLP64** (64-bit pointers);
//! - **ILP32** with 8-byte-aligned 64-bit fields (`armeabi-v7a`, `arm64_32` watchOS, wasm32, Windows x86);
//! - **i386 System V** (Android x86, 32-bit Linux), where 64-bit fields are only 4-byte aligned
//!   inside structs.
//!
//! It then checks the model of the running build against `rustc` and every declared `offset` /
//! `size` contract. A record whose layout drifts is a codegen error, never a wrong `static_assert`.

mod types;

use std::collections::{BTreeMap, BTreeSet};

use nativeview_abi::schema::{AbiFileDescriptor, AbiRecordDescriptor};

use crate::error::CodegenError;
pub use types::{FieldLayout, Model, RecordLayout, Scalar, Ty, Width};
use types::{Shape, bad_type};

/// Computes the layout of every record of `files`, in declaration order, and checks it against
/// `rustc` and the declared contracts.
pub fn layout_records<'a>(
    files: &[&'a AbiFileDescriptor],
) -> Result<Vec<RecordLayout<'a>>, CodegenError> {
    layout_records_on(&[], &[], files)
}

/// [`layout_records`] for files whose records may store records, aliases, or callbacks of an
/// already laid out header they include (`base`, `base_files`), e.g. the runtime ABI storing
/// `NvStrSlice` by value.
pub fn layout_records_on<'a>(
    base: &[RecordLayout<'a>],
    base_files: &[&'a AbiFileDescriptor],
    files: &[&'a AbiFileDescriptor],
) -> Result<Vec<RecordLayout<'a>>, CodegenError> {
    let mut shapes: BTreeMap<&'a str, Shape> = base
        .iter()
        .map(|r| (r.name, Shape { size: r.size, align: r.align }))
        .collect();
    let mut enums: BTreeSet<&'a str> = BTreeSet::new();
    let mut callbacks: BTreeSet<&'a str> = BTreeSet::new();
    let embedded = embedded_by_value(base_files, files);

    // Enums have no storable shape (C enums are `int`-sized), so every by-value use, also through
    // an array or an alias, is rejected; they are collected before any alias is shaped.
    for e in base_files.iter().chain(files).flat_map(|f| f.enums) {
        Scalar::parse(e.repr).ok_or_else(|| bad_type(e.repr, "enum repr"))?;
        enums.insert(e.name);
    }
    for cb in base_files.iter().chain(files).flat_map(|f| f.callbacks) {
        callbacks.insert(cb.name);
        shapes.insert(cb.name, Shape::POINTER);
    }
    for alias in base_files.iter().chain(files).flat_map(|f| f.aliases) {
        let shape = shape_of(Ty::parse(alias.target)?, &shapes, &enums, &callbacks, alias.name)?;
        shapes.insert(alias.name, shape);
        if let Some(rn) = alias.rust_name {
            shapes.insert(rn, shape);
        }
    }
    let mut out = Vec::new();
    for file in files {
        for record in file.records {
            let layout = layout_record(record, &shapes, &enums, &callbacks, &embedded)?;
            check_against_rustc(record, &layout)?;
            shapes.insert(
                layout.name,
                Shape {
                    size: layout.size,
                    align: layout.align,
                },
            );
            out.push(layout);
        }
    }
    Ok(out)
}

fn shape_of(
    ty: Ty<'_>,
    shapes: &BTreeMap<&str, Shape>,
    enums: &BTreeSet<&str>,
    callbacks: &BTreeSet<&str>,
    ctx: &str,
) -> Result<Shape, CodegenError> {
    Ok(match ty {
        // A pointer's size does not depend on its pointee, so the pointee is not walked.
        Ty::Ptr { .. } => Shape::POINTER,
        Ty::Nullable(inner) if callbacks.contains(inner) => Shape::POINTER,
        Ty::Nullable(inner) => {
            return Err(CodegenError::validation(format!(
                "`{ctx}`: `Option<{inner}>` is only valid for declared callback typedefs"
            )));
        }
        Ty::Named(name) if enums.contains(name) => {
            return Err(CodegenError::validation(format!(
                "`{ctx}` stores enum `{name}` by value: C enums are `int`-sized whatever the Rust repr; store its integer repr"
            )));
        }
        Ty::Scalar(s) => s.shape(),
        Ty::Array { len: 0, .. } => {
            return Err(bad_type(ctx, "zero-length arrays are not valid C"));
        }
        Ty::Array { elem, len } => {
            let e = shape_of(Ty::parse(elem)?, shapes, enums, callbacks, ctx)?;
            let mut size = [0; 3];
            for (out, n) in size.iter_mut().zip(e.size.0) {
                *out = n
                    .checked_mul(len)
                    .ok_or_else(|| bad_type(ctx, "array size overflows usize"))?;
            }
            Shape {
                size: Width(size),
                align: e.align,
            }
        }
        Ty::Named(name) => *shapes.get(name).ok_or_else(|| {
            CodegenError::validation(format!("`{ctx}` uses `{name}` before it is declared"))
        })?,
        Ty::Unit | Ty::Void => {
            return Err(bad_type(ctx, "`()` / `c_void` cannot be stored by value"));
        }
    })
}

/// Names of records some other record stores by value (`T`, `[T; N]`, or through a type alias),
/// so their alignment is part of a containing layout.
fn embedded_by_value<'a>(
    base_files: &[&'a AbiFileDescriptor],
    files: &[&'a AbiFileDescriptor],
) -> BTreeSet<&'a str> {
    let mut aliases: BTreeMap<&str, &str> = BTreeMap::new();
    for a in base_files.iter().chain(files).flat_map(|f| f.aliases) {
        aliases.insert(a.name, a.target);
        if let Some(rn) = a.rust_name {
            aliases.insert(rn, a.target);
        }
    }
    let mut out = BTreeSet::new();
    for record in files.iter().flat_map(|f| f.records) {
        let fields = match record {
            AbiRecordDescriptor::Struct(s) => s.fields,
            AbiRecordDescriptor::Union(u) => u.fields,
        };
        for f in fields {
            let mut ty = Ty::parse(f.abi_type());
            for _ in 0..=aliases.len() {
                while let Ok(Ty::Array { elem, .. }) = ty {
                    ty = Ty::parse(elem);
                }
                let Ok(Ty::Named(name)) = ty else { break };
                match aliases.get(name) {
                    Some(target) => ty = Ty::parse(target),
                    None => {
                        out.insert(name);
                        break;
                    }
                }
            }
        }
    }
    out
}

fn layout_record<'a>(
    record: &'a AbiRecordDescriptor,
    shapes: &BTreeMap<&str, Shape>,
    enums: &BTreeSet<&str>,
    callbacks: &BTreeSet<&str>,
    embedded: &BTreeSet<&str>,
) -> Result<RecordLayout<'a>, CodegenError> {
    let (name, doc, is_union, descs, explicit_align) = match record {
        AbiRecordDescriptor::Struct(s) => (s.name, s.doc, false, s.fields, s.explicit_align),
        AbiRecordDescriptor::Union(u) => (u.name, u.doc, true, u.fields, u.explicit_align),
    };
    let mut fields = Vec::with_capacity(descs.len());
    let (mut end, mut align) = (Width::same(0), Width::same(1));
    for desc in descs {
        let ty = Ty::parse(desc.abi_type())?;
        let ctx = name;
        let shape = shape_of(ty, shapes, enums, callbacks, ctx)?;
        let offset = if is_union {
            Width::same(0)
        } else {
            end.try_zip(shape.align, round_up, ctx)?
        };
        end = end.zip(
            offset.try_zip(shape.size, usize::checked_add, ctx)?,
            usize::max,
        );
        align = align.zip(shape.align, usize::max);
        fields.push(FieldLayout { desc, ty, offset });
    }
    let natural_align = align;
    let natural_size = end.try_zip(align, round_up, name)?;
    let (mut alignas, mut slab_align) = (None, None);
    if let Some(explicit) = explicit_align {
        if !explicit.is_power_of_two() {
            return Err(bad_type(name, "`align(N)` must be a non-zero power of two"));
        }
        if align.0.iter().any(|&n| explicit > n) {
            let over = align.zip(Width::same(explicit), usize::max);
            if explicit <= MAX_C_ALIGNAS {
                alignas = Some(explicit);
                align = over;
            } else if natural_size.try_zip(over, round_up, name)? == natural_size
                && !embedded.contains(name)
            {
                slab_align = Some(explicit);
            } else {
                return Err(bad_type(
                    name,
                    &format!(
                        "`align({explicit})` changes the C layout, and C / Swift hosts cannot over-align past {MAX_C_ALIGNAS}"
                    ),
                ));
            }
        }
    }
    let size = end.try_zip(align, round_up, name)?;
    Ok(RecordLayout {
        name,
        doc,
        is_union,
        size,
        align,
        fields,
        alignas,
        slab_align,
        natural_align,
    })
}

/// Largest `align(N)` C reproduces with `NV_ALIGNAS(N)` (Swift's ClangImporter rejects more).
pub const MAX_C_ALIGNAS: usize = 16;

/// `n` rounded up to `align` (a power of two, so never 0), or `None` on overflow.
fn round_up(n: usize, align: usize) -> Option<usize> {
    n.div_ceil(align).checked_mul(align)
}

/// `rustc`'s offsets are those of the running build; every declared contract must hold too.
fn check_against_rustc(
    record: &AbiRecordDescriptor,
    layout: &RecordLayout<'_>,
) -> Result<(), CodegenError> {
    let (size, align, expected_size, expected_size_64) = match record {
        AbiRecordDescriptor::Struct(s) => (s.size, s.align, s.expected_size, s.expected_size_64),
        AbiRecordDescriptor::Union(u) => (u.size, u.align, u.expected_size, u.expected_size_64),
    };
    let host = Model::host();
    let fail = |what: String| {
        Err(CodegenError::validation(format!(
            "`{}` C layout drifted from `rustc`: {what}",
            layout.name
        )))
    };
    if layout.size.at(host) != size {
        return fail(format!("size {} != rustc {size}", layout.size.at(host)));
    }
    let c_align = layout.align.at(host);
    if c_align.max(layout.slab_align.unwrap_or(1)) != align {
        return fail(format!("alignment {c_align} != rustc {align}"));
    }
    if expected_size.is_some_and(|n| layout.size.fixed() != Some(n)) {
        return fail(format!(
            "size {:?} breaks the `size = {expected_size:?}` contract",
            layout.size
        ));
    }
    if expected_size_64.is_some_and(|n| layout.size.p64() != n) {
        return fail(format!(
            "64-bit size {} breaks `size_64 = {expected_size_64:?}`",
            layout.size.p64()
        ));
    }
    for f in &layout.fields {
        let d = f.desc;
        if f.offset.at(host) != d.offset {
            return fail(format!(
                "`{}` offset {} != rustc {}",
                d.name,
                f.offset.at(host),
                d.offset
            ));
        }
        if d.expected_offset
            .is_some_and(|n| f.offset.fixed() != Some(n))
        {
            return fail(format!(
                "`{}` offset {:?} breaks `offset = {:?}`",
                d.name, f.offset, d.expected_offset
            ));
        }
        if d.expected_offset_64.is_some_and(|n| f.offset.p64() != n) {
            return fail(format!(
                "`{}` 64-bit offset {} breaks `offset64`",
                d.name,
                f.offset.p64()
            ));
        }
    }
    Ok(())
}

mod vtable;

pub use vtable::{VtableHeaderLayout, layout_vtable_headers_on};

#[cfg(test)]
mod tests;
