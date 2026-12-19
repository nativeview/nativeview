//! Single-source-of-truth `const` ABI metadata descriptors and colocated schema traits
//! (`NvSchema`, `NvStructSchema`, `NvUnionSchema`, `NvEnumSchema`, `NvAliasSchema`,
//! `NvVtableSchema`) populated directly by `#[derive(NvAbi)]` and `abi_{consts,aliases,callbacks}!`
//! on the real compiled `#[repr(C)]` / `#[repr(transparent)]` types in `nativeview-abi`.
//!
//! All descriptors are `const` / dead-code-eliminated in runtime binaries (`wasm32`, native apps)
//! and consumed directly by `nativeview-codegen` to emit all checked-in C11/C++20, Swift, Dart, Java,
//! and TypeScript ABI bindings with zero duplicated spec files.

use crate::display_cutout::{DisplayCutoutEdge, DisplayCutoutKind, NvDisplayCutoutRect};
use crate::event::{
    DragDropEvent, InteractionEvent, LayoutEvent, NvEvent, NvEventBatch, RawEventBytes,
    ScrollEvent, DRAG_ABI_CONSTS, EVENT_ABI_CONSTS, EVENT_FLAG_ABI_CONSTS, POINTER_ABI_CONSTS,
    SCROLL_SNAP_ABI_CONSTS,
    NvPointerExt, NvPointerSample,
    EVENT_TABLE_ABI_CONSTS, GESTURE_ABI_CONSTS, GestureEventKind, NvGesturePhase, NvGestureTouch,
    NvGestureTouchPhase, NvPanExt, NvTrackpadPhase,
};
use crate::external_frame::{
    ExternalTextureId, FrameBackingKind, FrameColorRange, FrameColorSpace, FramePixelFormat,
    FrameTransfer, NvFramePlane, NvMappedPlane, NvVideoFrame, EXTERNAL_FRAME_ABI_CALLBACKS,
    EXTERNAL_FRAME_ABI_CONSTS,
};
use crate::ffi::{
    NvBufferSlice, NvComponentApi, NvDevApi, NvFrameApi, NvGestureDisposition, NvIntrinsicSize,
    NvLayoutApi, NvPointerApi, NvPointerCaptureRequest, NvSizeConstraints, NvSurfaceApi, FFI_ABI_ALIASES, FFI_ABI_CALLBACKS,
    FFI_ABI_CONSTS,
};
use crate::host::{
    HostRequestId, HostServiceId, NvHostApi, NvHostCallbacks, NvHostStatus, NvOwnedBuf,
    HOST_ABI_CALLBACKS, HOST_ABI_CONSTS, OWNED_BUF_ABI_CALLBACKS,
};
use crate::id::{
    ArenaOffset, ByteLen, DurationMs, DurationUs, EventFlags, EventId, FrameId, InterfaceId, NodeId, SurfaceId,
    TimestampUs, ID_ABI_CONSTS,
};
use crate::memory_pressure::{MemoryPressureLevel, NvMemoryTrimReport};
use crate::sink::{
    DirectOpsHeader, NvDirectEventSink, NvDirectHostApi, NvDirectHostEnv, NvModStatus,
    SurfaceToken, BATCH_ABI_CONSTS, SINK_ABI_CALLBACKS, SINK_ABI_CONSTS,
};
use crate::table::{NvTableView, TABLE_ABI_ALIASES, TABLE_ABI_CONSTS};
use crate::value::{
    NvMapEntry, NvStrSlice, NvValue, NvValueArray, NvValueData, NvValueMap, NvValueTag,
    VALUE_ABI_CONSTS,
};

pub use crate::runtime::runtime_abi_descriptor;
pub use nativeview_abi_macros::NvAbi;

/// Compile-time metadata for one named field of a `#[repr(C)]` struct, union, or vtable header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AbiFieldDescriptor {
    /// Field identifier as declared in Rust/C.
    pub name: &'static str,
    /// Rust field type spelling.
    pub ty: &'static str,
    /// Optional explicit C/ABI type override from `#[nativeview_abi(c_type = "...")]`.
    pub c_type: Option<&'static str>,
    /// Extracted rustdoc summary, if present.
    pub doc: Option<&'static str>,
    /// Real byte offset computed directly by `rustc` via `core::mem::offset_of!`.
    pub offset: usize,
    /// Optional target-independent offset contract (`#[nativeview_abi(offset = N)]`).
    pub expected_offset: Option<usize>,
    /// Optional 64-bit target offset contract (`#[nativeview_abi(offset64 = N)]`).
    pub expected_offset_64: Option<usize>,
}

impl AbiFieldDescriptor {
    /// Returns the explicit `#[nativeview_abi(c_type = "...")]` override if set, else the Rust field type.
    #[inline]
    pub const fn abi_type(&self) -> &'static str {
        match self.c_type {
            Some(ct) => ct,
            None => self.ty,
        }
    }
}

/// Compile-time metadata for a `#[repr(C)]` struct derived via `#[derive(NvAbi)]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AbiStructDescriptor {
    /// Exported ABI struct name.
    pub name: &'static str,
    /// Extracted rustdoc summary, if present.
    pub doc: Option<&'static str>,
    /// Target byte size (`size_of::<T>()`).
    pub size: usize,
    /// Target alignment (`align_of::<T>()`).
    pub align: usize,
    /// Explicit `#[repr(align(N))]` alignment, if specified.
    pub explicit_align: Option<usize>,
    /// Target-independent size contract (`#[nativeview_abi(size = N)]`).
    pub expected_size: Option<usize>,
    /// 64-bit target size contract (`#[nativeview_abi(size_64 = N)]`).
    pub expected_size_64: Option<usize>,
    /// Ordered field descriptors.
    pub fields: &'static [AbiFieldDescriptor],
}

/// Compile-time metadata for a `#[repr(C)]` union derived via `#[derive(NvAbi)]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AbiUnionDescriptor {
    /// Exported ABI union name.
    pub name: &'static str,
    /// Extracted rustdoc summary, if present.
    pub doc: Option<&'static str>,
    /// Target byte size (`size_of::<T>()`).
    pub size: usize,
    /// Target alignment (`align_of::<T>()`).
    pub align: usize,
    /// Explicit `#[repr(align(N))]` alignment, if specified.
    pub explicit_align: Option<usize>,
    /// Target-independent size contract (`#[nativeview_abi(size = N)]`).
    pub expected_size: Option<usize>,
    /// 64-bit target size contract (`#[nativeview_abi(size_64 = N)]`).
    pub expected_size_64: Option<usize>,
    /// Ordered union member field descriptors.
    pub fields: &'static [AbiFieldDescriptor],
}

/// Compile-time metadata for one variant of a `#[repr(u8|u16|u32|i32)]` enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AbiEnumVariantDescriptor {
    /// Rust variant identifier.
    pub name: &'static str,
    /// Numeric discriminant widened to `i64`.
    pub value: i64,
    /// Extracted rustdoc summary, if present.
    pub doc: Option<&'static str>,
}

/// Compile-time metadata for a `#[repr(u8|u16|u32|i32)]` enum derived via `#[derive(NvAbi)]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AbiEnumDescriptor {
    /// Exported ABI enum name.
    pub name: &'static str,
    /// Underlying integer representation (`"u8"`, `"u16"`, `"u32"`, `"i32"`).
    pub repr: &'static str,
    /// Extracted rustdoc summary, if present.
    pub doc: Option<&'static str>,
    /// Optional C macro/enumerator prefix (`#[nativeview_abi(c_prefix = "...")]`).
    pub c_prefix: Option<&'static str>,
    /// Optional fallback variant name emitted for Dart switches.
    pub dart_fallback: Option<&'static str>,
    /// Ordered enum variants and discriminants.
    pub variants: &'static [AbiEnumVariantDescriptor],
}

/// Compile-time constant descriptor (e.g. wire magic, ABI version, flag bits).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AbiConstDescriptor {
    /// Exported constant identifier.
    pub name: &'static str,
    /// Underlying integer type spelling.
    pub ty: &'static str,
    /// Constant value widened to `u64`.
    pub value: u64,
    /// Emit as hexadecimal literal in generated bindings when `true`.
    pub hex: bool,
    /// Extracted rustdoc summary, if present.
    pub doc: Option<&'static str>,
}

impl AbiConstDescriptor {
    pub(crate) const EMPTY: Self = Self { name: "", ty: "", value: 0, hex: false, doc: None };
}

/// Compile-time opaque handle or `#[repr(transparent)]` value-alias typedef descriptor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AbiAliasDescriptor {
    /// C typedef name (`"NvNodeId"`, `"NvAppHandle"`).
    pub name: &'static str,
    /// Rust type name when it differs from `name` (`Some("NodeId")`, `Some("TableKey")`).
    pub rust_name: Option<&'static str>,
    /// Underlying ABI type (`"u32"`, `"u64"`, `"*mut c_void"`).
    pub target: &'static str,
    /// Extracted rustdoc summary, if present.
    pub doc: Option<&'static str>,
}

impl AbiAliasDescriptor {
    pub(crate) const EMPTY: Self = Self { name: "", rust_name: None, target: "", doc: None };
}

/// Named parameter of a vtable method or callback typedef.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AbiParamDescriptor {
    /// Parameter name.
    pub name: &'static str,
    /// Parameter ABI type spelling.
    pub ty: &'static str,
}

/// Compile-time `extern "C" fn` callback typedef descriptor (`NvHostInvokeFn`, `NvRuntimeWakeFn`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AbiCallbackDescriptor {
    /// Exported callback typedef name.
    pub name: &'static str,
    /// Ordered parameter descriptors.
    pub params: &'static [AbiParamDescriptor],
    /// Return ABI type spelling (`"()"` for void).
    pub return_type: &'static str,
    /// Extracted rustdoc summary, if present.
    pub doc: Option<&'static str>,
}

impl AbiCallbackDescriptor {
    pub(crate) const EMPTY: Self = Self { name: "", params: &[], return_type: "", doc: None };
}

/// One function-pointer slot in a C ABI vtable (`NvSurfaceApi`, `NvRuntimeApi`, etc.).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AbiMethodDescriptor {
    /// Vtable field/slot identifier.
    pub name: &'static str,
    /// Ordered parameter descriptors.
    pub params: &'static [AbiParamDescriptor],
    /// Return ABI type spelling (`"()"` for void).
    pub return_type: &'static str,
    /// Extracted rustdoc summary, if present.
    pub doc: Option<&'static str>,
    /// `true` iff the Rust slot type is `Option<extern "C" fn(...)>`.
    pub optional: bool,
}

/// C ABI vtable contract descriptor derived directly from a `#[repr(C)]` struct.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AbiVtableDescriptor {
    /// C and Rust struct name (`"NvSurfaceApi"`, `"NvRuntimeApi"`).
    pub name: &'static str,
    /// Modular interface name (`Some("Surface")`) for `nv_get_interface` modules.
    pub module_name: Option<&'static str>,
    /// Interface ID (`Some(NV_IFACE_SURFACE)`) for `nv_get_interface` modules.
    pub interface_id: Option<InterfaceId>,
    /// Extracted rustdoc summary, if present.
    pub doc: Option<&'static str>,
    /// Target byte size (`size_of::<T>()`).
    pub size: usize,
    /// Target alignment (`align_of::<T>()`).
    pub align: usize,
    /// Byte offset of the first function-pointer slot (`0` for pure vtables, `16` for `NvRuntimeApi`).
    pub slots_offset: usize,
    /// Leading non-function-pointer data fields before the slot table (empty for modular interfaces).
    pub header_fields: &'static [AbiFieldDescriptor],
    /// Function-pointer slots in vtable declaration order.
    pub methods: &'static [AbiMethodDescriptor],
}

/// Unified descriptor tag exposed by [`NvSchema`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AbiItemDescriptor {
    /// `#[repr(C)]` struct item.
    Struct(AbiStructDescriptor),
    /// `#[repr(C)]` union item.
    Union(AbiUnionDescriptor),
    /// Fixed-width `#[repr(u8|u16|u32|i32)]` enum item.
    Enum(AbiEnumDescriptor),
    /// Opaque handle or `#[repr(transparent)]` typedef alias.
    Alias(AbiAliasDescriptor),
    /// `#[repr(C)]` function-pointer vtable item.
    Vtable(AbiVtableDescriptor),
}

/// Ordered struct or union entry inside [`AbiFileDescriptor::records`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AbiRecordDescriptor {
    /// `#[repr(C)]` struct record.
    Struct(AbiStructDescriptor),
    /// `#[repr(C)]` union record.
    Union(AbiUnionDescriptor),
}

/// Complete colocated ABI file descriptor consumed directly by `nativeview-codegen`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AbiFileDescriptor {
    /// Optional generated namespace / container prefix (e.g. `Some("NvCoreAbi")`).
    pub namespace: Option<&'static str>,
    /// Exported ABI constants.
    pub consts: &'static [AbiConstDescriptor],
    /// Exported handle/value typedef aliases.
    pub aliases: &'static [AbiAliasDescriptor],
    /// Exported `extern "C" fn` callback typedefs.
    pub callbacks: &'static [AbiCallbackDescriptor],
    /// Exported fixed-width enums.
    pub enums: &'static [AbiEnumDescriptor],
    /// Exported `#[repr(C)]` structs and unions in topological order.
    pub records: &'static [AbiRecordDescriptor],
    /// Exported `#[repr(C)]` vtables.
    pub vtables: &'static [AbiVtableDescriptor],
}

/// Unified schema trait implemented by `#[derive(NvAbi)]` on structs, unions, enums, aliases, and vtables.
pub trait NvSchema {
    /// Tagged compile-time ABI descriptor for `Self`.
    const ITEM: AbiItemDescriptor;
}

/// Schema trait implemented by `#[derive(NvAbi)]` on `#[repr(C)]` structs.
pub trait NvStructSchema: NvSchema {
    /// Compile-time struct layout descriptor for `Self`.
    const SCHEMA: AbiStructDescriptor;
}

/// Schema trait implemented by `#[derive(NvAbi)]` on `#[repr(C)]` unions.
pub trait NvUnionSchema: NvSchema {
    /// Compile-time union layout descriptor for `Self`.
    const SCHEMA: AbiUnionDescriptor;
}

/// Schema trait implemented by `#[derive(NvAbi)]` on `#[repr(u8|u16|u32|i32)]` enums.
pub trait NvEnumSchema: NvSchema {
    /// Compile-time enum descriptor for `Self`.
    const SCHEMA: AbiEnumDescriptor;
}

/// Schema trait implemented by `#[derive(NvAbi)]` on `#[repr(transparent)]` handle newtypes.
pub trait NvAliasSchema: NvSchema {
    /// Compile-time alias descriptor for `Self`.
    const SCHEMA: AbiAliasDescriptor;
}

/// Schema trait implemented by `#[derive(NvAbi)]` on `#[repr(C)]` C ABI vtable structs.
pub trait NvVtableSchema: NvSchema {
    /// Compile-time vtable descriptor for `Self`.
    const SCHEMA: AbiVtableDescriptor;
}

/// Zero-`unsafe` compile-time concatenation of `&[T]` descriptor slices into one flat `const` array.
macro_rules! concat_abi_slices {
    ($name:ident : [$ty:ty] = [ $($slice:expr),+ $(,)? ]) => {
        const $name: &[$ty] = &{
            const TOTAL: usize = 0 $(+ $slice.len())+;
            let mut out = [<$ty>::EMPTY; TOTAL];
            let mut cursor = 0usize;
            $({
                let src: &[$ty] = $slice;
                let mut i = 0usize;
                while i < src.len() {
                    out[cursor] = src[i];
                    cursor += 1;
                    i += 1;
                }
            })+
            out
        };
    };
}
pub(crate) use concat_abi_slices;

concat_abi_slices!(CORE_CONSTS: [AbiConstDescriptor] = [
    FFI_ABI_CONSTS,
    ID_ABI_CONSTS,
    VALUE_ABI_CONSTS,
    HOST_ABI_CONSTS,
    SINK_ABI_CONSTS,
    BATCH_ABI_CONSTS,
    TABLE_ABI_CONSTS,
    EVENT_ABI_CONSTS,
    SCROLL_SNAP_ABI_CONSTS,
    EVENT_FLAG_ABI_CONSTS,
    EVENT_TABLE_ABI_CONSTS,
    DRAG_ABI_CONSTS,
    POINTER_ABI_CONSTS,
    GESTURE_ABI_CONSTS,
    EXTERNAL_FRAME_ABI_CONSTS,
]);

const CORE_HANDLE_ALIASES_PRE: &[AbiAliasDescriptor] = &[
    <NodeId as NvAliasSchema>::SCHEMA,
    <SurfaceId as NvAliasSchema>::SCHEMA,
    <FrameId as NvAliasSchema>::SCHEMA,
];

const CORE_HANDLE_ALIASES_POST: &[AbiAliasDescriptor] = &[
    <TimestampUs as NvAliasSchema>::SCHEMA,
    <DurationUs as NvAliasSchema>::SCHEMA,
    <DurationMs as NvAliasSchema>::SCHEMA,
    <EventId as NvAliasSchema>::SCHEMA,
    <EventFlags as NvAliasSchema>::SCHEMA,
    <ArenaOffset as NvAliasSchema>::SCHEMA,
    <ByteLen as NvAliasSchema>::SCHEMA,
    <InterfaceId as NvAliasSchema>::SCHEMA,
    <HostServiceId as NvAliasSchema>::SCHEMA,
    <HostRequestId as NvAliasSchema>::SCHEMA,
    <ExternalTextureId as NvAliasSchema>::SCHEMA,
];

concat_abi_slices!(CORE_ALIASES: [AbiAliasDescriptor] = [
    CORE_HANDLE_ALIASES_PRE,
    TABLE_ABI_ALIASES,
    CORE_HANDLE_ALIASES_POST,
    FFI_ABI_ALIASES,
]);

concat_abi_slices!(CORE_CALLBACKS: [AbiCallbackDescriptor] = [
    OWNED_BUF_ABI_CALLBACKS,
    HOST_ABI_CALLBACKS,
    SINK_ABI_CALLBACKS,
    FFI_ABI_CALLBACKS,
    EXTERNAL_FRAME_ABI_CALLBACKS,
]);

const CORE_ENUMS: &[AbiEnumDescriptor] = &[
    <NvGestureDisposition as NvEnumSchema>::SCHEMA,
    <NvValueTag as NvEnumSchema>::SCHEMA,
    <InteractionEvent as NvEnumSchema>::SCHEMA,
    <ScrollEvent as NvEnumSchema>::SCHEMA,
    <LayoutEvent as NvEnumSchema>::SCHEMA,
    <DragDropEvent as NvEnumSchema>::SCHEMA,
    <GestureEventKind as NvEnumSchema>::SCHEMA,
    <NvGesturePhase as NvEnumSchema>::SCHEMA,
    <NvTrackpadPhase as NvEnumSchema>::SCHEMA,
    <NvGestureTouchPhase as NvEnumSchema>::SCHEMA,
    <NvHostStatus as NvEnumSchema>::SCHEMA,
    <NvModStatus as NvEnumSchema>::SCHEMA,
    <FramePixelFormat as NvEnumSchema>::SCHEMA,
    <FrameColorSpace as NvEnumSchema>::SCHEMA,
    <FrameTransfer as NvEnumSchema>::SCHEMA,
    <FrameColorRange as NvEnumSchema>::SCHEMA,
    <FrameBackingKind as NvEnumSchema>::SCHEMA,
    <MemoryPressureLevel as NvEnumSchema>::SCHEMA,
    <DisplayCutoutKind as NvEnumSchema>::SCHEMA,
    <DisplayCutoutEdge as NvEnumSchema>::SCHEMA,
];

const CORE_RECORDS: &[AbiRecordDescriptor] = &[
    AbiRecordDescriptor::Struct(<NvBufferSlice as NvStructSchema>::SCHEMA),
    AbiRecordDescriptor::Struct(<NvOwnedBuf as NvStructSchema>::SCHEMA),
    AbiRecordDescriptor::Struct(<NvStrSlice as NvStructSchema>::SCHEMA),
    AbiRecordDescriptor::Struct(<NvValueArray as NvStructSchema>::SCHEMA),
    AbiRecordDescriptor::Struct(<NvValueMap as NvStructSchema>::SCHEMA),
    AbiRecordDescriptor::Union(<NvValueData as NvUnionSchema>::SCHEMA),
    AbiRecordDescriptor::Struct(<NvValue as NvStructSchema>::SCHEMA),
    AbiRecordDescriptor::Struct(<NvMapEntry as NvStructSchema>::SCHEMA),
    AbiRecordDescriptor::Struct(<RawEventBytes as NvStructSchema>::SCHEMA),
    AbiRecordDescriptor::Struct(<NvEvent as NvStructSchema>::SCHEMA),
    AbiRecordDescriptor::Struct(<NvEventBatch as NvStructSchema>::SCHEMA),
    AbiRecordDescriptor::Struct(<NvPointerExt as NvStructSchema>::SCHEMA),
    AbiRecordDescriptor::Struct(<NvPointerSample as NvStructSchema>::SCHEMA),
    AbiRecordDescriptor::Struct(<NvPanExt as NvStructSchema>::SCHEMA),
    AbiRecordDescriptor::Struct(<NvGestureTouch as NvStructSchema>::SCHEMA),
    AbiRecordDescriptor::Struct(<NvPointerCaptureRequest as NvStructSchema>::SCHEMA),
    AbiRecordDescriptor::Struct(<NvSizeConstraints as NvStructSchema>::SCHEMA),
    AbiRecordDescriptor::Struct(<NvIntrinsicSize as NvStructSchema>::SCHEMA),
    AbiRecordDescriptor::Struct(<NvHostCallbacks as NvStructSchema>::SCHEMA),
    AbiRecordDescriptor::Struct(<NvTableView as NvStructSchema>::SCHEMA),
    AbiRecordDescriptor::Struct(<SurfaceToken as NvStructSchema>::SCHEMA),
    AbiRecordDescriptor::Struct(<DirectOpsHeader as NvStructSchema>::SCHEMA),
    AbiRecordDescriptor::Struct(<NvDirectEventSink as NvStructSchema>::SCHEMA),
    AbiRecordDescriptor::Struct(<NvDirectHostEnv as NvStructSchema>::SCHEMA),
    AbiRecordDescriptor::Struct(<NvFramePlane as NvStructSchema>::SCHEMA),
    AbiRecordDescriptor::Struct(<NvMappedPlane as NvStructSchema>::SCHEMA),
    AbiRecordDescriptor::Struct(<NvVideoFrame as NvStructSchema>::SCHEMA),
    AbiRecordDescriptor::Struct(<NvMemoryTrimReport as NvStructSchema>::SCHEMA),
    AbiRecordDescriptor::Struct(<NvDisplayCutoutRect as NvStructSchema>::SCHEMA),
];

const CORE_VTABLES: &[AbiVtableDescriptor] = &[
    <NvSurfaceApi as NvVtableSchema>::SCHEMA,
    <NvLayoutApi as NvVtableSchema>::SCHEMA,
    <NvComponentApi as NvVtableSchema>::SCHEMA,
    <NvDevApi as NvVtableSchema>::SCHEMA,
    <NvHostApi as NvVtableSchema>::SCHEMA,
    <NvDirectHostApi as NvVtableSchema>::SCHEMA,
    <NvPointerApi as NvVtableSchema>::SCHEMA,
    <NvFrameApi as NvVtableSchema>::SCHEMA,
];

/// Returns the single-source-of-truth Core C ABI descriptor derived directly from the real
/// compiled `#[repr(C)]` / `#[repr(transparent)]` types in `packages/core/abi`.
pub const fn core_abi_descriptor() -> AbiFileDescriptor {
    AbiFileDescriptor {
        namespace: Some("NvCoreAbi"),
        consts: CORE_CONSTS,
        aliases: CORE_ALIASES,
        callbacks: CORE_CALLBACKS,
        enums: CORE_ENUMS,
        records: CORE_RECORDS,
        vtables: CORE_VTABLES,
    }
}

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
/// [`core_abi_descriptor`] directly from the `#[derive(NvAbi)]` metadata (zero hardcoded hex).
pub const fn compute_core_abi_schema_hash() -> u64 {
    let mut h = crate::Xxh64Hasher::new(0);
    hash_tag_str(&mut h, "nv.core_abi.v3");
    hash_abi_descriptor_into(&mut h, &core_abi_descriptor());
    h.digest()
}
