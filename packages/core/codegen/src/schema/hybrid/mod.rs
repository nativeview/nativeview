//! Intermediate Representation (IR), deterministic XXH64 schema hashing, interface ID
//! assignment, and strict semantic validation for NVE's Nitro-inspired Rust-first Hybrid FFI
//! code generator.

mod file_spec;
mod types;
mod validate;

pub use file_spec::{HybridFileSpec, PodOptionScope};
pub(crate) use types::DefaultLiteral;
pub use types::{HybridDefaultValue, HybridType};

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::error::CodegenError;
use crate::naming::{to_pascal_case, to_snake_case};
pub(crate) use file_spec::hash_str;
use file_spec::{hash_method, hash_transitive_types};
use nve_abi::{InterfaceId, Key64, Xxh64Hasher};

/// Base interface ID for generated hybrid vtables (`>= 0x1000_0000`), keeping the low range
/// (`1..=4`) permanently reserved for core NVE interfaces (`NVE_IFACE_SURFACE..NVE_IFACE_DEV`).
pub const NVE_HYBRID_INTERFACE_ID_BASE: u32 = 0x1000_0000;

/// Bitmask for the 28-bit deterministic hash payload inside a hybrid `interface_id`.
pub const NVE_HYBRID_INTERFACE_ID_MASK: u32 = 0x0FFF_FFFF;

/// Current Hybrid FFI vtable ABI version stamped into every generated vtable (owned by the Rust
/// hybrid runtime, so generated C headers and Rust vtables can never disagree).
pub use nve_abi::hybrid::NVE_HYBRID_ABI_VERSION;

/// Computes a deterministic hybrid `interface_id >= 0x1000_0000` for a module or view.
pub fn compute_hybrid_interface_id(kind: &str, name: &str) -> InterfaceId {
    let mut h = Xxh64Hasher::new(0);
    h.update(b"nve.hybrid.iface.v1:");
    h.update(kind.as_bytes());
    h.update(b":");
    h.update(name.as_bytes());
    let k = Key64(h.digest());
    let folded = (k.lo() ^ k.hi()) & NVE_HYBRID_INTERFACE_ID_MASK;
    InterfaceId(NVE_HYBRID_INTERFACE_ID_BASE | folded)
}

/// Target languages emitted by the Hybrid FFI generator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HybridTarget {
    Rust,
    Cpp,
    Swift,
    Kotlin,
    Dart,
    TypeScript,
}

/// FFI binding mechanism for a hybrid module or view (`binding = "direct"` default, or `"vtable"`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HybridBinding {
    /// Direct C-ABI exports (`impl = "rust"`) or `NveMod<Name>HostOps` table (`impl = "host"`).
    #[default]
    Direct,
    /// Legacy `nve_get_interface` vtable with `NveBinValue` payloads.
    Vtable,
}

impl HybridBinding {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Direct => "direct",
            Self::Vtable => "vtable",
        }
    }
}

/// Which side implements a `binding = "direct"` module (`impl = "rust"` default, or `"host"`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HybridImpl {
    /// Rust implements the module trait; foreign hosts invoke direct `nve_mod_<snake>_*` C exports.
    #[default]
    Rust,
    /// Foreign or Rust host registers `NveMod<Name>HostOps`; Rust invokes it directly.
    Host,
}

impl HybridImpl {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Rust => "rust",
            Self::Host => "host",
        }
    }
}

impl HybridTarget {
    pub const ALL: &'static [Self] = &[
        Self::Rust,
        Self::Cpp,
        Self::Swift,
        Self::Kotlin,
        Self::Dart,
        Self::TypeScript,
    ];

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

fn default_true() -> bool {
    true
}

/// Named constant declared with `#[nve_hybrid_const] pub const ...`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HybridConstSpec {
    pub name: String,
    pub ty: HybridType,
    pub value: u64,
    #[serde(default)]
    pub hex: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc: Option<String>,
}

/// Opaque handle or typedef alias declared with `#[nve_hybrid_alias] pub type ... = ...;`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HybridAliasSpec {
    pub name: String,
    pub target: HybridType,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc: Option<String>,
}

/// One variant of a `#[repr(u8|u16|u32|i32)] #[nve_hybrid_enum]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HybridEnumVariant {
    pub name: String,
    pub value: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc: Option<String>,
}

/// C-ABI enum declared with `#[nve_hybrid_enum]`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct HybridEnumSpec {
    pub name: String,
    pub variants: Vec<HybridEnumVariant>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc: Option<String>,
    /// Optional explicit C enumerator prefix (e.g. `"NVE_OP_"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub c_prefix: Option<String>,
    /// Optional explicit Rust `#[repr(...)]` width (`"u8"`, `"u16"`, `"u32"`, `"i32"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repr: Option<String>,
    /// Optional fallback variant name for non-nullable Dart `fromCode(int)` decoding.
    #[serde(default, skip_serializing_if = "Option::is_none")]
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

/// Named field of a `#[nve_hybrid_struct]` or `#[nve_hybrid_union]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HybridFieldSpec {
    pub name: String,
    pub ty: HybridType,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc: Option<String>,
    /// Optional fixed byte offset across all targets (`#[offset(N)]` -> `NVE_STATIC_ASSERT`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<usize>,
    /// Optional fixed byte offset on 64-bit targets (`#[offset64(N)]` -> `sizeof(void*) != 8 || offsetof(...) == N`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset_64: Option<usize>,
}

/// Structured record declared with `#[nve_hybrid_struct]` or `#[nve_hybrid_union]`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct HybridStructSpec {
    pub name: String,
    pub fields: Vec<HybridFieldSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc: Option<String>,
    /// True when declared as `#[nve_hybrid_union] pub union ...`.
    #[serde(default)]
    pub is_union: bool,
    /// Optional explicit `#[repr(C, align(N))]` alignment descriptor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub align: Option<usize>,
    /// Optional exact target-independent byte size (`#[nve_hybrid_struct(size = N)]`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_size: Option<usize>,
    /// Optional exact 64-bit byte size (`#[nve_hybrid_struct(size_64 = N)]`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_size_64: Option<usize>,
    /// When true (`#[nve_hybrid_struct(default = false)]`), omit Rust `Default` derive/impl so
    /// the owning crate can supply a domain-specific `Default` implementation.
    #[serde(default)]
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
    /// and no field is a union, `NveModStatus`, `Result`, raw pointer, or handle).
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HybridParamSpec {
    pub name: String,
    pub ty: HybridType,
}

/// Method declared on a `HybridModuleSpec`, imperative `#[method]` on a `HybridViewSpec`, or C API function.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HybridMethodSpec {
    pub name: String,
    #[serde(default)]
    pub params: Vec<HybridParamSpec>,
    pub return_type: HybridType,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc: Option<String>,
    /// Whether the trait method takes a `self` receiver (`true` for instance methods, `false` for static/create fns).
    #[serde(default = "default_true")]
    pub has_self: bool,
    /// Whether this vtable or host-ops slot may be NULL (`#[optional]`).
    #[serde(default)]
    pub optional: bool,
    /// Whether this method is declared `async fn` (direct binding only; callback-based C ABI).
    #[serde(default)]
    pub is_async: bool,
    /// Whether this method is opted into `#[batchable]` command-buffer codegen (direct sync only).
    #[serde(default)]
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
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HybridPropSpec {
    pub name: String,
    pub ty: HybridType,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_value: Option<HybridDefaultValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc: Option<String>,
}

/// Typed event declared with `#[event]` or `#[event(retained)]` on a `HybridModuleSpec` or `HybridViewSpec`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HybridEventSpec {
    pub name: String,
    #[serde(default)]
    pub params: Vec<HybridParamSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc: Option<String>,
    /// When true (`#[event(retained)]`), the latest payload is retained by `DirectEventHub` and
    /// replayed automatically to newly attached or reloaded surfaces.
    #[serde(default)]
    pub retained: bool,
}

/// Nitro-style native module declared with `#[nve_hybrid_module(name = "...")]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HybridModuleSpec {
    pub name: String,
    pub trait_name: String,
    #[serde(default)]
    pub binding: HybridBinding,
    #[serde(default)]
    pub implementation: HybridImpl,
    #[serde(default = "default_true")]
    pub emit_wire: bool,
    #[serde(default)]
    pub stateless: bool,
    #[serde(default)]
    pub surface_scoped: bool,
    #[serde(default)]
    pub methods: Vec<HybridMethodSpec>,
    #[serde(default)]
    pub events: Vec<HybridEventSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc: Option<String>,
    /// Optional explicit fixed interface ID override (e.g. `interface_id = 1` for core engine
    /// interfaces `NVE_IFACE_SURFACE..NVE_IFACE_DEV`). When `None`, defaults to deterministic
    /// XXH64 ID `>= 0x1000_0000`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub explicit_interface_id: Option<InterfaceId>,
    /// Optional explicit C vtable struct name (e.g. `"NveSurfaceApi"`, `binding = "vtable"` only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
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
        hash_str(&mut h, "nve.hybrid.module.v2");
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

/// Nitro-style native view component declared with `#[nve_hybrid_view(name = "...")]`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct HybridViewSpec {
    pub name: String,
    pub trait_name: String,
    #[serde(default)]
    pub binding: HybridBinding,
    #[serde(default)]
    pub props: Vec<HybridPropSpec>,
    #[serde(default)]
    pub events: Vec<HybridEventSpec>,
    #[serde(default)]
    pub methods: Vec<HybridMethodSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc: Option<String>,
    /// Optional explicit fixed interface ID override. Defaults to deterministic XXH64 ID
    /// `>= 0x1000_0000` when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub explicit_interface_id: Option<InterfaceId>,
}

impl HybridViewSpec {
    /// Interface ID: returns `explicit_interface_id` when set, otherwise a deterministic ID
    /// in the reserved hybrid range (`>= 0x1000_0000`).
    pub fn interface_id(&self) -> InterfaceId {
        self.explicit_interface_id
            .unwrap_or_else(|| compute_hybrid_interface_id("view", &self.name))
    }

    /// Deterministic XXH64 schema hash covering this view's props, events, methods,
    /// and all transitively referenced structs and enums.
    pub fn schema_hash(&self, file: &HybridFileSpec) -> u64 {
        let mut h = Xxh64Hasher::new(0);
        hash_str(&mut h, "nve.hybrid.view.v2");
        hash_str(&mut h, &self.name);
        hash_str(&mut h, self.binding.as_str());
        if let Some(id) = self.explicit_interface_id {
            hash_str(&mut h, "iface_id");
            h.update(&id.raw().to_le_bytes());
        }
        let mut ref_structs = BTreeSet::new();
        let mut ref_enums = BTreeSet::new();
        for p in &self.props {
            hash_str(&mut h, "prop");
            hash_str(&mut h, &p.name);
            hash_str(&mut h, &p.ty.canonical_signature());
            if let Some(def) = &p.default_value {
                hash_str(&mut h, &def.canonical_signature());
            }
            p.ty.collect_refs(&mut ref_structs, &mut ref_enums);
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
        for m in &self.methods {
            hash_method(&mut h, m, &mut ref_structs, &mut ref_enums);
        }
        hash_transitive_types(&mut h, file, ref_structs, ref_enums);
        h.digest()
    }
}
