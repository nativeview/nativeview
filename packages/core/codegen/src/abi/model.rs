//! Borrowed view-models the ABI templates render: the Core ABI, the runtime ABI, the word tables,
//! and the golden XXH64 vectors. No owned intermediate spec: every name, type, and doc string
//! is a `&'a str` into the `nativeview-abi` descriptors.

use nativeview_abi::schema::{
    AbiAliasDescriptor, AbiConstDescriptor, AbiEnumDescriptor, AbiEnumVariantDescriptor,
    AbiFileDescriptor, AbiMethodDescriptor, AbiVtableDescriptor,
};
use nativeview_hash::{PRIME1, xxh64};

use super::layout::{
    FieldLayout, RecordLayout, VtableHeaderLayout, Width, layout_records, layout_records_on,
    layout_vtable_headers_on,
};
use crate::error::CodegenError;

/// Empty alias slice for Askama templates that need an explicitly typed `&[AbiAliasDescriptor]`.
pub const NO_ALIASES: &[AbiAliasDescriptor] = &[];

/// A 64-bit value with its `(lo, hi)` `u32` halves: Dart / TypeScript spell only the halves, so
/// no integer literal above 2^53 ever reaches a JavaScript number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct U64Split {
    /// Full 64-bit unsigned value.
    pub value: u64,
    /// Low 32 bits (`value as u32`).
    pub lo: u32,
    /// High 32 bits (`(value >> 32) as u32`).
    pub hi: u32,
}

impl U64Split {
    /// Splits `value` into its low and high 32-bit halves.
    pub const fn new(value: u64) -> Self {
        Self {
            value,
            lo: value as u32,
            hi: (value >> 32) as u32,
        }
    }

    /// `0x0123456789ABCDEF`
    pub fn hex(&self) -> HexLiteral {
        HexLiteral {
            value: self.value,
            digits: 16,
        }
    }

    /// `0x89ABCDEF`
    pub fn lo_hex(&self) -> HexLiteral {
        HexLiteral {
            value: u64::from(self.lo),
            digits: 8,
        }
    }

    /// `0x01234567`
    pub fn hi_hex(&self) -> HexLiteral {
        HexLiteral {
            value: u64::from(self.hi),
            digits: 8,
        }
    }
}

/// An upper-case `0x...` literal of fixed width, written straight into the template output.
#[derive(Debug, Clone, Copy)]
pub struct HexLiteral {
    value: u64,
    digits: usize,
}

impl std::fmt::Display for HexLiteral {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "0x{:0width$X}", self.value, width = self.digits)
    }
}

/// The Core ABI (`nv_abi.generated.h`): app-module vtables, values, events, and the word-table
/// view every scene reader indexes.
#[derive(Debug)]
pub struct AbiModel<'a> {
    /// Borrowed Core ABI file descriptor.
    pub core: &'a AbiFileDescriptor,
    /// Deterministic XXH64 Core ABI schema hash split into 32-bit halves.
    pub core_hash: U64Split,
    /// Core records with their 32-bit and 64-bit C layouts.
    pub records: Vec<RecordLayout<'a>>,
    /// Declared Core callback typedef names (`NvHostInvokeFn`, `NvHostChannelPublishFn`, `NvGetInterfaceFn`).
    callbacks: Vec<&'a str>,
    /// Index into `records` of `NvTableView` (the scene readers' table descriptor).
    table_view: usize,
}

impl<'a> AbiModel<'a> {
    /// Validates and lays out `core` across all supported C data models (`P64`, `P32`, `I386`).
    pub fn new(core: &'a AbiFileDescriptor) -> Result<Self, CodegenError> {
        let records = layout_records(&[core])?;
        let _ = layout_vtable_headers_on(&[], &[], &[core], &records)?;
        super::validate::abi(&[core], &records)?;
        let table_view = find_record(&records, "NvTableView")?;
        let callbacks = core.callbacks.iter().map(|c| c.name).collect();
        Ok(Self {
            core,
            core_hash: U64Split::new(nativeview_abi::NV_CORE_ABI_SCHEMA_HASH),
            records,
            callbacks,
            table_view,
        })
    }

    /// Fails when `layer`, whose header includes the Core header, declares one of its records again.
    fn check_not_redeclared(
        &self,
        records: &[RecordLayout<'_>],
        layer: &str,
    ) -> Result<(), CodegenError> {
        match records.iter().find(|r| self.records.iter().any(|b| b.name == r.name)) {
            None => Ok(()),
            Some(r) => Err(CodegenError::validation(format!(
                "{layer} redeclares `{}`, which `nv_abi.generated.h` already declares",
                r.name
            ))),
        }
    }

    /// Returns the validated layout of `NvTableView`.
    pub fn table_view(&self) -> &RecordLayout<'a> {
        &self.records[self.table_view]
    }

    /// Iterates over all Core ABI constants in declaration order.
    pub fn consts(&self) -> impl Iterator<Item = &'a AbiConstDescriptor> + use<'a> {
        self.core.consts.iter()
    }

    /// Iterates over all Core ABI enums in declaration order.
    pub fn enums(&self) -> impl Iterator<Item = &'a AbiEnumDescriptor> + use<'a> {
        self.core.enums.iter()
    }

    /// Returns all Core ABI typedef aliases.
    pub fn all_aliases(&self) -> &'a [AbiAliasDescriptor] {
        self.core.aliases
    }

    /// Returns all Core ABI callback typedef names.
    pub fn all_callbacks(&self) -> &[&'a str] {
        &self.callbacks
    }

    /// Modular `nv_get_interface` vtables (`NvSurfaceApi..NvHostApi`).
    pub fn modules(&self) -> impl Iterator<Item = &'a AbiVtableDescriptor> + use<'a> {
        interfaces(self.core.vtables)
    }
}

/// Standalone capability-module C ABI descriptor (`nv_<stem>_abi.generated.h`), validated with
/// the same cross-data-model layout engine as [`AbiModel`] and [`RuntimeAbiModel`] on top of the
/// Core header it includes, whose types it may use but not redeclare.
#[derive(Debug)]
pub struct ModuleAbiModel<'a> {
    /// Borrowed module ABI file descriptor.
    pub file: &'a AbiFileDescriptor,
    /// Validated C record layouts for the module.
    pub records: Vec<RecordLayout<'a>>,
}

impl<'a> ModuleAbiModel<'a> {
    /// Validates and lays out a standalone module ABI descriptor `file` on top of `base`.
    pub fn new(file: &'a AbiFileDescriptor, base: &AbiModel<'a>) -> Result<Self, CodegenError> {
        let records = layout_records_on(&base.records, &[base.core], &[file])?;
        let _ = layout_vtable_headers_on(&base.records, &[base.core], &[file], &records)?;
        super::validate::abi_on(&[base.core], &base.records, &[file], &records)?;
        base.check_not_redeclared(&records, "a module ABI")?;
        Ok(Self { file, records })
    }

    /// Iterates over all constants declared in this module ABI.
    pub fn consts(&self) -> impl Iterator<Item = &'a AbiConstDescriptor> + use<'a> {
        self.file.consts.iter()
    }

    /// Iterates over all enums declared in this module ABI.
    pub fn enums(&self) -> impl Iterator<Item = &'a AbiEnumDescriptor> + use<'a> {
        self.file.enums.iter()
    }

    /// Returns all typedef aliases declared in this module ABI.
    pub fn all_aliases(&self) -> &'a [AbiAliasDescriptor] {
        self.file.aliases
    }
}

/// The embedding-host runtime ABI (`nv_runtime_abi.generated.h`), rendered on top of the Core
/// header it includes: its records must not redeclare any record of `base`.
#[derive(Debug)]
pub struct RuntimeAbiModel<'a> {
    /// Borrowed runtime ABI file descriptor.
    pub file: &'a AbiFileDescriptor,
    /// Deterministic XXH64 runtime ABI schema hash split into 32-bit halves.
    pub hash: U64Split,
    /// Validated C record layouts for the runtime ABI.
    pub records: Vec<RecordLayout<'a>>,
    /// Combined Core + Runtime aliases for C & Dart type resolution.
    all_aliases: Vec<AbiAliasDescriptor>,
    /// Combined Core + Runtime callback names for Dart `NativeFunction` spelling.
    all_callbacks: Vec<&'a str>,
    /// Validated target-independent / cross-model layouts of runtime vtable header fields.
    vtable_headers: Vec<VtableHeaderLayout<'a>>,
    /// Index into `file.vtables` of `NvRuntimeApi`.
    vtable: usize,
    /// Index into `records` of `NvSceneView` (the scene every host reads).
    scene_view: usize,
    scene_fact: usize,
}

impl<'a> RuntimeAbiModel<'a> {
    /// Validates `file` (every record, alias, callback, and vtable slot) on top of `base`, whose
    /// records/aliases/callbacks the runtime ABI may reference.
    pub fn new(file: &'a AbiFileDescriptor, base: &AbiModel<'a>) -> Result<Self, CodegenError> {
        let records = layout_records_on(&base.records, &[base.core], &[file])?;
        let vtable_headers = layout_vtable_headers_on(&base.records, &[base.core], &[file], &records)?;
        super::validate::abi_on(&[base.core], &base.records, &[file], &records)?;
        base.check_not_redeclared(&records, "the runtime ABI")?;
        let vtable = file
            .vtables
            .iter()
            .position(|v| v.name == "NvRuntimeApi")
            .ok_or_else(|| {
                CodegenError::validation("the runtime ABI declares no `NvRuntimeApi` vtable")
            })?;
        let scene_view = find_record(&records, "NvSceneView")?;
        let scene_fact = find_record(&records, "NvSceneFact")?;
        let mut all_aliases = Vec::with_capacity(base.core.aliases.len() + file.aliases.len());
        all_aliases.extend_from_slice(base.core.aliases);
        all_aliases.extend_from_slice(file.aliases);
        let all_callbacks = base
            .core
            .callbacks
            .iter()
            .chain(file.callbacks)
            .map(|c| c.name)
            .collect();
        Ok(Self {
            file,
            hash: U64Split::new(nativeview_abi::NV_RUNTIME_SCHEMA_HASH),
            records,
            all_aliases,
            all_callbacks,
            vtable_headers,
            vtable,
            scene_view,
            scene_fact,
        })
    }

    /// Returns the validated layout of `NvSceneView`.
    pub fn scene_view(&self) -> &RecordLayout<'a> {
        &self.records[self.scene_view]
    }

    /// Returns the validated layout of `NvSceneFact`.
    pub fn scene_fact(&self) -> &RecordLayout<'a> {
        &self.records[self.scene_fact]
    }

    /// Returns the `NvRuntimeApi` vtable descriptor.
    pub fn vtable(&self) -> &'a AbiVtableDescriptor {
        &self.file.vtables[self.vtable]
    }

    /// Returns the validated leading header fields of `NvRuntimeApi`.
    pub fn vtable_header_fields(&self) -> &[FieldLayout<'a>] {
        &self.vtable_headers[self.vtable].header_fields
    }

    /// Returns the byte offset of the first function-pointer slot in `NvRuntimeApi`.
    pub fn vtable_slots_offset(&self) -> &Width {
        &self.vtable_headers[self.vtable].slots_offset
    }

    /// Returns all method slots declared on `NvRuntimeApi`.
    pub fn slots(&self) -> &'a [AbiMethodDescriptor] {
        self.vtable().methods
    }

    /// App `nv_get_interface` vtables the runtime resolves (`NvTickHooksApi`).
    pub fn interfaces(&self) -> impl Iterator<Item = &'a AbiVtableDescriptor> + use<'a> {
        interfaces(self.file.vtables)
    }

    /// Returns all non-optional method slots declared on `NvRuntimeApi`.
    pub fn required_slots(&self) -> Vec<&'a AbiMethodDescriptor> {
        self.slots().iter().filter(|m| !m.optional).collect()
    }

    /// Returns the merged Core + Runtime typedef aliases.
    pub fn all_aliases(&self) -> &[AbiAliasDescriptor] {
        &self.all_aliases
    }

    /// Returns the merged Core + Runtime callback typedef names.
    pub fn all_callbacks(&self) -> &[&'a str] {
        &self.all_callbacks
    }
}

/// The `nv_get_interface` vtables of `vtables` (those declaring an interface ID).
fn interfaces(vtables: &[AbiVtableDescriptor]) -> impl Iterator<Item = &AbiVtableDescriptor> {
    vtables.iter().filter(|v| v.interface_id.is_some())
}

/// Module name of a modular vtable (`module_name`, falling back to `name`).
pub fn module_name(v: &AbiVtableDescriptor) -> &str {
    v.module_name.unwrap_or(v.name)
}

/// Interface ID integer of a modular vtable.
pub fn interface_id(v: &AbiVtableDescriptor) -> u32 {
    v.interface_id.map_or(0, |id| id.raw())
}

/// C constant prefix of an enum's variants (`c_prefix`, else `SCREAMING_NAME_`).
pub fn c_enum_prefix(e: &AbiEnumDescriptor) -> String {
    e.c_prefix.map_or_else(
        || format!("{}_", super::spell::screaming(e.name)),
        str::to_owned,
    )
}

/// `true` for the variant Dart's `fromCode` maps every unknown code to.
pub fn is_dart_fallback(e: &AbiEnumDescriptor, v: &AbiEnumVariantDescriptor) -> bool {
    e.dart_fallback == Some(v.name)
}

/// C constant name of variant `v` of `e` (`NV_TRACKPAD_PHASE_BEGAN`).
pub fn c_enum_const(e: &AbiEnumDescriptor, v: &AbiEnumVariantDescriptor) -> String {
    format!("{}{}", c_enum_prefix(e), super::spell::screaming(v.name))
}

/// Whether any variant of `e` is negative (its constants need a signed type).
pub fn enum_is_signed(e: &AbiEnumDescriptor) -> bool {
    e.variants.iter().any(|v| v.value < 0)
}

/// [`c_enum_prefix`] without the `NV_` namespace (`NV_VAL_` -> `VAL_`).
pub fn bare_enum_prefix(e: &AbiEnumDescriptor) -> String {
    let prefix = c_enum_prefix(e);
    prefix.strip_prefix("NV_").unwrap_or(&prefix).to_owned()
}

/// One golden XXH64 vector: every host suite hashes `bytes` with `seed` and expects `expected`.
#[derive(Debug, Clone)]
pub struct HashVector {
    /// Short identifier for this test vector (e.g. `"utf8"`, `"cyan1024"`).
    pub label: &'static str,
    /// Raw input bytes to hash.
    pub bytes: Vec<u8>,
    /// Lowercase hex of `bytes`, computed once (hosts decode it; no language needs a large array
    /// literal).
    pub hex: String,
    /// 64-bit seed split into 32-bit halves.
    pub seed: U64Split,
    /// Expected 64-bit XXH64 digest split into 32-bit halves.
    pub expected: U64Split,
}

fn lower_hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(2 * bytes.len());
    for &b in bytes {
        out.push(char::from(DIGITS[usize::from(b >> 4)]));
        out.push(char::from(DIGITS[usize::from(b & 0xF)]));
    }
    out
}

/// Longest vector input in bytes (C suites size their scratch buffers with it).
pub fn max_len(vectors: &[HashVector]) -> usize {
    vectors.iter().map(|v| v.bytes.len()).max().unwrap_or(0)
}

/// `NvWireFrame` v2 trailer seed (`"NV_WIRE2"`).
const WIRE_SEED: u64 = 0x4E56_4557_4952_4532;
/// `PRIME32_1`, as a 64-bit seed.
const PRIME32_SEED: u64 = 0x9E37_79B1;

/// The golden vectors: every tail length branch, multi-stripe input, non-ASCII UTF-8, the
/// official Cyan4973 sanity buffer, and seeds with the high bit set.
pub fn hash_vectors() -> Vec<HashVector> {
    let seq = |n: usize| (0..n).map(|i| (i * 31 + 7) as u8).collect::<Vec<u8>>();
    let cyan = |n: usize| {
        let mut state: u64 = PRIME32_SEED;
        (0..n)
            .map(|_| {
                let b = (state >> 56) as u8;
                state = state.wrapping_mul(PRIME1);
                b
            })
            .collect::<Vec<u8>>()
    };
    let text = |s: &str| s.as_bytes().to_vec();
    let vectors: [(&'static str, Vec<u8>, u64); 19] = [
        ("empty", Vec::new(), 0),
        ("a", text("a"), 0),
        ("abc", text("abc"), 0),
        ("nv.visual", text("nv.visual"), 0),
        ("high_bits", vec![0x00, 0x01, 0x7F, 0x80, 0xFF], 0),
        ("utf8", text("héllo wörld — 日本語 🚀"), 0),
        ("seq101", seq(101), 0),
        ("seq101_wire", seq(101), WIRE_SEED),
        ("seq37_prime1", seq(37), PRIME1),
        ("seq1024", seq(1024), 0),
        ("cyan1", cyan(1), 0),
        ("cyan4", cyan(4), 0),
        ("cyan14", cyan(14), 0),
        ("cyan222", cyan(222), 0),
        ("cyan1024", cyan(1024), 0),
        ("cyan1_p32", cyan(1), PRIME32_SEED),
        ("cyan222_p32", cyan(222), PRIME32_SEED),
        ("cyan32_p1", cyan(32), PRIME1),
        ("cyan1024_p1", cyan(1024), PRIME1),
    ];
    vectors
        .into_iter()
        .map(|(label, bytes, seed)| HashVector {
            label,
            hex: lower_hex(&bytes),
            expected: U64Split::new(xxh64(&bytes, seed)),
            seed: U64Split::new(seed),
            bytes,
        })
        .collect()
}

/// Index of the record called `name` (a codegen error when the ABI does not declare it).
fn find_record(records: &[RecordLayout<'_>], name: &str) -> Result<usize, CodegenError> {
    records
        .iter()
        .position(|r| r.name == name)
        .ok_or_else(|| CodegenError::validation(format!("the ABI declares no record `{name}`")))
}
