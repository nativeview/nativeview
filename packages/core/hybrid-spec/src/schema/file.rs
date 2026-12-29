use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use nativeview_hash::Xxh64Hasher;

use super::hash::{
    expand_transitive_refs, hash_alias, hash_enum, hash_method, hash_str, hash_struct,
    hash_tagged_enum, hash_transitive_types,
};
use super::*;

/// Complete parsed or programmatically constructed Hybrid FFI specification file.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct HybridFileSpec {
    /// Optional logical namespace (e.g. `"clipboard"` or `"io.github.nativeview.media"`).
    pub namespace: Option<String>,
    /// Declared `#[nv_hybrid_const]` numeric constants.
    pub consts: Vec<HybridConstSpec>,
    /// Declared `#[nv_hybrid_alias]` opaque handle or typedef aliases.
    pub aliases: Vec<HybridAliasSpec>,
    /// Declared `#[nv_hybrid_enum]` C-ABI enums.
    pub enums: Vec<HybridEnumSpec>,
    /// Declared `#[nv_hybrid_tagged_enum]` algebraic tagged unions (EXT-5).
    pub tagged_enums: Vec<HybridTaggedEnumSpec>,
    /// Declared `#[nv_hybrid_struct]` and `#[nv_hybrid_union]` record types.
    pub structs: Vec<HybridStructSpec>,
    /// Declared `#[nv_hybrid_module]` capability service contracts.
    pub modules: Vec<HybridModuleSpec>,
    /// Declared `#[nv_hybrid_view]` native view component contracts.
    pub views: Vec<HybridViewSpec>,
    /// Declared standalone C-ABI functions (`extern "C" fn`).
    pub c_functions: Vec<HybridMethodSpec>,
}

impl HybridFileSpec {
    /// Rewrites `Struct(name)` references that name a declared enum into `Enum(name)`, a declared
    /// tagged enum into `TaggedEnum(name)`, and a declared alias into `Handle(name)`. Frontends
    /// call it once every declaration is known, since a type can be used before it is declared.
    pub(crate) fn resolve_named_types(&mut self) {
        let Self {
            consts,
            aliases,
            enums,
            tagged_enums,
            structs,
            modules,
            views,
            c_functions,
            ..
        } = self;
        if enums.is_empty() && tagged_enums.is_empty() && aliases.is_empty() {
            return;
        }
        let enum_names: BTreeSet<&str> = enums.iter().map(|e| e.name.as_str()).collect();
        let tagged_names: BTreeSet<String> = tagged_enums.iter().map(|e| e.name.clone()).collect();
        let alias_names: BTreeSet<String> = aliases.iter().map(|a| a.name.clone()).collect();
        let rewrite =
            |ty: &mut HybridType| rewrite_named_type(ty, &enum_names, &tagged_names, &alias_names);
        consts.iter_mut().for_each(|c| rewrite(&mut c.ty));
        aliases.iter_mut().for_each(|a| rewrite(&mut a.target));
        for te in tagged_enums.iter_mut() {
            for v in &mut te.variants {
                match &mut v.fields {
                    HybridTaggedVariantFields::Unit => {}
                    HybridTaggedVariantFields::Tuple(tys) => tys.iter_mut().for_each(rewrite),
                    HybridTaggedVariantFields::Struct(fields) => {
                        fields.iter_mut().for_each(|f| rewrite(&mut f.ty))
                    }
                }
            }
        }
        for f in structs.iter_mut().flat_map(|s| s.fields.iter_mut()) {
            rewrite(&mut f.ty);
        }
        for m in modules.iter_mut() {
            for p in m.events.iter_mut().flat_map(|e| e.params.iter_mut()) {
                rewrite(&mut p.ty);
            }
            for method in &mut m.methods {
                method.params.iter_mut().for_each(|p| rewrite(&mut p.ty));
                rewrite(&mut method.return_type);
            }
        }
        for v in views.iter_mut() {
            v.props.iter_mut().for_each(|p| rewrite(&mut p.ty));
            for p in v.events.iter_mut().flat_map(|e| e.params.iter_mut()) {
                rewrite(&mut p.ty);
            }
            for m in &mut v.methods {
                m.params.iter_mut().for_each(|p| rewrite(&mut p.ty));
                rewrite(&mut m.return_type);
            }
        }
        for m in c_functions.iter_mut() {
            m.params.iter_mut().for_each(|p| rewrite(&mut p.ty));
            rewrite(&mut m.return_type);
        }
    }

    /// Looks up a declared struct or union by exact name.
    pub fn find_struct(&self, name: &str) -> Option<&HybridStructSpec> {
        self.structs.iter().find(|s| s.name == name)
    }

    /// Looks up a declared enum by exact name.
    pub fn find_enum(&self, name: &str) -> Option<&HybridEnumSpec> {
        self.enums.iter().find(|e| e.name == name)
    }

    /// Looks up a declared tagged enum by exact name.
    pub fn find_tagged_enum(&self, name: &str) -> Option<&HybridTaggedEnumSpec> {
        self.tagged_enums.iter().find(|e| e.name == name)
    }

    /// Looks up a declared alias/handle by exact name.
    pub fn find_alias(&self, name: &str) -> Option<&HybridAliasSpec> {
        self.aliases.iter().find(|a| a.name == name)
    }

    /// True iff `name` is a declared serializable `u64` handle alias (`EXT-4`).
    #[inline]
    pub fn is_serializable_handle(&self, name: &str) -> bool {
        self.find_alias(name)
            .is_some_and(HybridAliasSpec::is_serializable_handle)
    }

    /// Iterates over all declared serializable `u64` handle aliases (`EXT-4`).
    pub fn serializable_handles(&self) -> impl Iterator<Item = &HybridAliasSpec> {
        self.aliases.iter().filter(|a| a.is_serializable_handle())
    }

    /// True when tagged enum `name` needs `indirect` in Swift (contains `Box<T>` or recursively
    /// references itself directly or through structs/options/boxes).
    pub fn is_recursive_tagged_enum(&self, name: &str) -> bool {
        fn has_box(ty: &HybridType) -> bool {
            match ty {
                HybridType::Box(_) => true,
                HybridType::Optional(inner)
                | HybridType::Vec(inner)
                | HybridType::FixedArray { elem: inner, .. } => has_box(inner),
                _ => false,
            }
        }
        fn reaches_target<'a>(
            file: &'a HybridFileSpec,
            ty: &'a HybridType,
            target: &str,
            visited: &mut BTreeSet<&'a str>,
        ) -> bool {
            match ty {
                HybridType::TaggedEnum(n) => {
                    if n == target {
                        return true;
                    }
                    if !visited.insert(n.as_str()) {
                        return false;
                    }
                    file.find_tagged_enum(n).is_some_and(|te| {
                        te.variants.iter().any(|v| {
                            v.field_types()
                                .into_iter()
                                .any(|ft| reaches_target(file, ft, target, visited))
                        })
                    })
                }
                HybridType::Struct(n) => {
                    if !visited.insert(n.as_str()) {
                        return false;
                    }
                    file.find_struct(n).is_some_and(|s| {
                        s.fields
                            .iter()
                            .any(|f| reaches_target(file, &f.ty, target, visited))
                    })
                }
                HybridType::Box(inner)
                | HybridType::Optional(inner)
                | HybridType::FixedArray { elem: inner, .. } => {
                    reaches_target(file, inner, target, visited)
                }
                // `Vec<T>` is heap-allocated in Swift (`[T]`) and breaks value recursion on its own.
                _ => false,
            }
        }
        let Some(te) = self.find_tagged_enum(name) else {
            return false;
        };
        te.variants.iter().any(|v| {
            v.field_types().into_iter().any(|ft| {
                has_box(ft) || reaches_target(self, ft, name, &mut BTreeSet::new())
            })
        })
    }

    /// PascalCase stem used for generated filenames (`<Stem>HybridAbi.h`, `<Stem>HybridSpec.swift`, etc.).
    pub fn stem_pascal(&self) -> String {
        if let Some(ns) = &self.namespace
            && !ns.trim().is_empty()
        {
            let tail = ns.rsplit('.').next().unwrap_or(ns);
            return to_pascal_case(tail);
        }
        if let Some(m) = self.modules.first() {
            return to_pascal_case(&m.name);
        }
        if let Some(v) = self.views.first() {
            return to_pascal_case(&v.name);
        }
        if let Some(s) = self.structs.first() {
            return to_pascal_case(&s.name);
        }
        if let Some(e) = self.enums.first() {
            return to_pascal_case(&e.name);
        }
        if let Some(te) = self.tagged_enums.first() {
            return to_pascal_case(&te.name);
        }
        "Nv".to_string()
    }

    /// snake_case stem used for Rust/Dart/TS generated filenames (`<stem>_hybrid.rs`, etc.).
    pub fn stem_snake(&self) -> String {
        to_snake_case(&self.stem_pascal())
    }

    /// Java/Kotlin package name derived from `namespace`.
    /// Dotted namespaces (e.g. `"io.github.nativeview.components"`) are kept verbatim; single-segment
    /// namespaces (e.g. `"acme_media"`) are scoped under `"io.github.nativeview.<snake>"`; omitted namespaces
    /// default to `"io.github.nativeview.components"`.
    pub fn android_package(&self) -> String {
        match self.namespace.as_deref().map(str::trim) {
            Some(ns) if !ns.is_empty() && ns.contains('.') => ns.to_owned(),
            Some(ns) if !ns.is_empty() => format!("io.github.nativeview.{}", to_snake_case(ns)),
            _ => "io.github.nativeview.components".to_owned(),
        }
    }

    /// Deterministic file-wide 64-bit schema hash covering all items in order.
    pub fn file_schema_hash(&self) -> u64 {
        let mut h = Xxh64Hasher::new(0);
        hash_str(&mut h, "nv.hybrid.file.v1");
        for c in &self.consts {
            hash_str(&mut h, "const");
            hash_str(&mut h, &c.name);
            hash_str(&mut h, &c.ty.canonical_signature());
            h.update(&c.value.to_le_bytes());
        }
        for a in &self.aliases {
            hash_alias(&mut h, a);
        }
        for e in &self.enums {
            hash_enum(&mut h, e);
        }
        for te in &self.tagged_enums {
            hash_tagged_enum(&mut h, te);
        }
        for s in &self.structs {
            hash_struct(&mut h, s);
        }
        for m in &self.modules {
            h.update(&m.schema_hash(self).to_le_bytes());
        }
        for v in &self.views {
            h.update(&v.schema_hash(self).to_le_bytes());
        }
        for f in &self.c_functions {
            let mut rs = BTreeSet::new();
            let mut re = BTreeSet::new();
            let mut rt = BTreeSet::new();
            let mut rh = BTreeSet::new();
            hash_method(&mut h, f, &mut rs, &mut re, &mut rt, &mut rh);
        }
        h.digest()
    }

    /// Returns all structs in topological dependency order (dependencies emitted before dependents
    /// so C11/C++20 structs that embed POD structs by value always compile cleanly).
    pub fn structs_topological(&self) -> Vec<&HybridStructSpec> {
        let mut result = Vec::with_capacity(self.structs.len());
        let mut visited = BTreeSet::new();
        for s in &self.structs {
            self.visit_struct_topo(s, &mut visited, &mut result);
        }
        result
    }

    fn visit_struct_topo<'a>(
        &'a self,
        s: &'a HybridStructSpec,
        visited: &mut BTreeSet<&'a str>,
        out: &mut Vec<&'a HybridStructSpec>,
    ) {
        if !visited.insert(s.name.as_str()) {
            return;
        }
        for f in &s.fields {
            // A struct held by value, in an option, a `Vec`, or a `[T; N]` must be complete first.
            let mut ty = &f.ty;
            while let HybridType::Optional(inner)
            | HybridType::Vec(inner)
            | HybridType::FixedArray { elem: inner, .. } = ty
            {
                ty = inner;
            }
            if let HybridType::Struct(dep) = ty
                && let Some(dep_spec) = self.find_struct(dep)
            {
                self.visit_struct_topo(dep_spec, visited, out);
            }
        }
        out.push(s);
    }

    /// Every `(suffix, inner)` use of a C option `NvHybridOpt<suffix>`: an `Option<T>` of a POD
    /// `T` as a parameter, return, or `Result` ok type of a method in `scope`. Two uses may share a
    /// suffix; validation rejects two different `inner`s on one suffix.
    pub fn pod_option_uses(
        &self,
        scope: PodOptionScope,
    ) -> impl Iterator<Item = (Cow<'static, str>, &HybridType)> + '_ {
        let interfaces = self.modules.iter().map(|m| &m.methods).chain(self.views.iter().map(|v| &v.methods));
        let c_functions = match scope {
            PodOptionScope::Interfaces => &self.c_functions[..0],
            PodOptionScope::WithCFunctions => &self.c_functions[..],
        };
        interfaces
            .flatten()
            .chain(c_functions)
            .flat_map(|method| method.params.iter().map(|p| &p.ty).chain([&method.return_type]))
            .filter_map(|ty| {
                let ty = match ty {
                    HybridType::Result { ok, .. } => ok,
                    other => other,
                };
                let HybridType::Optional(inner) = ty else { return None };
                Some((inner.pod_opt_suffix_for(self)?, inner.as_ref()))
            })
    }

    /// The distinct C options `NvHybridOpt<suffix>` of `scope`, by suffix.
    pub fn collect_pod_option_types(&self, scope: PodOptionScope) -> Vec<(Cow<'static, str>, HybridType)> {
        let mut by_suffix: BTreeMap<Cow<'static, str>, HybridType> = BTreeMap::new();
        for (suffix, inner) in self.pod_option_uses(scope) {
            by_suffix.entry(suffix).or_insert_with(|| inner.clone());
        }
        by_suffix.into_iter().collect()
    }
}

/// Which signatures carry C options: Dart, Rust, Swift, TS, and Kotlin bind only modules and views;
/// the C header also declares the static C functions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PodOptionScope {
    /// Collect POD option wrappers from module and view methods only.
    Interfaces,
    /// Collect POD option wrappers from module methods, view methods, and standalone C functions.
    WithCFunctions,
}

impl HybridViewSpec {
    /// Deterministic XXH64 interface ID in the hybrid range (`>= 0x1000_0000`).
    pub fn interface_id(&self) -> InterfaceId {
        compute_hybrid_interface_id("view", &self.name)
    }

    /// Deterministic, collision-free C vtable entry-point symbol for exporting this view.
    ///
    /// Uses `symbol` if explicitly provided; otherwise `"nv_get_interface"` when `file` declares
    /// at most one view, or `"nv_get_interface_<snake_name>"` when `file` declares multiple views.
    pub fn vtable_symbol(&self, file: &HybridFileSpec) -> String {
        if let Some(sym) = self.symbol.as_deref().filter(|s| !s.is_empty()) {
            return sym.to_owned();
        }
        if file.views.len() <= 1 {
            "nv_get_interface".to_owned()
        } else {
            format!("nv_get_interface_{}", to_snake_case(&self.name))
        }
    }

    /// Collects all transitively referenced enums (in declaration order) and structs (in
    /// topological dependency order) reachable from this view's props, events, and methods.
    pub fn referenced_types<'a>(
        &self,
        file: &'a HybridFileSpec,
    ) -> (Vec<&'a HybridEnumSpec>, Vec<&'a HybridStructSpec>) {
        let mut pending_structs = BTreeSet::new();
        let mut seen_enums = BTreeSet::new();
        for p in &self.props {
            p.ty.collect_refs(&mut pending_structs, &mut seen_enums);
        }
        for ev in &self.events {
            for param in &ev.params {
                param.ty.collect_refs(&mut pending_structs, &mut seen_enums);
            }
        }
        for m in &self.methods {
            for param in &m.params {
                param.ty.collect_refs(&mut pending_structs, &mut seen_enums);
            }
            m.return_type
                .collect_refs(&mut pending_structs, &mut seen_enums);
        }
        let (seen_structs, seen_enums, _, _) = expand_transitive_refs(
            file,
            pending_structs,
            seen_enums,
            BTreeSet::new(),
            BTreeSet::new(),
        );
        let enums = file
            .enums
            .iter()
            .filter(|e| seen_enums.contains(e.name.as_str()))
            .collect();
        let structs = file
            .structs_topological()
            .into_iter()
            .filter(|s| seen_structs.contains(s.name.as_str()))
            .collect();
        (enums, structs)
    }

    /// Deterministic XXH64 schema hash covering this view's props, events, methods,
    /// and all transitively referenced structs and enums.
    pub fn schema_hash(&self, file: &HybridFileSpec) -> u64 {
        let mut h = Xxh64Hasher::new(0);
        hash_str(&mut h, "nv.hybrid.view.v2");
        hash_str(&mut h, &self.name);
        hash_str(&mut h, HybridBinding::Direct.as_str());
        if let Some(sym) = &self.symbol {
            hash_str(&mut h, "symbol");
            hash_str(&mut h, sym);
        }
        let mut ref_structs = BTreeSet::new();
        let mut ref_enums = BTreeSet::new();
        let mut ref_tagged = BTreeSet::new();
        let mut ref_handles = BTreeSet::new();
        for p in &self.props {
            hash_str(&mut h, "prop");
            hash_str(&mut h, &p.name);
            hash_str(&mut h, &p.ty.canonical_signature());
            if let Some(def) = &p.default_value {
                hash_str(&mut h, &def.canonical_signature());
            }
            p.ty.collect_all_refs(&mut ref_structs, &mut ref_enums, &mut ref_tagged, &mut ref_handles);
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
        hash_transitive_types(&mut h, file, ref_structs, ref_enums, ref_tagged, ref_handles);
        h.digest()
    }
}

fn rewrite_named_type(
    ty: &mut HybridType,
    enums: &BTreeSet<&str>,
    tagged_enums: &BTreeSet<String>,
    aliases: &BTreeSet<String>,
) {
    match ty {
        HybridType::Struct(name) if enums.contains(name.as_str()) => {
            *ty = HybridType::Enum(std::mem::take(name))
        }
        HybridType::Struct(name) if tagged_enums.contains(name) => {
            *ty = HybridType::TaggedEnum(std::mem::take(name))
        }
        HybridType::Struct(name) if aliases.contains(name) => {
            *ty = HybridType::Handle(std::mem::take(name))
        }
        HybridType::Optional(inner)
        | HybridType::Vec(inner)
        | HybridType::Box(inner)
        | HybridType::ConstPtr(inner)
        | HybridType::MutPtr(inner)
        | HybridType::FixedArray { elem: inner, .. } => {
            rewrite_named_type(inner, enums, tagged_enums, aliases)
        }
        HybridType::Result { ok, err } => {
            rewrite_named_type(ok, enums, tagged_enums, aliases);
            rewrite_named_type(err, enums, tagged_enums, aliases);
        }
        _ => {}
    }
}
