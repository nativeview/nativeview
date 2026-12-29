//! Regression tests for `wasm-split` `DataSection` partitioning soundness:
//! - LLVM Loop Strength Reduction (LSR) out-of-object addends (`sym + len + field_off`) after
//!   `wasm-bindgen` shifts `CodeSection` byte offsets.
//! - Joint fixed-point soundness closure pinning `reloc.DATA` targets of any `DataObject` kept
//!   in Primary.
//! - Safe disablement when `reloc.CODE` is absent.

use std::borrow::Cow;
use std::fs;
use std::process::Command;

use nativeview_web_pack::wasm_split::{SplitResult, attach_code_refs, split_wasm_module};
use wasm_encoder::{
    CodeSection, ConstExpr, CustomSection, DataSection, ElementSection, Elements, ExportKind, ExportSection, Function,
    FunctionSection, Instruction, MemArg, MemorySection, MemoryType, Module, RefType, TableSection, TableType, TypeSection, ValType,
};
use wasmparser::{Parser, Payload, Validator, WasmFeatures};

fn push_uleb(buf: &mut Vec<u8>, mut val: u64) {
    loop {
        let mut byte = (val & 0x7f) as u8;
        val >>= 7;
        if val != 0 {
            byte |= 0x80;
        }
        buf.push(byte);
        if val == 0 {
            break;
        }
    }
}

fn push_sleb(buf: &mut Vec<u8>, mut val: i64) {
    loop {
        let byte = (val & 0x7f) as u8;
        val >>= 7;
        let done = (val == 0 && (byte & 0x40) == 0) || (val == -1 && (byte & 0x40) != 0);
        if done {
            buf.push(byte);
            break;
        }
        buf.push(byte | 0x80);
    }
}

fn run_node_json(script: &str) -> serde_json::Value {
    let out = Command::new("node")
        .args(["--input-type=module", "-e", script])
        .output()
        .expect("node must be available on PATH");
    assert!(
        out.status.success(),
        "node exited with {}: stderr={}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).expect("valid JSON from node")
}

/// Builds a WASM module mirroring LLVM LSR negative-induction-variable codegen:
/// - `table_obj` at `[64..80)` (16 bytes): contains a 4-byte `reloc.DATA` pointer at offset 0 -> `128` (`cyan_obj`)
/// - `other_obj` at `[80..96)` (16 bytes): adjacent object right after `table_obj`
/// - `cyan_obj` at `[128..132)` (4 bytes): `"cyan"`
/// - `beta_only` at `[132..148)` (16 bytes): `"BETA_ONLY_RODATA"` (referenced only by `__nv_split_beta`)
/// - `main()`: returns 1 (does not touch any of the above)
/// - `__nv_split_alpha()`: loads pointer from `table_obj[0]` using LSR negative induction (`i32.const 88 + i32.const -24`,
///   where `88 = table_obj.start + 24`, landing INSIDE `other_obj`!), then reads 4-byte little-endian `"cyan"` at that pointer.
/// - `__nv_split_beta()`: reads `"cyan"` at `128` directly + reads `beta_only[0]` at `132`.
fn build_lsr_regression_wasm(include_reloc_code: bool, include_lsr_reloc_entry: bool) -> Vec<u8> {
    let mut m = Module::new();

    let mut types = TypeSection::new();
    types.ty().function([], [ValType::I32]);
    m.section(&types);

    let mut funcs = FunctionSection::new();
    for _ in 0..3 {
        funcs.function(0);
    }
    m.section(&funcs);

    let mut mems = MemorySection::new();
    mems.memory(MemoryType {
        minimum: 1,
        maximum: Some(2),
        memory64: false,
        shared: false,
        page_size_log2: None,
    });
    m.section(&mems);

    let mut exports = ExportSection::new();
    exports.export("main", ExportKind::Func, 0);
    exports.export("__nv_split_alpha", ExportKind::Func, 1);
    exports.export("__nv_split_beta", ExportKind::Func, 2);
    m.section(&exports);

    let mem_i32 = MemArg {
        offset: 0,
        align: 2,
        memory_index: 0,
    };
    let mem_u8 = MemArg {
        offset: 0,
        align: 0,
        memory_index: 0,
    };

    let mut code = CodeSection::new();
    // 0: main() -> 1
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::I32Const(1));
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    // 1: __nv_split_alpha() -> loads ptr = *(88 + -24) = *64 (= 128), returns *(i32*)ptr ("cyan")
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::I32Const(88)); // sym=table_obj(64) + addend=24 (lands inside other_obj!)
        f.instruction(&Instruction::I32Const(-24));
        f.instruction(&Instruction::I32Add);
        f.instruction(&Instruction::I32Load(mem_i32));
        f.instruction(&Instruction::I32Load(mem_i32));
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    // 2: __nv_split_beta() -> loads *(i32*)128 ("cyan") + *(u8*)132 ('B')
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::I32Const(128));
        f.instruction(&Instruction::I32Load(mem_i32));
        f.instruction(&Instruction::I32Const(132));
        f.instruction(&Instruction::I32Load8U(mem_u8));
        f.instruction(&Instruction::I32Add);
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    m.section(&code);

    // Build single active data segment at addr 64, length 84 ([64..148)):
    //   [64..80)   table_obj: [u32::to_le_bytes(128), 0..0]
    //   [80..96)   other_obj: b"OTHER_OBJECT_PAD"
    //   [96..128)  gap (zeros)
    //   [128..132) cyan_obj:  b"cyan"
    //   [132..148) beta_only: b"BETA_ONLY_RODATA"
    let mut seg = [0u8; 84];
    seg[0..4].copy_from_slice(&128u32.to_le_bytes());
    seg[16..32].copy_from_slice(b"OTHER_OBJECT_PAD");
    seg[64..68].copy_from_slice(b"cyan");
    seg[68..84].copy_from_slice(b"BETA_ONLY_RODATA");

    let mut datas = DataSection::new();
    datas.active(0, &ConstExpr::i32_const(64), seg.iter().copied());
    m.section(&datas);

    // `linking` v2 with 4 SYMTAB_DATA symbols:
    //   sym 0: table_obj [64..80)
    //   sym 1: other_obj [80..96)
    //   sym 2: cyan_obj  [128..132)
    //   sym 3: beta_only [132..148)
    let mut symtab = Vec::new();
    push_uleb(&mut symtab, 4);
    for (name, off, sz) in [
        (b"table_obj".as_slice(), 0u64, 16u64),
        (b"other_obj".as_slice(), 16u64, 16u64),
        (b"cyan_obj".as_slice(), 64u64, 4u64),
        (b"beta_only".as_slice(), 68u64, 16u64),
    ] {
        symtab.push(1); // SYMTAB_DATA
        push_uleb(&mut symtab, 0);
        push_uleb(&mut symtab, name.len() as u64);
        symtab.extend_from_slice(name);
        push_uleb(&mut symtab, 0); // seg_idx
        push_uleb(&mut symtab, off);
        push_uleb(&mut symtab, sz);
    }
    let mut linking = Vec::new();
    push_uleb(&mut linking, 2);
    linking.push(8); // WASM_SYMBOL_TABLE
    push_uleb(&mut linking, symtab.len() as u64);
    linking.extend_from_slice(&symtab);
    m.section(&CustomSection {
        name: Cow::Borrowed("linking"),
        data: Cow::Borrowed(&linking),
    });

    // Find DataSection payload offset for `reloc.DATA`.
    let pre = m.clone().finish();
    let mut data_off = None;
    for payload in Parser::new(0).parse_all(&pre) {
        if let Payload::DataSection(reader) = payload.expect("parse") {
            let sec_start = reader.range().start;
            let base_ptr = pre.as_ptr() as usize;
            for d in reader {
                let d = d.expect("data");
                data_off = Some((d.data.as_ptr() as usize - base_ptr) - sec_start);
            }
        }
    }
    let data_off = data_off.expect("data payload offset");

    // `reloc.DATA`: at table_obj[0] (`data_off`), R_WASM_MEMORY_ADDR_I32 (5) -> sym 2 (`cyan_obj`, addend 0).
    let mut reloc_data = Vec::new();
    push_uleb(&mut reloc_data, 11);
    push_uleb(&mut reloc_data, 1);
    reloc_data.push(5); // R_WASM_MEMORY_ADDR_I32
    push_uleb(&mut reloc_data, data_off as u64);
    push_uleb(&mut reloc_data, 2); // sym_idx = cyan_obj
    push_sleb(&mut reloc_data, 0); // addend = 0
    m.section(&CustomSection {
        name: Cow::Borrowed("reloc.DATA"),
        data: Cow::Borrowed(&reloc_data),
    });

    if include_reloc_code {
        let mut reloc_code = Vec::new();
        push_uleb(&mut reloc_code, 10);
        let count = if include_lsr_reloc_entry { 3 } else { 2 };
        push_uleb(&mut reloc_code, count);
        // Intentionally shifted offset (1) simulating `wasm-bindgen` re-encoding `CodeSection` so
        // `try_apply_exact_reloc_code` falls back to scanning instructions with `reloc_addr_to_objs`.
        let bogus_off = 1u64;
        if include_lsr_reloc_entry {
            // R_WASM_MEMORY_ADDR_SLEB (4) -> sym 0 (`table_obj`), addend = +24 => resolved addr 88!
            reloc_code.push(4);
            push_uleb(&mut reloc_code, bogus_off);
            push_uleb(&mut reloc_code, 0);
            push_sleb(&mut reloc_code, 24);
        }
        // beta's refs to cyan_obj (sym 2, addend 0) and beta_only (sym 3, addend 0)
        reloc_code.push(4);
        push_uleb(&mut reloc_code, bogus_off);
        push_uleb(&mut reloc_code, 2);
        push_sleb(&mut reloc_code, 0);
        reloc_code.push(4);
        push_uleb(&mut reloc_code, bogus_off);
        push_uleb(&mut reloc_code, 3);
        push_sleb(&mut reloc_code, 0);

        m.section(&CustomSection {
            name: Cow::Borrowed("reloc.CODE"),
            data: Cow::Borrowed(&reloc_code),
        });
    }

    let bytes = m.finish();
    Validator::new_with_features(WasmFeatures::default())
        .validate_all(&bytes)
        .expect("synthetic LSR WASM validates");
    bytes
}

#[test]
fn data_section_partitioning_handles_lsr_out_of_object_addend_after_code_offset_shift() {
    // Reproduces the exact LLVM LSR bug where `alpha` accesses `table_obj` via `table_obj + 24`
    // (landing inside `other_obj`), `table_obj` points to `cyan_obj` via `reloc.DATA`, and `beta`
    // directly references `cyan_obj` + `beta_only`, AFTER `wasm-bindgen` shifted `CodeSection`.
    let input = build_lsr_regression_wasm(true, true);
    let SplitResult::Split(out) = split_wasm_module(&input).expect("split LSR wasm") else {
        panic!("expected Split");
    };

    // `cyan` MUST move into `shared.wasm` (shared between alpha via table_obj and beta directly,
    // unreachable from Primary), NOT into Primary or exclusively into beta!
    let shared = out
        .shared
        .as_ref()
        .expect("shared 'cyan' referenced via LSR out-of-object addend must move to shared.wasm");
    assert!(
        !out.primary.windows(4).any(|w| w == b"cyan"),
        "shared 'cyan' must be stripped from Primary into shared.wasm"
    );
    assert!(
        shared.wasm.windows(4).any(|w| w == b"cyan"),
        "shared 'cyan' must be present in shared.wasm"
    );
    assert!(out.chunks["alpha"].depends_on_shared);
    assert!(out.chunks["beta"].depends_on_shared);
    // `table_obj` is exclusive to alpha; `beta_only` is exclusive to beta!
    assert_eq!(out.chunks["beta"].exclusive_data_bytes, 16);
    assert!(
        !out.primary
            .windows(16)
            .any(|w| w == b"BETA_ONLY_RODATA"),
        "beta-exclusive rodata must be carved out of Primary"
    );

    // Live Node.js check: loading `shared.wasm` + `chunk_alpha` (BEFORE `chunk_beta` loads!) must
    // read exact `"cyan"` bytes (`0x6e617963`) with zero null bytes!
    let tmp = tempfile::tempdir().expect("tempdir");
    let p_path = tmp.path().join("primary.wasm");
    let s_path = tmp.path().join("shared.wasm");
    let a_path = tmp.path().join("chunk_alpha.wasm");
    let b_path = tmp.path().join("chunk_beta.wasm");
    fs::write(&p_path, &out.primary).expect("write primary");
    fs::write(&s_path, &shared.wasm).expect("write shared");
    fs::write(&a_path, &out.chunks["alpha"].wasm).expect("write alpha");
    fs::write(&b_path, &out.chunks["beta"].wasm).expect("write beta");

    let script = format!(
        r#"
import fs from "node:fs";
const {{ instance: p }} = await WebAssembly.instantiate(fs.readFileSync({p:?}), {{}});
const {{ instance: s }} = await WebAssembly.instantiate(fs.readFileSync({s:?}), {{ __nv_split_env: p.exports }});
await WebAssembly.instantiate(fs.readFileSync({a:?}), {{ __nv_split_env: p.exports, __nv_split_shared: s.exports }});
const alphaCyan = p.exports.__nv_split_alpha() >>> 0;
await WebAssembly.instantiate(fs.readFileSync({b:?}), {{ __nv_split_env: p.exports, __nv_split_shared: s.exports }});
const betaRes = p.exports.__nv_split_beta() >>> 0;
console.log(JSON.stringify({{ alphaCyan, betaRes }}));
"#,
        p = p_path.to_string_lossy(),
        s = s_path.to_string_lossy(),
        a = a_path.to_string_lossy(),
        b = b_path.to_string_lossy(),
    );
    let expected_cyan = u32::from_le_bytes(*b"cyan");
    let val = run_node_json(&script);
    assert_eq!(val["alphaCyan"], u64::from(expected_cyan));
    assert_eq!(val["betaRes"], u64::from(expected_cyan + u32::from(b'B')));
}

#[test]
fn data_section_partitioning_pins_refs_of_unreached_primary_data_objects() {
    // Even when `table_obj` has NO `reloc.CODE` entry (so it appears unreached and stays in
    // Primary), the joint fixed-point closure MUST pin its outgoing `reloc.DATA` target
    // (`cyan_obj`) in Primary so `chunk_beta` cannot carve `cyan_obj` out!
    let input = build_lsr_regression_wasm(true, false);
    let SplitResult::Split(out) = split_wasm_module(&input).expect("split unreached wasm") else {
        panic!("expected Split");
    };

    assert!(
        out.primary.windows(4).any(|w| w == b"cyan"),
        "target of unreached DataObject kept in Primary must remain in Primary"
    );
    assert_eq!(out.chunks["beta"].exclusive_data_bytes, 16);
}

#[test]
fn data_section_partitioning_disabled_without_reloc_code() {
    // Without `reloc.CODE`, LLVM LSR out-of-object addends are unknown, so DataSection
    // partitioning must stay safely disabled (0 exclusive_data_bytes).
    let input = build_lsr_regression_wasm(false, false);
    let SplitResult::Split(out) = split_wasm_module(&input).expect("split no-reloc-code wasm")
    else {
        panic!("expected Split");
    };

    assert_eq!(out.chunks["alpha"].exclusive_data_bytes, 0);
    assert_eq!(out.chunks["beta"].exclusive_data_bytes, 0);
    assert!(out.primary.windows(4).any(|w| w == b"cyan"));
    assert!(out.primary.windows(16).any(|w| w == b"BETA_ONLY_RODATA"));
}

/// `main` returns the plain number `2`; `__nv_split_alpha` returns the table slot `2` of `helper`,
/// which nothing else names. `shift` puts a function in front, as `wasm-bindgen` moves code, and
/// `reloc.CODE` always holds the offsets of the unshifted module.
fn build_slot_lookalike_wasm(shift: bool, changed_main: bool) -> Vec<u8> {
    let mut m = Module::new();
    let mut types = TypeSection::new();
    types.ty().function([], [ValType::I32]);
    m.section(&types);
    let first = u32::from(shift);
    let mut funcs = FunctionSection::new();
    for _ in 0..3 + first {
        funcs.function(0);
    }
    m.section(&funcs);
    let mut tables = TableSection::new();
    tables.table(TableType { element_type: RefType::FUNCREF, minimum: 3, maximum: None, table64: false, shared: false });
    m.section(&tables);
    let mut exports = ExportSection::new();
    exports.export("main", ExportKind::Func, first);
    exports.export("__nv_split_alpha", ExportKind::Func, first + 1);
    exports.export("__indirect_function_table", ExportKind::Table, 0);
    m.section(&exports);
    let mut elements = ElementSection::new();
    elements.active(Some(0), &ConstExpr::i32_const(2), Elements::Functions(Cow::Owned(vec![first + 2])));
    m.section(&elements);

    let body = |ops: &[Instruction<'_>]| {
        let mut f = Function::new([]);
        for op in ops {
            f.instruction(op);
        }
        f.instruction(&Instruction::End);
        f
    };
    let mut code = CodeSection::new();
    if shift {
        code.function(&body(&[Instruction::I32Const(900)]));
    }
    if changed_main {
        code.function(&body(&[Instruction::I32Const(2), Instruction::Drop, Instruction::I32Const(5)]));
    } else {
        code.function(&body(&[Instruction::I32Const(2)]));
    }
    code.function(&body(&[Instruction::I32Const(40), Instruction::Drop, Instruction::I32Const(2)]));
    code.function(&body(&[Instruction::I32Const(0x4e56)]));
    m.section(&code);

    // Payload: count, then per body its size, `0` locals and the operators. The marked operand is
    // the `2` of alpha: count 1 + main 5 + size 1 + locals 1 + `i32.const 40` 2 + drop 1 + opcode 1.
    let mut reloc = Vec::new();
    push_uleb(&mut reloc, 5);
    push_uleb(&mut reloc, 1);
    reloc.push(1); // R_WASM_TABLE_INDEX_SLEB
    push_uleb(&mut reloc, 12);
    push_uleb(&mut reloc, 0);
    m.section(&CustomSection { name: Cow::Borrowed("reloc.CODE"), data: Cow::Borrowed(&reloc) });
    m.finish()
}

/// `i32.const 0x4e56`, the body of `helper`.
const HELPER_BODY: [u8; 4] = [0x41, 0xd6, 0x9c, 0x01];

fn helper_is_in_primary(module: &[u8]) -> bool {
    let out = match split_wasm_module(module).expect("split") {
        SplitResult::Split(out) => Some(out),
        SplitResult::Unsplit => None,
    }
    .expect("expected Split");
    let holds = |wasm: &[u8]| wasm.windows(4).any(|w| w == HELPER_BODY);
    let in_primary = holds(&out.primary);
    assert_ne!(in_primary, holds(&out.chunks["alpha"].wasm), "exactly one module holds the helper");
    assert!(!out.primary.windows(12).any(|w| w == b"nv.code_refs"), "the marks are not shipped");
    in_primary
}

#[test]
fn a_number_that_equals_a_table_slot_keeps_no_function_in_primary() {
    let linked = build_slot_lookalike_wasm(false, false);
    assert!(!helper_is_in_primary(&linked), "the linker's own offsets are exact");
    let bound = build_slot_lookalike_wasm(true, false);
    assert!(helper_is_in_primary(&bound), "without the marks the `2` in main counts as the slot");
    assert!(!helper_is_in_primary(&attach_code_refs(&linked, bound).expect("attach")));
}

#[test]
fn a_function_changed_after_linking_falls_back_to_every_possible_reference() {
    let linked = build_slot_lookalike_wasm(false, false);
    let bound = attach_code_refs(&linked, build_slot_lookalike_wasm(true, true)).expect("attach");
    assert!(helper_is_in_primary(&bound));
}

#[test]
fn a_module_linked_without_relocations_stays_as_it_is() {
    let linked = build_lsr_regression_wasm(false, false);
    assert_eq!(attach_code_refs(&linked, linked.clone()).expect("attach"), linked);
}

#[test]
fn saved_marks_place_data_like_the_scan_does() {
    let linked = build_lsr_regression_wasm(false, false);
    let bound = attach_code_refs(&linked, build_lsr_regression_wasm(true, true)).expect("attach");
    let SplitResult::Split(out) = split_wasm_module(&bound).expect("split") else {
        panic!("expected Split");
    };
    assert!(out.shared.expect("shared").wasm.windows(4).any(|w| w == b"cyan"));
}

#[test]
fn incremental_data_edits_only_reencode_the_owning_module() {
    use nativeview_web_pack::wasm_split::{SplitOptions, split_wasm_module_incremental};

    let cache = tempfile::tempdir().expect("cache");
    let mut input = build_lsr_regression_wasm(true, true);
    let split = |bytes: &[u8]| {
        let (actual, delta) =
            split_wasm_module_incremental(bytes, &SplitOptions::default(), cache.path())
                .expect("incremental split");
        assert_eq!(actual, split_wasm_module(bytes).expect("cold split"));
        delta
    };
    assert_eq!(split(&input).emitted.len(), 4);
    assert!(split(&input).emitted.is_empty());
    // The fallback scan tracks both the relocated symbol and the object containing
    // the shifted immediate 88. Alpha owns both [64,80) and [80,96). Only the gap
    // [96,128) is unclaimed and remains in Primary.
    let marker = b"OTHER_OBJECT_PAD";
    let other = input
        .windows(marker.len())
        .position(|w| w == marker)
        .expect("other_obj at address 80");
    for (address, owner) in [
        (132, "chunk_beta.wasm"),
        (128, "shared.wasm"),
        (80, "chunk_alpha.wasm"),
        (96, "primary.wasm"),
    ] {
        let pos = other + (address - 80);
        input[pos] ^= 1;
        let delta = split(&input);
        assert_eq!(delta.emitted, [owner.to_owned()].into());
        assert_eq!(delta.reused.len(), 3);
    }
}
