//! MIR constant and relocation extraction for the link-time hybrid IR.

use rustc_middle::mir::{self, ConstValue};
use rustc_middle::mir::interpret::{AllocId, GlobalAlloc, Scalar};
use rustc_middle::ty::{self, Ty};

use crate::cgu::CguCx;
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
                    IrConst::RawAlloc { bytes, relocs: Vec::new(), ty: ty_id }
                }
            }
        }
        ConstValue::Scalar(Scalar::Ptr(ptr, _)) => {
            let (prov, _offset) = ptr.prov_and_relative_offset();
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
                GlobalAlloc::Static(def_id) => {
                    IrConst::StaticRef { name: cgu.namer.static_name(def_id), ty: ty_id }
                }
                GlobalAlloc::Memory(alloc) => extract_alloc_bytes(cgu, alloc.inner(), ty, ty_id, 0),
                GlobalAlloc::TypeId { ty: tid_ty } => {
                    let hash = tcx.type_id_hash(tid_ty).as_u128();
                    IrConst::Str(format!("{hash:032x}"))
                }
                _ => IrConst::Unsupported(format!("unsupported scalar pointer `{ty}`")),
            }
        }
        ConstValue::Slice { alloc_id, meta } => {
            if let GlobalAlloc::Memory(alloc) = tcx.global_alloc(alloc_id) {
                let raw = alloc.inner();
                let len = meta as usize;
                let end = len.min(raw.len());
                let bytes = raw.inspect_with_uninit_and_ptr_outside_interpreter(0..end);
                if matches!(ty.builtin_deref(true).map(Ty::kind), Some(ty::Str))
                    && let Ok(s) = std::str::from_utf8(bytes)
                {
                    return IrConst::Str(s.to_owned());
                }
                return IrConst::RawAlloc { bytes: bytes.to_vec(), relocs: Vec::new(), ty: ty_id };
            }
            IrConst::Unsupported(format!("unsupported slice constant `{ty}`"))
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
                let bytes =
                    raw.inspect_with_uninit_and_ptr_outside_interpreter(start..end).to_vec();
                let relocs = extract_relocs(cgu, raw, start, end, 0);
                return IrConst::RawAlloc { bytes, relocs, ty: ty_id };
            }
            IrConst::Unsupported(format!("unsupported indirect constant `{ty}`"))
        }
    }
}

pub(super) fn extract_alloc_bytes<'tcx>(
    cgu: &CguCx<'tcx>,
    alloc: &mir::interpret::Allocation,
    _ty: Ty<'tcx>,
    ty_id: TypeId,
    depth: u8,
) -> IrConst {
    let bytes = alloc.inspect_with_uninit_and_ptr_outside_interpreter(0..alloc.len()).to_vec();
    let relocs = extract_relocs(cgu, alloc, 0, alloc.len(), depth);
    IrConst::RawAlloc { bytes, relocs, ty: ty_id }
}

pub(super) fn extract_relocs<'tcx>(
    cgu: &CguCx<'tcx>,
    alloc: &mir::interpret::Allocation,
    start: usize,
    end: usize,
    depth: u8,
) -> Vec<IrReloc> {
    if depth >= 8 {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (offset, prov) in alloc.provenance().ptrs().iter() {
        let off = offset.bytes_usize();
        if off < start || off >= end {
            continue;
        }
        let target = match cgu.tcx.global_alloc(prov.alloc_id()) {
            GlobalAlloc::Static(def_id) => IrRelocTarget::Static(cgu.namer.static_name(def_id)),
            GlobalAlloc::Function { instance } => {
                let name = cgu.namer.fn_name(instance);
                if matches!(
                    instance.def,
                    ty::InstanceKind::Shim(ty::ShimKind::ClosureOnce { .. })
                ) {
                    IrRelocTarget::ClosureOnceFn(name)
                } else {
                    IrRelocTarget::Fn(name)
                }
            }
            GlobalAlloc::Memory(sub) => {
                let raw = sub.inner();
                let bytes =
                    raw.inspect_with_uninit_and_ptr_outside_interpreter(0..raw.len()).to_vec();
                let relocs = extract_relocs(cgu, raw, 0, raw.len(), depth + 1);
                IrRelocTarget::Alloc { bytes, relocs }
            }
            GlobalAlloc::VTable(..) | GlobalAlloc::TypeId { .. } => continue,
        };
        out.push(IrReloc { offset: (off - start) as u32, target });
    }
    out
}

/// Silence unused import when `AllocId` is only needed via `prov.alloc_id()`.
const _: Option<AllocId> = None;
