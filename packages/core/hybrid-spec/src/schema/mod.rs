//! Intermediate Representation (IR), deterministic XXH64 schema hashing, interface ID
//! assignment, and strict semantic validation for NV's Nitro-inspired Rust-first Hybrid FFI
//! code generator.

mod file;
mod types;
mod validate;

pub use file::{HybridFileSpec, PodOptionScope};
pub use types::{DefaultLiteral, HybridDefaultValue, HybridType};

use std::collections::BTreeSet;
use std::fmt;

use nativeview_hash::{Key64, Xxh64Hasher};

use crate::error::SpecError;
use crate::naming::{to_pascal_case, to_snake_case};
pub(crate) use file::hash_str;
use file::{hash_method, hash_transitive_types};
pub(crate) use validate::validate_namespace;

/// Modular C ABI interface identifier (`>= 0x1000_0000` for generated hybrid modules, or explicit low IDs).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct InterfaceId(pub u32);

impl InterfaceId {
    /// Returns the raw `u32` interface identifier.
    #[inline(always)]
    pub const fn raw(self) -> u32 {
        self.0
    }
}

impl fmt::Display for InterfaceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl fmt::UpperHex for InterfaceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::UpperHex::fmt(&self.0, f)
    }
}

/// Base interface ID for generated hybrid vtables (`>= 0x1000_0000`), keeping the low range
/// (`1..=10`) permanently reserved for core NV interfaces (`NV_IFACE_LAYOUT..NV_IFACE_TICK_HOOKS`).
pub const NV_HYBRID_INTERFACE_ID_BASE: u32 = 0x1000_0000;

/// Bitmask for the 28-bit deterministic hash payload inside a hybrid `interface_id`.
pub const NV_HYBRID_INTERFACE_ID_MASK: u32 = 0x0FFF_FFFF;

/// Current Hybrid FFI vtable ABI version stamped into every generated vtable (compile-time locked
/// against `nativeview_abi::hybrid::NV_HYBRID_ABI_VERSION` in `nativeview-codegen`).
pub const NV_HYBRID_ABI_VERSION: u32 = 1;

/// Reserved `NvModStatus` protocol error codes that custom `#[batchable]` error enums cannot reuse
/// (compile-time locked against `nativeview_abi::NvModStatus::ALL` + `is_batch_protocol_status` in `nativeview-codegen`).
pub const RESERVED_BATCH_PROTOCOL_STATUSES: &[(i32, &str)] = &[
    (-8, "InternalError"),
    (-9, "SchemaMismatch"),
    (-10, "NullHandle"),
    (-11, "Codec"),
];

/// Returns the `NvModStatus` variant name if `code` is a reserved batch protocol status.
#[inline]
pub const fn reserved_batch_protocol_status_name(code: i32) -> Option<&'static str> {
    let mut i = 0;
    while i < RESERVED_BATCH_PROTOCOL_STATUSES.len() {
        let (reserved_code, name) = RESERVED_BATCH_PROTOCOL_STATUSES[i];
        if reserved_code == code {
            return Some(name);
        }
        i += 1;
    }
    None
}

/// Computes a deterministic hybrid `interface_id >= 0x1000_0000` for a module or view.
///
/// # Examples
///
/// ```rust
/// use nativeview_hybrid_spec::{compute_hybrid_interface_id, NV_HYBRID_INTERFACE_ID_BASE};
///
/// let id = compute_hybrid_interface_id("module", "Clipboard");
/// assert!(id.raw() >= NV_HYBRID_INTERFACE_ID_BASE);
/// assert_eq!(id, compute_hybrid_interface_id("module", "Clipboard"));
/// ```
pub fn compute_hybrid_interface_id(kind: &str, name: &str) -> InterfaceId {
    let mut h = Xxh64Hasher::new(0);
    h.update(b"nv.hybrid.iface.v1:");
    h.update(kind.as_bytes());
    h.update(b":");
    h.update(name.as_bytes());
    let k = Key64(h.digest());
    let folded = (k.lo() ^ k.hi()) & NV_HYBRID_INTERFACE_ID_MASK;
    InterfaceId(NV_HYBRID_INTERFACE_ID_BASE | folded)
}

/// Target languages emitted by the Hybrid FFI generator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HybridTarget {
    /// Rust bindings (`<stem>_hybrid.generated.rs`).
    Rust,
    /// C11 / C++20 headers and stubs.
    Cpp,
    /// Swift 6 C-interop bindings.
    Swift,
    /// Kotlin / JNI Android bindings.
    Kotlin,
    /// Dart / Flutter `dart:ffi` bindings.
    Dart,
    /// TypeScript / WebAssembly browser client bindings.
    TypeScript,
}

/// FFI binding mechanism for a hybrid module or view (`binding = "direct"` default, or `"vtable"`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum HybridBinding {
    /// Direct C-ABI exports (`impl = "rust"`) or `NvMod<Name>HostOps` table (`impl = "host"`).
    #[default]
    Direct,
    /// Legacy `nv_get_interface` vtable with `NvBinValue` payloads.
    Vtable,
}

impl HybridBinding {
    /// Returns the canonical lowercase attribute string (`"direct"` or `"vtable"`).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Direct => "direct",
            Self::Vtable => "vtable",
        }
    }
}

/// Which side implements a `binding = "direct"` module (`impl = "rust"` default, or `"host"`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum HybridImpl {
    /// Rust implements the module trait; foreign hosts invoke direct `nv_mod_<snake>_*` C exports.
    #[default]
    Rust,
    /// Foreign or Rust host registers `NvMod<Name>HostOps`; Rust invokes it directly.
    Host,
}

impl HybridImpl {
    /// Returns the canonical lowercase attribute string (`"rust"` or `"host"`).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Rust => "rust",
            Self::Host => "host",
        }
    }
}

impl HybridTarget {
    /// All six supported Hybrid FFI target languages in canonical order.
    pub const ALL: &'static [Self] = &[
        Self::Rust,
        Self::Cpp,
        Self::Swift,
        Self::Kotlin,
        Self::Dart,
        Self::TypeScript,
    ];

    /// Output subdirectory name for this target (`"rust"`, `"cpp"`, `"swift"`, `"kotlin"`, `"dart"`, `"ts"`).
    pub const fn dir_name(self) -> &'static str {
        match self {
            Self::Rust => "rust",
            Self::Cpp => "cpp",
            Self::Swift => "swift",
            Self::Kotlin => "kotlin",
            Self::Dart => "dart",
            Self::TypeScript => "ts",
        }
    }

    /// Parses a target name or common alias (case-insensitive, e.g. `"rs"`, `"c++"`, `"kt"`, `"ts"`).
    pub fn from_name(raw: &str) -> Option<Self> {
        let s = raw.trim();
        if s.eq_ignore_ascii_case("rust") || s.eq_ignore_ascii_case("rs") {
            Some(Self::Rust)
        } else if s.eq_ignore_ascii_case("cpp")
            || s.eq_ignore_ascii_case("c++")
            || s.eq_ignore_ascii_case("c")
            || s.eq_ignore_ascii_case("cxx")
        {
            Some(Self::Cpp)
        } else if s.eq_ignore_ascii_case("swift") {
            Some(Self::Swift)
        } else if s.eq_ignore_ascii_case("kotlin")
            || s.eq_ignore_ascii_case("kt")
            || s.eq_ignore_ascii_case("android")
            || s.eq_ignore_ascii_case("jni")
        {
            Some(Self::Kotlin)
        } else if s.eq_ignore_ascii_case("dart") || s.eq_ignore_ascii_case("flutter") {
            Some(Self::Dart)
        } else if s.eq_ignore_ascii_case("ts")
            || s.eq_ignore_ascii_case("typescript")
            || s.eq_ignore_ascii_case("wasm")
            || s.eq_ignore_ascii_case("web")
        {
            Some(Self::TypeScript)
        } else {
            None
        }
    }
}

/// Named constant declared with `#[nv_hybrid_const] pub const ...`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HybridConstSpec {
    /// Constant identifier.
    pub name: String,
    /// Declared integer type of the constant.
    pub ty: HybridType,
    /// Unsigned numeric value.
    pub value: u64,
    /// True when formatted in hexadecimal in emitted headers/bindings.
    pub hex: bool,
    /// Optional documentation comment from the spec source.
    pub doc: Option<String>,
}

/// Opaque handle or typedef alias declared with `#[nv_hybrid_alias] pub type ... = ...;`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HybridAliasSpec {
    /// Alias type identifier.
    pub name: String,
    /// Underlying target type.
    pub target: HybridType,
    /// Optional documentation comment from the spec source.
    pub doc: Option<String>,
}

/// One variant of a `#[repr(u8|u16|u32|i32)] #[nv_hybrid_enum]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HybridEnumVariant {
    /// Variant identifier.
    pub name: String,
    /// Explicit integer discriminant.
    pub value: i64,
    /// Optional documentation comment from the spec source.
    pub doc: Option<String>,
}

/// C-ABI enum declared with `#[nv_hybrid_enum]`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HybridEnumSpec {
    /// Enum identifier.
    pub name: String,
    /// Declared variants in source order.
    pub variants: Vec<HybridEnumVariant>,
    /// Optional documentation comment from the spec source.
    pub doc: Option<String>,
    /// Optional explicit C enumerator prefix (e.g. `"NV_OP_"`).
    pub c_prefix: Option<String>,
    /// Optional explicit Rust `#[repr(...)]` width (`"u8"`, `"u16"`, `"u32"`, `"i32"`).
    pub repr: Option<String>,
    /// Optional fallback variant name for non-nullable Dart `fromCode(int)` decoding.
    pub dart_fallback: Option<String>,
}

impl HybridEnumSpec {
    /// Effective integer representation width (`"u32"` when omitted).
    #[inline]
    pub fn repr_str(&self) -> &str {
        self.repr.as_deref().unwrap_or("u32")
    }

    /// True iff `#[repr(i32)]` and every variant discriminant is strictly negative (`< 0`),
    /// allowing this enum to serve as the `E` in `Result<T, E>` without overlapping `0`/`1`.
    #[inline]
    pub fn is_signed_error_enum(&self) -> bool {
        self.repr.as_deref() == Some("i32")
            && !self.variants.is_empty()
            && self.variants.iter().all(|v| v.value < 0)
    }
}

/// Named field of a `#[nv_hybrid_struct]` or `#[nv_hybrid_union]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HybridFieldSpec {
    /// Field identifier.
    pub name: String,
    /// Field type.
    pub ty: HybridType,
    /// Optional documentation comment from the spec source.
    pub doc: Option<String>,
    /// Optional fixed byte offset across all targets (`#[offset(N)]` -> `NV_STATIC_ASSERT`).
    pub offset: Option<usize>,
    /// Optional fixed byte offset on 64-bit targets (`#[offset64(N)]` -> `sizeof(void*) != 8 || offsetof(...) == N`).
    pub offset_64: Option<usize>,
}

/// Structured record declared with `#[nv_hybrid_struct]` or `#[nv_hybrid_union]`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HybridStructSpec {
    /// Struct or union identifier.
    pub name: String,
    /// Declared fields in layout order.
    pub fields: Vec<HybridFieldSpec>,
    /// Optional documentation comment from the spec source.
    pub doc: Option<String>,
    /// True when declared as `#[nv_hybrid_union] pub union ...`.
    pub is_union: bool,
    /// Optional explicit `#[repr(C, align(N))]` alignment descriptor.
    pub align: Option<usize>,
    /// Optional exact target-independent byte size (`#[nv_hybrid_struct(size = N)]`).
    pub expected_size: Option<usize>,
    /// Optional exact 64-bit byte size (`#[nv_hybrid_struct(size_64 = N)]`).
    pub expected_size_64: Option<usize>,
    /// When true (`#[nv_hybrid_struct(default = false)]`), omit Rust `Default` derive/impl so
    /// the owning crate can supply a domain-specific `Default` implementation.
    pub no_default: bool,
}

impl HybridStructSpec {
    /// Returns true if all fields (transitively) are fixed-size C-ABI scalars/enums/POD structs.
    pub fn is_pod(&self, file: &HybridFileSpec) -> bool {
        if self.is_union {
            return false;
        }
        self.is_pod_inner(file, &mut BTreeSet::new())
    }

    /// Returns true if every field (transitively) implements Rust `Eq` and `Hash`
    /// (i.e. contains no `f32`, `f64`, dynamic `Value`, raw pointer, handle, or union).
    pub fn supports_eq_and_hash(&self, file: &HybridFileSpec) -> bool {
        if self.is_union {
            return false;
        }
        self.supports_eq_and_hash_inner(file, &mut BTreeSet::new())
    }

    pub(crate) fn supports_eq_and_hash_inner<'a>(
        &'a self,
        file: &'a HybridFileSpec,
        visited: &mut BTreeSet<&'a str>,
    ) -> bool {
        if self.is_union || !visited.insert(&self.name) {
            return false;
        }
        let ok = self
            .fields
            .iter()
            .all(|f| f.ty.supports_eq_and_hash_inner(file, visited));
        visited.remove(self.name.as_str());
        ok
    }

    /// Returns true if this struct and every transitive field type support Rust `Default`
    /// generation (i.e. neither this struct nor any transitive nested struct sets `default = false`,
    /// and no field is a union, `NvModStatus`, `Result`, raw pointer, or handle).
    pub fn supports_default(&self, file: &HybridFileSpec) -> bool {
        if self.is_union || self.no_default {
            return false;
        }
        self.supports_default_inner(file, &mut BTreeSet::new())
    }

    pub(crate) fn supports_default_inner<'a>(
        &'a self,
        file: &'a HybridFileSpec,
        visited: &mut BTreeSet<&'a str>,
    ) -> bool {
        if self.is_union || self.no_default || !visited.insert(&self.name) {
            return false;
        }
        let ok = self
            .fields
            .iter()
            .all(|f| f.ty.supports_default_inner(file, visited));
        visited.remove(self.name.as_str());
        ok
    }

    /// `visited` holds the structs on the current path, so a cycle (only possible in an
    /// unvalidated spec, e.g. `struct A { x: [A; 1] }`) is not POD instead of recursing forever.
    fn is_pod_inner<'a>(
        &'a self,
        file: &'a HybridFileSpec,
        visited: &mut BTreeSet<&'a str>,
    ) -> bool {
        if self.is_union || !visited.insert(&self.name) {
            return false;
        }
        let ok = !self.fields.is_empty()
            && self.fields.iter().all(|f| {
                let mut ty = &f.ty;
                while let HybridType::FixedArray { elem, .. } = ty {
                    ty = elem;
                }
                match ty {
                    HybridType::Struct(other) => file
                        .find_struct(other)
                        .is_some_and(|s| s.is_pod_inner(file, visited)),
                    // Neither an array nor a struct: `is_pod` never recurses.
                    leaf => leaf.is_pod(file),
                }
            });
        visited.remove(self.name.as_str());
        ok
    }
}

/// Named parameter of a method or view event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HybridParamSpec {
    /// Parameter identifier.
    pub name: String,
    /// Parameter type.
    pub ty: HybridType,
    /// Optional documentation comment from the spec source.
    pub doc: Option<String>,
}

/// Method declared on a `HybridModuleSpec`, imperative `#[method]` on a `HybridViewSpec`, or C API function.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HybridMethodSpec {
    /// Method identifier.
    pub name: String,
    /// Ordered parameter list (excluding `self`).
    pub params: Vec<HybridParamSpec>,
    /// Declared return type (`HybridType::Void` for `()`).
    pub return_type: HybridType,
    /// Optional documentation comment from the spec source.
    pub doc: Option<String>,
    /// Whether the trait method takes a `self` receiver (`true` for instance methods, `false` for static/create fns).
    pub has_self: bool,
    /// Whether this vtable or host-ops slot may be NULL (`#[optional]`).
    pub optional: bool,
    /// Whether this method is declared `async fn` (direct binding only; callback-based C ABI).
    pub is_async: bool,
    /// Whether this method is opted into `#[batchable]` command-buffer codegen (direct sync only).
    pub batchable: bool,
}

impl HybridMethodSpec {
    /// Returns the underlying success payload type (unwrapping `Result<ok, _>` when fallible).
    #[inline]
    pub fn ok_type(&self) -> &HybridType {
        match &self.return_type {
            HybridType::Result { ok, .. } => ok.as_ref(),
            other => other,
        }
    }
}

/// Typed prop declared with `#[prop]` on a `HybridViewSpec`.
#[derive(Debug, Clone, PartialEq)]
pub struct HybridPropSpec {
    /// Prop identifier.
    pub name: String,
    /// Prop type.
    pub ty: HybridType,
    /// Optional literal default value (`#[prop(default = ...)]`).
    pub default_value: Option<HybridDefaultValue>,
    /// Optional documentation comment from the spec source.
    pub doc: Option<String>,
}

/// Typed event declared with `#[event]` or `#[event(retained)]` on a `HybridModuleSpec` or `HybridViewSpec`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HybridEventSpec {
    /// Event identifier (typically `on_*`).
    pub name: String,
    /// Event payload fields in declaration order.
    pub params: Vec<HybridParamSpec>,
    /// Optional documentation comment from the spec source.
    pub doc: Option<String>,
    /// When true (`#[event(retained)]`), the latest payload is retained by `DirectEventHub` and
    /// replayed automatically to newly attached or reloaded surfaces.
    pub retained: bool,
}

/// Nitro-style native module declared with `#[nv_hybrid_module(name = "...")]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HybridModuleSpec {
    /// Logical PascalCase module name (from `name = "..."`).
    pub name: String,
    /// Original Rust trait identifier in the spec source.
    pub trait_name: String,
    /// Binding transport (`direct` or `vtable`).
    pub binding: HybridBinding,
    /// Implementing side (`rust` or `host`) for direct modules.
    pub implementation: HybridImpl,
    /// Whether to emit the positional `wire` codec bridge module.
    pub emit_wire: bool,
    /// True when `stateless = true` (no receiver / instance handle).
    pub stateless: bool,
    /// True when `surface_scoped = true` (host calls receive the calling `SurfaceToken`).
    pub surface_scoped: bool,
    /// Spec struct handed to a browser host as `create<Pascal>Host`'s third argument (ADR-018).
    pub web_config: Option<String>,
    /// Path of the module's `<Pascal>Contract` impl (`contract = "crate::LinkingContract"`): its
    /// hooks wrap every call through `<Pascal>Service` and `box_<snake>_host_ops`, on all platforms.
    pub contract: Option<String>,
    /// Declared module methods in source order.
    pub methods: Vec<HybridMethodSpec>,
    /// Declared module push events in source order.
    pub events: Vec<HybridEventSpec>,
    /// Optional documentation comment from the spec source.
    pub doc: Option<String>,
    /// Optional explicit fixed interface ID override (e.g. `interface_id = 1` for core engine
    /// interfaces `NV_IFACE_SURFACE..NV_IFACE_DEV`). When `None`, defaults to deterministic
    /// XXH64 ID `>= 0x1000_0000`.
    pub explicit_interface_id: Option<InterfaceId>,
    /// Optional explicit C vtable struct name (e.g. `"NvSurfaceApi"`, `binding = "vtable"` only).
    pub c_name: Option<String>,
}

impl Default for HybridModuleSpec {
    fn default() -> Self {
        Self {
            name: String::new(),
            trait_name: String::new(),
            binding: HybridBinding::Direct,
            implementation: HybridImpl::Rust,
            emit_wire: true,
            stateless: false,
            surface_scoped: false,
            web_config: None,
            contract: None,
            methods: Vec::new(),
            events: Vec::new(),
            doc: None,
            explicit_interface_id: None,
            c_name: None,
        }
    }
}

impl HybridModuleSpec {
    /// Interface ID: returns `explicit_interface_id` when set, otherwise a deterministic ID
    /// in the reserved hybrid range (`>= 0x1000_0000`).
    pub fn interface_id(&self) -> InterfaceId {
        self.explicit_interface_id
            .unwrap_or_else(|| compute_hybrid_interface_id("module", &self.name))
    }

    /// True iff at least one method on this module is `#[batchable]`.
    #[inline]
    pub fn has_batchable(&self) -> bool {
        self.methods.iter().any(|m| m.batchable)
    }

    /// True iff at least one `#[batchable]` method on this module returns a non-void value.
    #[inline]
    pub fn has_batch_replies(&self) -> bool {
        self.methods
            .iter()
            .any(|m| m.batchable && !matches!(m.ok_type(), HybridType::Void))
    }

    /// Deterministic XXH64 schema hash covering this module's binding, implementation, methods,
    /// events, and all transitively referenced structs and enums.
    pub fn schema_hash(&self, file: &HybridFileSpec) -> u64 {
        let mut h = Xxh64Hasher::new(0);
        hash_str(&mut h, "nv.hybrid.module.v2");
        hash_str(&mut h, &self.name);
        hash_str(&mut h, self.binding.as_str());
        hash_str(&mut h, self.implementation.as_str());
        h.update(&[u8::from(self.stateless)]);
        if self.surface_scoped {
            hash_str(&mut h, "surface_scoped");
        }
        if let Some(id) = self.explicit_interface_id {
            hash_str(&mut h, "iface_id");
            h.update(&id.raw().to_le_bytes());
        }
        let mut ref_structs = BTreeSet::new();
        let mut ref_enums = BTreeSet::new();
        for m in &self.methods {
            hash_method(&mut h, m, &mut ref_structs, &mut ref_enums);
        }
        if self.has_batch_replies() {
            hash_str(&mut h, "batch_replies");
        }
        for ev in &self.events {
            hash_str(&mut h, "event");
            hash_str(&mut h, &ev.name);
            h.update(&[u8::from(ev.retained)]);
            for param in &ev.params {
                hash_str(&mut h, &param.name);
                hash_str(&mut h, &param.ty.canonical_signature());
                param.ty.collect_refs(&mut ref_structs, &mut ref_enums);
            }
        }
        hash_transitive_types(&mut h, file, ref_structs, ref_enums);
        h.digest()
    }
}

/// Nitro-style native view component declared with `#[nv_hybrid_view(name = "...")]`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct HybridViewSpec {
    /// Logical PascalCase view component name (from `name = "..."`).
    pub name: String,
    /// Original Rust trait identifier in the spec source.
    pub trait_name: String,
    /// Binding transport (`vtable` or `direct`).
    pub binding: HybridBinding,
    /// Declared `#[prop]` properties in source order.
    pub props: Vec<HybridPropSpec>,
    /// Declared `#[event]` callbacks in source order.
    pub events: Vec<HybridEventSpec>,
    /// Declared imperative `#[method]` commands in source order.
    pub methods: Vec<HybridMethodSpec>,
    /// Optional documentation comment from the spec source.
    pub doc: Option<String>,
    /// Optional explicit fixed interface ID override. Defaults to deterministic XXH64 ID
    /// `>= 0x1000_0000` when `None`.
    pub explicit_interface_id: Option<InterfaceId>,
    /// Optional explicit C entry-point symbol (`#[nv_hybrid_view(symbol = "...")]`).
    /// Defaults to `"nv_get_interface"` for single-view specs or `"nv_get_interface_<snake>"`
    /// when a spec file exports multiple views.
    pub symbol: Option<String>,
}

