//! Hybrid module, view, method, prop, and event IR descriptors.

use std::collections::BTreeSet;

use nativeview_hash::Xxh64Hasher;

use super::hash::{hash_method, hash_str, hash_transitive_types};
use super::{
    HybridBinding, HybridDefaultValue, HybridFileSpec, HybridImpl, HybridType, InterfaceId,
    compute_hybrid_interface_id,
};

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
    /// Binding transport (`direct`).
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
        }
    }
}

impl HybridModuleSpec {
    /// Deterministic XXH64 interface ID in the hybrid range (`>= 0x1000_0000`).
    pub fn interface_id(&self) -> InterfaceId {
        compute_hybrid_interface_id("module", &self.name)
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
        let mut ref_structs = BTreeSet::new();
        let mut ref_enums = BTreeSet::new();
        let mut ref_tagged = BTreeSet::new();
        let mut ref_handles = BTreeSet::new();
        for m in &self.methods {
            hash_method(
                &mut h,
                m,
                &mut ref_structs,
                &mut ref_enums,
                &mut ref_tagged,
                &mut ref_handles,
            );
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
                param.ty.collect_all_refs(
                    &mut ref_structs,
                    &mut ref_enums,
                    &mut ref_tagged,
                    &mut ref_handles,
                );
            }
        }
        hash_transitive_types(&mut h, file, ref_structs, ref_enums, ref_tagged, ref_handles);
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
    /// Declared `#[prop]` properties in source order.
    pub props: Vec<HybridPropSpec>,
    /// Declared `#[event]` callbacks in source order.
    pub events: Vec<HybridEventSpec>,
    /// Declared imperative `#[method]` commands in source order.
    pub methods: Vec<HybridMethodSpec>,
    /// Optional documentation comment from the spec source.
    pub doc: Option<String>,
    /// Optional explicit C entry-point symbol (`#[nv_hybrid_view(symbol = "...")]`).
    /// Defaults to `"nv_get_interface"` for single-view specs or `"nv_get_interface_<snake>"`
    /// when a spec file exports multiple views.
    pub symbol: Option<String>,
}
