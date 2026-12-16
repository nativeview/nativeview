#![forbid(unsafe_code)]
//! Pre-instantiation WebAssembly binary validation and sandboxing rewrite for Apple JSC.
//!
//! 1. **Pass 1 — Memory & Table limits**: validates every imported and defined memory/table
//!    `initial` bound against [`WasmGuestLimits`] and clamps (or injects) every `maximum` bound
//!    so `memory.grow` / `table.grow` cannot exceed the sandbox caps inside JavaScriptCore.
//! 2. **Pass 2 — Zero-index-shift fuel instrumentation** (when
//!    `limits.jsc_fuel_instrumentation` is `true`, implemented in [`fuel`]): appends 2 types,
//!    2 functions, 1 mutable `i64` global (`$__nv_fuel`), 2 exports (`__nv_set_fuel`,
//!    `__nv_get_fuel`), and 2 helper bodies at the end of their sections so zero existing
//!    indices shift, and splices deterministic fuel checks at every function entry and every
//!    `loop` body entry.

mod fuel;

use std::borrow::Cow;

use wasmparser::{
    AbstractHeapType, BinaryReaderError, Encoding, HeapType, Import, MemoryType, Parser, Payload,
    RefType, TableInit, TableType, TypeRef,
};

use crate::error::GuestLoadError;

use super::super::sandbox::{
    max_memory_pages, validate_and_clamp_memory, validate_and_clamp_table,
};
use super::super::WasmGuestLimits;
use fuel::{
    append_vec_section, build_instrumented_code_section, collect_fuel_points, encode_fuel_exports,
    encode_fuel_global, leb_i64, leb_u32, leb_u64, push_name, push_section, ParsedFunction,
    EXPORT_GET_FUEL, EXPORT_SET_FUEL,
};

const WASM_HEADER: [u8; 8] = [0x00, b'a', b's', b'm', 0x01, 0x00, 0x00, 0x00];

/// Rewritten WebAssembly module ready for `new WebAssembly.Module(...)` in JSC.
pub(crate) struct PreparedWasm<'a> {
    pub(crate) bytes: Cow<'a, [u8]>,
    pub(crate) fuel_instrumented: bool,
}

enum SectionKind {
    Type,
    Import,
    Function,
    Table,
    Memory,
    Global,
    Export,
    Code,
    Raw { id: u8 },
}

struct ParsedSection<'a> {
    kind: SectionKind,
    canonical_order: u8,
    body: Cow<'a, [u8]>,
}

/// Validates and rewrites `wasm_bytes` for sandboxed execution in Apple `JavaScriptCore`.
/// Borrows `wasm_bytes` with zero allocations when no memory/table clamping or fuel
/// instrumentation is required.
pub(crate) fn prepare_wasm_for_jsc<'a>(
    wasm_bytes: &'a [u8],
    limits: WasmGuestLimits,
) -> Result<PreparedWasm<'a>, GuestLoadError> {
    let max_pages = max_memory_pages(limits);
    let max_table_elements = limits.max_table_elements as u64;

    let mut sections: Vec<ParsedSection<'a>> = Vec::new();
    let mut any_section_rewritten = false;
    let mut total_types: u32 = 0;
    let mut imported_funcs: u32 = 0;
    let mut defined_funcs: u32 = 0;
    let mut imported_globals: u32 = 0;
    let mut has_global_section = false;
    let mut defined_globals: u32 = 0;
    let mut has_export_section = false;
    let mut functions: Vec<ParsedFunction> = Vec::new();

    for payload in Parser::new(0).parse_all(wasm_bytes) {
        let payload = payload.map_err(compile_err)?;
        match payload {
            Payload::Version { encoding, .. } => {
                if encoding != Encoding::Module {
                    return Err(GuestLoadError::Compile(
                        "WASM components are not supported by JSC backend".into(),
                    ));
                }
            }
            Payload::TypeSection(reader) => {
                let range = reader.range();
                if limits.jsc_fuel_instrumentation {
                    for rg in reader {
                        let rg = rg.map_err(compile_err)?;
                        total_types = total_types
                            .checked_add(rg.types().len() as u32)
                            .ok_or_else(|| GuestLoadError::Compile("type count overflow".into()))?;
                    }
                }
                sections.push(ParsedSection {
                    kind: SectionKind::Type,
                    canonical_order: section_order(1),
                    body: Cow::Borrowed(&wasm_bytes[range.start..range.end]),
                });
            }
            Payload::ImportSection(reader) => {
                let range = reader.range();
                let mut needs_rewrite = false;
                let mut items = Vec::with_capacity(reader.count() as usize);
                for entry in reader.into_iter_with_offsets() {
                    let (start, imp) = entry.map_err(compile_err)?;
                    match imp.ty {
                        TypeRef::Func(_) => imported_funcs += 1,
                        TypeRef::Global(_) => imported_globals += 1,
                        TypeRef::Memory(mem) => {
                            let clamped = validate_and_clamp_memory(mem, max_pages)?;
                            if clamped != mem {
                                needs_rewrite = true;
                            }
                        }
                        TypeRef::Table(tab) => {
                            let clamped = validate_and_clamp_table(tab, max_table_elements)?;
                            if clamped != tab {
                                needs_rewrite = true;
                            }
                        }
                        TypeRef::Tag(_) => {}
                    }
                    items.push((start, imp));
                }
                let body = if needs_rewrite {
                    any_section_rewritten = true;
                    Cow::Owned(rewrite_import_section(
                        wasm_bytes,
                        range.end,
                        &items,
                        max_pages,
                        max_table_elements,
                    )?)
                } else {
                    Cow::Borrowed(&wasm_bytes[range.start..range.end])
                };
                sections.push(ParsedSection {
                    kind: SectionKind::Import,
                    canonical_order: section_order(2),
                    body,
                });
            }
            Payload::FunctionSection(reader) => {
                let range = reader.range();
                defined_funcs = reader.count();
                sections.push(ParsedSection {
                    kind: SectionKind::Function,
                    canonical_order: section_order(3),
                    body: Cow::Borrowed(&wasm_bytes[range.start..range.end]),
                });
            }
            Payload::TableSection(reader) => {
                let range = reader.range();
                let (body, rewritten) =
                    rewrite_table_section(wasm_bytes, range.clone(), reader, max_table_elements)?;
                any_section_rewritten |= rewritten;
                sections.push(ParsedSection {
                    kind: SectionKind::Table,
                    canonical_order: section_order(4),
                    body,
                });
            }
            Payload::MemorySection(reader) => {
                let range = reader.range();
                let (body, rewritten) =
                    rewrite_memory_section(wasm_bytes, range.clone(), reader, max_pages)?;
                any_section_rewritten |= rewritten;
                sections.push(ParsedSection {
                    kind: SectionKind::Memory,
                    canonical_order: section_order(5),
                    body,
                });
            }
            Payload::TagSection(reader) => {
                let range = reader.range();
                sections.push(ParsedSection {
                    kind: SectionKind::Raw { id: 13 },
                    canonical_order: section_order(13),
                    body: Cow::Borrowed(&wasm_bytes[range.start..range.end]),
                });
            }
            Payload::GlobalSection(reader) => {
                let range = reader.range();
                has_global_section = true;
                defined_globals = reader.count();
                sections.push(ParsedSection {
                    kind: SectionKind::Global,
                    canonical_order: section_order(6),
                    body: Cow::Borrowed(&wasm_bytes[range.start..range.end]),
                });
            }
            Payload::ExportSection(reader) => {
                let range = reader.range();
                has_export_section = true;
                if limits.jsc_fuel_instrumentation {
                    for exp in reader {
                        let exp = exp.map_err(compile_err)?;
                        if exp.name == EXPORT_SET_FUEL || exp.name == EXPORT_GET_FUEL {
                            return Err(GuestLoadError::Instantiate(format!(
                                "guest module exports reserved symbol `{}`",
                                exp.name
                            )));
                        }
                    }
                }
                sections.push(ParsedSection {
                    kind: SectionKind::Export,
                    canonical_order: section_order(7),
                    body: Cow::Borrowed(&wasm_bytes[range.start..range.end]),
                });
            }
            Payload::StartSection { range, .. } => {
                sections.push(ParsedSection {
                    kind: SectionKind::Raw { id: 8 },
                    canonical_order: section_order(8),
                    body: Cow::Borrowed(&wasm_bytes[range.start..range.end]),
                });
            }
            Payload::ElementSection(reader) => {
                let range = reader.range();
                sections.push(ParsedSection {
                    kind: SectionKind::Raw { id: 9 },
                    canonical_order: section_order(9),
                    body: Cow::Borrowed(&wasm_bytes[range.start..range.end]),
                });
            }
            Payload::DataCountSection { range, .. } => {
                sections.push(ParsedSection {
                    kind: SectionKind::Raw { id: 12 },
                    canonical_order: section_order(12),
                    body: Cow::Borrowed(&wasm_bytes[range.start..range.end]),
                });
            }
            Payload::CodeSectionStart { count, range, .. } => {
                if limits.jsc_fuel_instrumentation {
                    functions.reserve(count as usize);
                }
                sections.push(ParsedSection {
                    kind: SectionKind::Code,
                    canonical_order: section_order(10),
                    body: if limits.jsc_fuel_instrumentation {
                        Cow::Borrowed(&[])
                    } else {
                        Cow::Borrowed(&wasm_bytes[range.start..range.end])
                    },
                });
            }
            Payload::CodeSectionEntry(body) => {
                if limits.jsc_fuel_instrumentation {
                    let range = body.range();
                    let fuel_points = collect_fuel_points(&body)?;
                    functions.push(ParsedFunction {
                        body_start: range.start,
                        body_end: range.end,
                        fuel_points,
                    });
                }
            }
            Payload::DataSection(reader) => {
                let range = reader.range();
                sections.push(ParsedSection {
                    kind: SectionKind::Raw { id: 11 },
                    canonical_order: section_order(11),
                    body: Cow::Borrowed(&wasm_bytes[range.start..range.end]),
                });
            }
            Payload::CustomSection(reader) => {
                let range = reader.range();
                sections.push(ParsedSection {
                    kind: SectionKind::Raw { id: 0 },
                    canonical_order: 0,
                    body: Cow::Borrowed(&wasm_bytes[range.start..range.end]),
                });
            }
            Payload::End(_) => break,
            _ => {
                return Err(GuestLoadError::Compile(
                    "unsupported WebAssembly section in guest module".into(),
                ));
            }
        }
    }

    let fuel_instrumented = limits.jsc_fuel_instrumentation && defined_funcs > 0;
    if !fuel_instrumented && !any_section_rewritten {
        return Ok(PreparedWasm {
            bytes: Cow::Borrowed(wasm_bytes),
            fuel_instrumented: false,
        });
    }
    let set_fuel_ty_idx = total_types;
    let get_fuel_ty_idx = total_types
        .checked_add(1)
        .ok_or_else(|| GuestLoadError::Compile("type index overflow".into()))?;
    let set_fuel_fn_idx = imported_funcs
        .checked_add(defined_funcs)
        .ok_or_else(|| GuestLoadError::Compile("function index overflow".into()))?;
    let get_fuel_fn_idx = set_fuel_fn_idx
        .checked_add(1)
        .ok_or_else(|| GuestLoadError::Compile("function index overflow".into()))?;
    let fuel_global_idx = imported_globals
        .checked_add(defined_globals)
        .ok_or_else(|| GuestLoadError::Compile("global index overflow".into()))?;

    let mut out = Vec::with_capacity(wasm_bytes.len() + if fuel_instrumented { 512 } else { 64 });
    out.extend_from_slice(&WASM_HEADER);

    let mut global_emitted = !fuel_instrumented || has_global_section;
    let mut export_emitted = !fuel_instrumented || has_export_section;

    for sec in sections {
        if !global_emitted && sec.canonical_order > section_order(6) {
            let mut gb = Vec::with_capacity(16);
            leb_u32(1, &mut gb);
            encode_fuel_global(limits.create_fuel, &mut gb);
            push_section(6, &gb, &mut out);
            global_emitted = true;
        }
        if !export_emitted && sec.canonical_order > section_order(7) {
            let mut eb = Vec::with_capacity(48);
            leb_u32(2, &mut eb);
            encode_fuel_exports(set_fuel_fn_idx, get_fuel_fn_idx, &mut eb);
            push_section(7, &eb, &mut out);
            export_emitted = true;
        }

        match sec.kind {
            SectionKind::Type => {
                if fuel_instrumented {
                    let body = append_vec_section(&sec.body, 2, |buf| {
                        buf.extend_from_slice(&[0x60, 0x01, 0x7E, 0x00]); // (i64) -> ()
                        buf.extend_from_slice(&[0x60, 0x00, 0x01, 0x7E]); // () -> (i64)
                    })?;
                    push_section(1, &body, &mut out);
                } else {
                    push_section(1, &sec.body, &mut out);
                }
            }
            SectionKind::Import => push_section(2, &sec.body, &mut out),
            SectionKind::Function => {
                if fuel_instrumented {
                    let body = append_vec_section(&sec.body, 2, |buf| {
                        leb_u32(set_fuel_ty_idx, buf);
                        leb_u32(get_fuel_ty_idx, buf);
                    })?;
                    push_section(3, &body, &mut out);
                } else {
                    push_section(3, &sec.body, &mut out);
                }
            }
            SectionKind::Table => push_section(4, &sec.body, &mut out),
            SectionKind::Memory => push_section(5, &sec.body, &mut out),
            SectionKind::Global => {
                if fuel_instrumented {
                    let body = append_vec_section(&sec.body, 1, |buf| {
                        encode_fuel_global(limits.create_fuel, buf);
                    })?;
                    push_section(6, &body, &mut out);
                } else {
                    push_section(6, &sec.body, &mut out);
                }
            }
            SectionKind::Export => {
                if fuel_instrumented {
                    let body = append_vec_section(&sec.body, 2, |buf| {
                        encode_fuel_exports(set_fuel_fn_idx, get_fuel_fn_idx, buf);
                    })?;
                    push_section(7, &body, &mut out);
                } else {
                    push_section(7, &sec.body, &mut out);
                }
            }
            SectionKind::Code => {
                if fuel_instrumented {
                    let body =
                        build_instrumented_code_section(wasm_bytes, &functions, fuel_global_idx);
                    push_section(10, &body, &mut out);
                } else {
                    push_section(10, &sec.body, &mut out);
                }
            }
            SectionKind::Raw { id } => push_section(id, &sec.body, &mut out),
        }
    }

    if !global_emitted {
        let mut gb = Vec::with_capacity(16);
        leb_u32(1, &mut gb);
        encode_fuel_global(limits.create_fuel, &mut gb);
        push_section(6, &gb, &mut out);
    }
    if !export_emitted {
        let mut eb = Vec::with_capacity(48);
        leb_u32(2, &mut eb);
        encode_fuel_exports(set_fuel_fn_idx, get_fuel_fn_idx, &mut eb);
        push_section(7, &eb, &mut out);
    }

    Ok(PreparedWasm {
        bytes: Cow::Owned(out),
        fuel_instrumented,
    })
}

pub(super) fn compile_err(err: BinaryReaderError) -> GuestLoadError {
    GuestLoadError::Compile(err.to_string())
}

const fn section_order(id: u8) -> u8 {
    match id {
        0 => 0,
        1 => 1,
        2 => 2,
        3 => 3,
        4 => 4,
        5 => 5,
        13 => 6,
        6 => 7,
        7 => 8,
        8 => 9,
        9 => 10,
        12 => 11,
        10 => 12,
        11 => 13,
        _ => 14,
    }
}

fn rewrite_import_section(
    wasm_bytes: &[u8],
    section_end: usize,
    items: &[(usize, Import<'_>)],
    max_pages: u64,
    max_table_elements: u64,
) -> Result<Vec<u8>, GuestLoadError> {
    let mut body = Vec::new();
    leb_u32(items.len() as u32, &mut body);
    for (idx, &(start, imp)) in items.iter().enumerate() {
        let next_start = items.get(idx + 1).map_or(section_end, |&(s, _)| s);
        match imp.ty {
            TypeRef::Memory(mem) => {
                let clamped = validate_and_clamp_memory(mem, max_pages)?;
                push_name(imp.module, &mut body);
                push_name(imp.name, &mut body);
                body.push(0x02);
                encode_memory_type(&clamped, &mut body);
            }
            TypeRef::Table(tab) => {
                let clamped = validate_and_clamp_table(tab, max_table_elements)?;
                push_name(imp.module, &mut body);
                push_name(imp.name, &mut body);
                body.push(0x01);
                encode_table_type(&clamped, &mut body)?;
            }
            _ => body.extend_from_slice(&wasm_bytes[start..next_start]),
        }
    }
    Ok(body)
}

fn rewrite_memory_section<'a>(
    wasm_bytes: &'a [u8],
    range: core::ops::Range<usize>,
    reader: wasmparser::MemorySectionReader<'_>,
    max_pages: u64,
) -> Result<(Cow<'a, [u8]>, bool), GuestLoadError> {
    let mut needs_rewrite = false;
    let mut mems = Vec::with_capacity(reader.count() as usize);
    for mem in reader {
        let orig = mem.map_err(compile_err)?;
        let clamped = validate_and_clamp_memory(orig, max_pages)?;
        if clamped != orig {
            needs_rewrite = true;
        }
        mems.push(clamped);
    }
    if !needs_rewrite {
        return Ok((Cow::Borrowed(&wasm_bytes[range.start..range.end]), false));
    }
    let mut body = Vec::new();
    leb_u32(mems.len() as u32, &mut body);
    for mem in &mems {
        encode_memory_type(mem, &mut body);
    }
    Ok((Cow::Owned(body), true))
}

fn rewrite_table_section<'a>(
    wasm_bytes: &'a [u8],
    range: core::ops::Range<usize>,
    reader: wasmparser::TableSectionReader<'_>,
    max_table_elements: u64,
) -> Result<(Cow<'a, [u8]>, bool), GuestLoadError> {
    let mut needs_rewrite = false;
    let mut tables = Vec::with_capacity(reader.count() as usize);
    for table in reader {
        let table = table.map_err(compile_err)?;
        let clamped = validate_and_clamp_table(table.ty, max_table_elements)?;
        if clamped != table.ty {
            needs_rewrite = true;
        }
        tables.push((clamped, table.init));
    }
    if !needs_rewrite {
        return Ok((Cow::Borrowed(&wasm_bytes[range.start..range.end]), false));
    }
    let mut body = Vec::new();
    leb_u32(tables.len() as u32, &mut body);
    for (clamped, init) in tables {
        match init {
            TableInit::RefNull => encode_table_type(&clamped, &mut body)?,
            TableInit::Expr(expr) => {
                body.push(0x40);
                body.push(0x00);
                encode_table_type(&clamped, &mut body)?;
                let r = expr.get_binary_reader();
                let start = r.original_position();
                let end = start + r.bytes_remaining();
                body.extend_from_slice(&wasm_bytes[start..end]);
            }
        }
    }
    Ok((Cow::Owned(body), true))
}

fn encode_memory_type(mem: &MemoryType, out: &mut Vec<u8>) {
    let mut flags = 0u8;
    if mem.maximum.is_some() {
        flags |= 0x01;
    }
    if mem.shared {
        flags |= 0x02;
    }
    if mem.memory64 {
        flags |= 0x04;
    }
    if mem.page_size_log2.is_some() {
        flags |= 0x08;
    }
    out.push(flags);
    if mem.memory64 {
        leb_u64(mem.initial, out);
        if let Some(max) = mem.maximum {
            leb_u64(max, out);
        }
    } else {
        leb_u32(mem.initial as u32, out);
        if let Some(max) = mem.maximum {
            leb_u32(max as u32, out);
        }
    }
    if let Some(ps) = mem.page_size_log2 {
        leb_u32(ps, out);
    }
}

fn encode_table_type(tab: &TableType, out: &mut Vec<u8>) -> Result<(), GuestLoadError> {
    encode_ref_type(tab.element_type, out)?;
    let mut flags = 0u8;
    if tab.maximum.is_some() {
        flags |= 0x01;
    }
    if tab.shared {
        flags |= 0x02;
    }
    if tab.table64 {
        flags |= 0x04;
    }
    out.push(flags);
    if tab.table64 {
        leb_u64(tab.initial, out);
        if let Some(max) = tab.maximum {
            leb_u64(max, out);
        }
    } else {
        leb_u32(tab.initial as u32, out);
        if let Some(max) = tab.maximum {
            leb_u32(max as u32, out);
        }
    }
    Ok(())
}

fn encode_ref_type(rt: RefType, out: &mut Vec<u8>) -> Result<(), GuestLoadError> {
    if rt == RefType::FUNCREF {
        out.push(0x70);
        return Ok(());
    }
    if rt == RefType::EXTERNREF {
        out.push(0x6F);
        return Ok(());
    }
    out.push(if rt.is_nullable() { 0x63 } else { 0x64 });
    match rt.heap_type() {
        HeapType::Abstract { shared, ty } => {
            if shared {
                out.push(0x65);
            }
            let code = match ty {
                AbstractHeapType::Func => 0x70,
                AbstractHeapType::Extern => 0x6F,
                AbstractHeapType::Any => 0x6E,
                AbstractHeapType::None => 0x71,
                AbstractHeapType::NoExtern => 0x72,
                AbstractHeapType::NoFunc => 0x73,
                AbstractHeapType::Eq => 0x6D,
                AbstractHeapType::Struct => 0x6B,
                AbstractHeapType::Array => 0x6A,
                AbstractHeapType::I31 => 0x6C,
                AbstractHeapType::Exn => 0x69,
                AbstractHeapType::NoExn => 0x74,
                AbstractHeapType::Cont => 0x68,
                AbstractHeapType::NoCont => 0x75,
            };
            out.push(code);
            Ok(())
        }
        HeapType::Concrete(idx) => {
            let Some(u) = idx.as_module_index() else {
                return Err(GuestLoadError::Compile(
                    "unsupported canonicalized heap type in table".into(),
                ));
            };
            leb_i64(i64::from(u), out);
            Ok(())
        }
    }
}
