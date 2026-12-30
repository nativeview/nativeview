//! MIR constant and relocation extraction for the link-time hybrid IR.

use rustc_abi::Size;
use rustc_middle::mir::ConstValue;
use rustc_middle::mir::interpret::{
    AllocId, Allocation, GlobalAlloc, InitChunk, Scalar, alloc_range,
};
use rustc_middle::ty::{self, Ty};

use crate::cgu::CguCx;
use crate::constant::static_type;
use crate::value::{self, typing_env};

use crate::ir::body::{IrConst, IrReloc, IrRelocTarget};
use crate::ir::types::TypeId;

pub(super) fn extract_const_value<'tcx>(
    cgu: &CguCx<'tcx>,
    val: ConstValue,
    ty: Ty<'tcx>,
    ty_id: TypeId,
) -> IrConst {
    let tcx = cgu.tcx;
    match val {
        ConstValue::ZeroSized => IrConst::Zst,
        ConstValue::Scalar(Scalar::Int(int)) => {
            let peeled = value::peel_pattern(value::peel_transparent(tcx, ty));
            match peeled.kind() {
                ty::Bool => IrConst::Bool(int.to_uint(int.size()) != 0),
                ty::Char => IrConst::Char(int.to_uint(int.size()) as u32),
                ty::Float(ft) => IrConst::Float {
                    bits: ft.bit_width() as u16,
                    raw_bits: int.to_uint(int.size()) as u64,
                },
                ty::Int(_) | ty::Uint(_) | ty::RawPtr(..) => {
                    let bits = int.size().bits() as u16;
                    let signed = matches!(peeled.kind(), ty::Int(_));
                    IrConst::Int { bits, signed, value: int.to_uint(int.size()) }
                }
                _ => {
                    let bytes =
                        int.to_uint(int.size()).to_le_bytes()[..int.size().bytes_usize()].to_vec();
                    IrConst::RawAlloc { bytes, unwritten: Vec::new(), relocs: Vec::new(), ty: ty_id }
                }
            }
        }
        ConstValue::Scalar(Scalar::Ptr(ptr, _)) => {
            let (prov, offset) = ptr.prov_and_relative_offset();
            match tcx.global_alloc(prov.alloc_id()) {
                GlobalAlloc::Function { instance } => {
                    let name = cgu.namer.fn_name(instance);
                    if matches!(
                        instance.def,
                        ty::InstanceKind::Shim(ty::ShimKind::ClosureOnce { .. })
                    ) {
                        IrConst::ClosureOnceFnPtr(name)
                    } else {
                        IrConst::FnPtr(name)
                    }
                }
                GlobalAlloc::Static(def_id) if offset.bytes() == 0 => IrConst::StaticRef {
                    name: cgu.namer.static_name(def_id),
                    ty: ty_id,
                    of: cgu.intern_type(static_type(cgu.tcx, def_id)),
                },
                GlobalAlloc::TypeId { ty: tid_ty } => {
                    let hash = tcx.type_id_hash(tid_ty).as_u128();
                    IrConst::Str(format!("{hash:032x}"))
                }
                _ => pointer(cgu, prov.alloc_id(), &[offset.bytes()], ty_id),
            }
        }
        ConstValue::Slice { alloc_id, meta } => {
            if let GlobalAlloc::Memory(alloc) = tcx.global_alloc(alloc_id)
                && matches!(ty.builtin_deref(true).map(Ty::kind), Some(ty::Str))
                && let raw = alloc.inner()
                && let end = raw.len().min(meta as usize)
                && let bytes = raw.inspect_with_uninit_and_ptr_outside_interpreter(0..end)
                && let Ok(s) = std::str::from_utf8(bytes)
            {
                return IrConst::Str(s.to_owned());
            }
            pointer(cgu, alloc_id, &[0, meta], ty_id)
        }
        ConstValue::Indirect { alloc_id, offset } => {
            if let GlobalAlloc::Memory(alloc) = tcx.global_alloc(alloc_id) {
                let raw = alloc.inner();
                let start = offset.bytes_usize();
                let size = tcx
                    .layout_of(typing_env().as_query_input(ty))
                    .map(|l| l.size.bytes_usize())
                    .unwrap_or(raw.len().saturating_sub(start));
                let end = (start + size).min(raw.len());
                let (bytes, unwritten) = extract_bytes(raw, start, end);
                let relocs = extract_relocs(cgu, raw, start, end);
                return IrConst::RawAlloc { bytes, unwritten, relocs, ty: ty_id };
            }
            IrConst::Unsupported(format!("unsupported indirect constant `{ty}`"))
        }
    }
}

/// The constant pointer to something in the allocation `into`, whose words are the offset in it and,
/// for a wide one, the length.
fn pointer(cgu: &CguCx<'_>, into: AllocId, words: &[u64], ty: TypeId) -> IrConst {
    let bytes = words.iter().flat_map(|word| (*word as u32).to_le_bytes()).collect();
    let relocs = vec![IrReloc { offset: 0, target: target(cgu, into) }];
    IrConst::RawAlloc { bytes, unwritten: Vec::new(), relocs, ty }
}

/// The value of type `ty` that a whole allocation is.
pub(super) fn extract_alloc(cgu: &CguCx<'_>, alloc: &Allocation, ty: TypeId) -> IrConst {
    let (bytes, unwritten) = extract_bytes(alloc, 0, alloc.len());
    IrConst::RawAlloc { bytes, unwritten, relocs: extract_relocs(cgu, alloc, 0, alloc.len()), ty }
}

/// The bytes `start` to `end` of `alloc`, and the runs of them that nothing was written to.
fn extract_bytes(alloc: &Allocation, start: usize, end: usize) -> (Vec<u8>, Vec<(u32, u32)>) {
    let bytes = alloc.inspect_with_uninit_and_ptr_outside_interpreter(start..end).to_vec();
    let at = |size: Size| (size.bytes_usize() - start) as u32;
    let range = alloc_range(Size::from_bytes(start), Size::from_bytes(end - start));
    let chunks = alloc.init_mask().range_as_init_chunks(range);
    let unwritten = chunks.filter_map(|chunk| match chunk {
        InitChunk::Uninit(run) => Some((at(run.start), at(run.end))),
        InitChunk::Init(_) => None,
    });
    (bytes, unwritten.collect())
}

/// The pointers between the bytes `start` and `end` of `alloc`, relative to `start`.
fn extract_relocs(cgu: &CguCx<'_>, alloc: &Allocation, start: usize, end: usize) -> Vec<IrReloc> {
    let pointers = alloc.provenance().ptrs().iter();
    let inside = pointers.filter(|(offset, _)| (start..end).contains(&offset.bytes_usize()));
    inside
        .filter(|(_, prov)| {
            !matches!(cgu.tcx.global_alloc(prov.alloc_id()), GlobalAlloc::TypeId { .. })
        })
        .map(|(offset, prov)| IrReloc {
            offset: (offset.bytes_usize() - start) as u32,
            target: target(cgu, prov.alloc_id()),
        })
        .collect()
}

/// What a pointer into `alloc_id` points into.
fn target(cgu: &CguCx<'_>, alloc_id: AllocId) -> IrRelocTarget {
    match cgu.tcx.global_alloc(alloc_id) {
        GlobalAlloc::Static(def_id) => IrRelocTarget::Static {
            name: cgu.namer.static_name(def_id),
            ty: cgu.intern_type(static_type(cgu.tcx, def_id)),
        },
        GlobalAlloc::Function { instance } => {
            let name = cgu.namer.fn_name(instance);
            match instance.def {
                ty::InstanceKind::Shim(ty::ShimKind::ClosureOnce { .. }) => {
                    IrRelocTarget::ClosureOnceFn(name)
                }
                _ => IrRelocTarget::Fn(name),
            }
        }
        GlobalAlloc::Memory(alloc) => {
            let alloc = alloc.inner();
            let (bytes, unwritten) = extract_bytes(alloc, 0, alloc.len());
            IrRelocTarget::Alloc {
                bytes,
                unwritten,
                relocs: extract_relocs(cgu, alloc, 0, alloc.len()),
                align: alloc.align.bytes() as u32,
            }
        }
        GlobalAlloc::VTable(ty, preds) => IrRelocTarget::Vtable {
            name: crate::vtable::vtable(cgu, ty, crate::vtable::principal(cgu.tcx, preds)),
            ty: cgu.intern_type(ty),
        },
        GlobalAlloc::TypeId { ty } => {
            IrRelocTarget::Unsupported(format!("unsupported pointer to the `TypeId` of `{ty}`"))
        }
    }
}
