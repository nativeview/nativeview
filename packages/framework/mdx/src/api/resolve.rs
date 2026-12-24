//! Symbol resolution over [`ApiIndex`]: inline code spans, `Type::member` paths, unqualified
//! members (scoped by [`ApiScope`]), and full-text API search.

use std::ops::ControlFlow;

use crate::api::code_refs::CodeRef;
use crate::api::{
    ApiCrate, ApiIndex, ApiItem, ApiItemKind, ApiLanguage, ApiMember, ApiMemberKind, ApiScope,
};

/// Resolved API link pointing at a documented item (or a specific member anchor).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedApiLink<'a> {
    /// Owning crate metadata.
    pub krate: &'a ApiCrate,
    /// Target top-level API item.
    pub item: &'a ApiItem,
    /// Index of [`Self::item`] in [`ApiIndex::items`].
    pub item_idx: usize,
    /// Member when the reference named `Type::member`, `value.method()`, or a scoped member.
    pub member: Option<&'a ApiMember>,
    /// Canonical content route (e.g. `"/api/nativeview-view/macro.view"`).
    pub route: String,
    /// Optional heading anchor inside `route` (e.g. `"method.take_photo"`).
    pub anchor: Option<String>,
    /// Formatted Rust signature to display in quick-doc hover cards.
    pub signature: &'a str,
    /// Concise doc summary to display in quick-doc hover cards.
    pub summary: &'a str,
    /// Qualified Rust path shown in the hover card header.
    pub display_path: String,
}

/// What an unqualified name must resolve to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Want {
    /// Any item kind (inline prose code).
    Any,
    /// A macro (`name!`).
    Macro,
    /// A free function (`name(`), falling back to other kinds only for `Any`-style prose.
    Function,
    /// A type-like item (`Struct`, `Enum`, `Trait`, `TypeAlias`, or an `ALL_CAPS` constant).
    Type,
}

impl Want {
    fn accepts(self, item: &ApiItem) -> bool {
        match self {
            Self::Any => true,
            Self::Macro => item.kind == ApiItemKind::Macro,
            Self::Function => item.kind == ApiItemKind::Function,
            Self::Type => matches!(
                item.kind,
                ApiItemKind::Struct
                    | ApiItemKind::Class
                    | ApiItemKind::Enum
                    | ApiItemKind::Trait
                    | ApiItemKind::Interface
                    | ApiItemKind::TypeAlias
                    | ApiItemKind::Constant
            ),
        }
    }
}

/// Canonical crate priority when multiple workspace crates re-export the same unqualified symbol.
const CANONICAL_CRATE_PRIORITY: &[&str] = &[
    "nativeview-view",
    "nativeview-app",
    "nativeview-ui",
    "nativeview-reactive",
    "nativeview-style",
    "nativeview-store",
    "nativeview-tables",
    "nativeview-abi",
    "nativeview",
];

/// Generic keywords, stdlib types, and common words that must never be auto-linked as API items.
pub(crate) const IGNORED_IDENTIFIERS: &[&str] = &[
    "true", "false", "self", "Self", "crate", "super", "pub", "fn", "let", "mut", "ref", "impl",
    "trait", "struct", "enum", "mod", "use", "type", "const", "static", "async", "await", "move",
    "where", "match", "if", "else", "for", "in", "loop", "while", "return", "break", "continue",
    "dyn", "as", "unsafe", "extern", "Option", "Result", "Some", "None", "Ok", "Err", "Vec",
    "String", "Box", "Arc", "Rc", "str", "bool", "usize", "isize", "u8", "u16", "u32", "u64",
    "u128", "i8", "i16", "i32", "i64", "i128", "f32", "f64", "char", "spec", "native", "serde",
    "default", "main", "lib", "docs", "test", "tests", "build", "check", "dev", "index", "src",
    "out", "id", "name", "fit", "width", "height", "new", "clone", "from", "into", "get", "set",
];

/// Additional non-Rust keywords, primitives, and common namespaces never auto-linked as API items.
const EXTRA_IGNORED_IDENTIFIERS: &[&str] = &[
    "var", "val", "fun", "func", "function", "class", "interface", "protocol", "final", "override",
    "public", "private", "protected", "internal", "open", "abstract", "sealed", "data", "object",
    "companion", "suspend", "inline", "lateinit", "import", "export", "package", "namespace",
    "using", "typedef", "typename", "template", "virtual", "explicit", "constexpr", "noexcept",
    "nullptr", "null", "nil", "undefined", "void", "this", "auto", "try", "catch", "finally",
    "throw", "throws", "rethrows", "guard", "switch", "case", "when", "do", "yield", "extends",
    "implements", "with", "mixin", "extension", "actor", "typealias", "readonly", "keyof",
    "typeof", "instanceof", "delete", "int", "double", "float", "long", "short", "byte", "boolean",
    "number", "string", "any", "unknown", "never", "dynamic", "num", "it", "std", "nv", "hybrid",
];

pub(crate) fn is_ignored_identifier(lang: ApiLanguage, ident: &str) -> bool {
    IGNORED_IDENTIFIERS.contains(&ident)
        || (lang != ApiLanguage::Rust && EXTRA_IGNORED_IDENTIFIERS.contains(&ident))
}

impl ApiIndex {
    /// Resolve an inline code span (such as `"view!"`, `"use_direct_host()"`,
    /// `"CameraPreviewTable"`, `"DirectCameraClient::take_photo"`, `"take_photo"`,
    /// `"client.list_devices()"`, `"&[CameraDeviceInfo]"`, or
    /// `"nativeview_camera::CameraResizeMode"`) to its documented API target.
    ///
    /// `scope` names the page's crate (resolved first) and the types the page works with, which
    /// pick the owner of unqualified members such as `take_photo`.
    #[must_use]
    pub fn resolve_inline_code(
        &self,
        raw_code: &str,
        scope: &ApiScope,
    ) -> Option<ResolvedApiLink<'_>> {
        self.resolve_inline_code_with(raw_code, scope, &|code, scope| {
            self.resolve_code_refs(code, scope)
        })
    }

    /// [`Self::resolve_inline_code`] with `code_refs` analyzing expressions.
    pub(crate) fn resolve_inline_code_with<'a>(
        &'a self,
        raw_code: &str,
        scope: &ApiScope,
        code_refs: &dyn Fn(&str, &ApiScope) -> Vec<CodeRef<'a>>,
    ) -> Option<ResolvedApiLink<'a>> {
        let trimmed = raw_code.trim();
        match self.resolve_inline_path(trimmed, scope) {
            ControlFlow::Break(link) => return link,
            ControlFlow::Continue(()) => {}
        }
        // Expressions and type expressions (`client.cancel(req_id)`, `Option<CameraFormatInfo>`,
        // `Ok(CameraPermissionState::Granted)`): link the chip to its primary symbol, the first
        // call, else the first type.
        let mut first_type = None;
        for link in code_refs(trimmed, scope)
            .into_iter()
            .filter_map(|r| r.target.into_api())
        {
            let is_call = link.member.is_some_and(|m| m.kind == ApiMemberKind::Method)
                || matches!(link.item.kind, ApiItemKind::Function | ApiItemKind::Macro)
                    && link.member.is_none();
            if is_call {
                return Some(link);
            }
            first_type.get_or_insert(link);
        }
        first_type
    }

    /// Whether the trimmed inline `code` is an expression only the code analyzer can link.
    #[cfg(all(feature = "compile", not(target_arch = "wasm32")))]
    pub(crate) fn inline_needs_code_refs(&self, code: &str, scope: &ApiScope) -> bool {
        self.resolve_inline_path(code, scope).is_continue()
    }

    /// Resolves plain names and paths; continues when `trimmed` is a larger expression.
    fn resolve_inline_path(
        &self,
        trimmed: &str,
        scope: &ApiScope,
    ) -> ControlFlow<Option<ResolvedApiLink<'_>>> {
        if self.is_empty() || trimmed.is_empty() || trimmed.len() > 120 {
            return ControlFlow::Break(None);
        }
        if let Some(path) = parse_simple_path(trimmed, scope.language) {
            if let Some(link) = self.resolve_simple_path(&path, scope) {
                return ControlFlow::Break(Some(link));
            }
            if !path.has_args {
                return ControlFlow::Break(None);
            }
        }
        ControlFlow::Continue(())
    }

    fn resolve_simple_path(
        &self,
        path: &SimplePath<'_>,
        scope: &ApiScope,
    ) -> Option<ResolvedApiLink<'_>> {
        let want = if path.is_macro {
            Want::Macro
        } else if path.is_call {
            Want::Function
        } else {
            Want::Any
        };
        match path.segments.as_slice() {
            [ident] => {
                if is_ignored_identifier(scope.language, ident)
                    || (want == Want::Any && ident.len() < 3)
                {
                    return None;
                }
                let prose_want = if want == Want::Function {
                    Want::Any
                } else {
                    want
                };
                self.resolve_item(ident, prose_want, scope, path.is_call)
                    .or_else(|| {
                        (!path.is_macro)
                            .then(|| self.resolve_scoped_member(ident, path.is_call, scope))
                            .flatten()
                    })
            }
            [first, second] => {
                if let Some((cidx, _)) = self.crate_by_name(first) {
                    return self.resolve_in_crate(cidx, second, want, None, scope.language);
                }
                if let Some(owner) = self.resolve_item(first, Want::Type, scope, false) {
                    return self.resolve_member(
                        owner.item_idx,
                        second,
                        path.is_call.then_some(true),
                    );
                }
                // `module::item` inside the scope's crate.
                let (cidx, _) = self.crate_by_name(scope.preferred_crate.as_deref()?)?;
                self.resolve_in_crate(cidx, second, want, Some(first), scope.language)
            }
            [first, second, third] => {
                if let Some((cidx, _)) = self.crate_by_name(first) {
                    if let Some(owner) =
                        self.resolve_in_crate(cidx, second, Want::Type, None, scope.language)
                        && let Some(link) = self.resolve_member(owner.item_idx, third, None)
                    {
                        return Some(link);
                    }
                    return self.resolve_in_crate(cidx, third, want, Some(second), scope.language);
                }
                self.resolve_namespaced_path(&path.segments, want, path.is_call, scope)
            }
            segs if segs.len() > 3 => self.resolve_namespaced_path(segs, want, path.is_call, scope),
            _ => None,
        }
    }

    /// Resolves a qualified multi-segment path with leading namespace/package prefixes
    /// (e.g. `nv::hybrid::ClipboardClient`, `nv::hybrid::ClipboardFormat::Html`,
    /// `io.github.nativeview.hybrid.ClipboardClient`).
    fn resolve_namespaced_path(
        &self,
        segs: &[&str],
        want: Want,
        is_call: bool,
        scope: &ApiScope,
    ) -> Option<ResolvedApiLink<'_>> {
        let k = segs
            .iter()
            .position(|s| s.as_bytes()[0].is_ascii_uppercase())?;
        let item_name = segs[k];
        match &segs[k + 1..] {
            [] => self.resolve_item(item_name, want, scope, is_call),
            [member] => {
                let owner = self.resolve_item(item_name, Want::Type, scope, false)?;
                self.resolve_member(owner.item_idx, member, is_call.then_some(true))
            }
            _ => None,
        }
    }

    /// Resolve an unqualified type or trait name inside a rendered signature (`Struct`, `Class`,
    /// `Enum`, `Trait`, `Interface`, `TypeAlias`, `ALL_CAPS` constants), scoped to the scope's
    /// crate and language first.
    #[must_use]
    pub fn resolve_type_reference(
        &self,
        ident: &str,
        scope: &ApiScope,
    ) -> Option<ResolvedApiLink<'_>> {
        if ident.len() < 2
            || !ident.as_bytes()[0].is_ascii_uppercase()
            || !is_rust_ident(ident)
            || is_ignored_identifier(scope.language, ident)
        {
            return None;
        }
        self.resolve_item(ident, Want::Type, scope, false)
    }

    /// Infer the preferred crate Cargo name from a docs content route (e.g.
    /// `"/modules/camera/getting-started"` -> `Some("nativeview-camera")`).
    #[must_use]
    pub fn preferred_crate_for_route<'a>(&'a self, content_route: &str) -> Option<&'a str> {
        let trimmed = content_route.trim().trim_start_matches('/');
        if let Some(rest) = trimmed.strip_prefix("modules/") {
            let slug = rest.split('/').next().unwrap_or("");
            if !slug.is_empty()
                && let Some((_, krate)) = self.crate_by_name(&format!("nativeview-{slug}"))
            {
                return Some(krate.name.as_str());
            }
        }
        if let Some(rest) = trimmed.strip_prefix("api/") {
            let slug = rest.split('/').next().unwrap_or("");
            if let Some((_, krate)) = self.crate_by_name(slug) {
                return Some(krate.name.as_str());
            }
        }
        None
    }

    /// Resolve `name` among the items of crate `crate_idx` in `lang` (optionally inside `module`).
    pub(crate) fn resolve_in_crate(
        &self,
        crate_idx: usize,
        name: &str,
        want: Want,
        module: Option<&str>,
        lang: ApiLanguage,
    ) -> Option<ResolvedApiLink<'_>> {
        self.best_in_crate(crate_idx, name, want, module, want == Want::Function, lang)
            .map(|idx| self.build_link(idx, None))
    }

    /// Resolve an unqualified item name: the scope's crate first, then a unique or canonical
    /// match across all crates. `prefer_fn` ranks functions first among same-named items.
    pub(crate) fn resolve_item(
        &self,
        name: &str,
        want: Want,
        scope: &ApiScope,
        prefer_fn: bool,
    ) -> Option<ResolvedApiLink<'_>> {
        if let Some(pref) = scope.preferred_crate.as_deref()
            && let Some(cidx) = self.crate_idx(pref)
            && let Some(idx) = self.best_in_crate(cidx, name, want, None, prefer_fn, scope.language)
        {
            return Some(self.build_link(idx, None));
        }

        let mut matches: Vec<(usize, &ApiItem)> = self
            .items_named(name)
            .iter()
            .map(|&idx| (idx, &self.items[idx]))
            .filter(|(_, it)| it.language == scope.language && want.accepts(it))
            .collect();
        matches.sort_by_key(|(_, it)| {
            let cname = self.crates[usize::from(it.crate_idx)].name.as_str();
            let prio = CANONICAL_CRATE_PRIORITY
                .iter()
                .position(|&p| p == cname)
                .unwrap_or(usize::MAX);
            (prio, item_rank(it, prefer_fn))
        });
        let (top_idx, top) = *matches.first()?;
        let top_cname = self.crates[usize::from(top.crate_idx)].name.as_str();
        // Unique, canonical defining crate, or every match in one crate (root re-export + module).
        (CANONICAL_CRATE_PRIORITY.contains(&top_cname)
            || matches.iter().all(|(_, it)| it.crate_idx == top.crate_idx))
        .then(|| self.build_link(top_idx, None))
    }

    /// Best-ranked item `name` of crate `crate_idx` in `lang` (optionally inside `module`)
    /// accepted by `want`.
    fn best_in_crate(
        &self,
        crate_idx: usize,
        name: &str,
        want: Want,
        module: Option<&str>,
        prefer_fn: bool,
        lang: ApiLanguage,
    ) -> Option<usize> {
        self.items_named(name)
            .iter()
            .copied()
            .filter(|&idx| {
                let it = &self.items[idx];
                usize::from(it.crate_idx) == crate_idx
                    && it.language == lang
                    && want.accepts(it)
                    && module.is_none_or(|m| it.module_path == m)
            })
            .min_by_key(|&idx| item_rank(&self.items[idx], prefer_fn))
    }

    /// Resolve member `name` of item `owner_idx`; `method` restricts to methods (`Some(true)`) or
    /// non-methods (`Some(false)`).
    pub(crate) fn resolve_member(
        &self,
        owner_idx: usize,
        name: &str,
        method: Option<bool>,
    ) -> Option<ResolvedApiLink<'_>> {
        let owner = self.items.get(owner_idx)?;
        let member = owner.members.iter().position(|m| {
            m.name == name && method.is_none_or(|want| (m.kind == ApiMemberKind::Method) == want)
        })?;
        Some(self.build_link(owner_idx, Some(member)))
    }

    /// Resolve an unqualified member (`take_photo`, `has_flash`, `NotDetermined`) to its owner:
    /// the first type in `scope.types` that has it, else the single best-ranked owner in the
    /// scope's crate (production types before test doubles, structs and enums before traits;
    /// ambiguity resolves to nothing).
    pub(crate) fn resolve_scoped_member(
        &self,
        name: &str,
        method_only: bool,
        scope: &ApiScope,
    ) -> Option<ResolvedApiLink<'_>> {
        let method = method_only.then_some(true);
        if let Some(link) = scope
            .types
            .iter()
            .find_map(|&idx| self.resolve_member(idx, name, method))
        {
            return Some(link);
        }
        let crate_idx = scope
            .preferred_crate
            .as_deref()
            .and_then(|p| self.crate_idx(p));
        let mut owners: Vec<(usize, &ApiItem)> = self
            .member_owners(name)
            .iter()
            .map(|&idx| (idx, &self.items[idx]))
            .filter(|(_, it)| {
                it.language == scope.language
                    && crate_idx.is_none_or(|c| usize::from(it.crate_idx) == c)
                    && (!method_only
                        || it
                            .members
                            .iter()
                            .any(|m| m.name == name && m.kind == ApiMemberKind::Method))
            })
            .collect();
        // One owner per crate and name: a root re-export shadows its defining module's copy.
        owners.sort_by(|(_, a), (_, b)| {
            owner_rank(a)
                .cmp(&owner_rank(b))
                .then(a.crate_idx.cmp(&b.crate_idx))
                .then_with(|| a.name.cmp(&b.name))
                .then(
                    a.module_path
                        .is_empty()
                        .cmp(&b.module_path.is_empty())
                        .reverse(),
                )
        });
        owners.dedup_by(|b, a| a.1.crate_idx == b.1.crate_idx && a.1.name == b.1.name);
        let (best_idx, best) = *owners.first()?;
        let rank = owner_rank(best);
        let unique = owners
            .iter()
            .filter(|(_, it)| owner_rank(it) == rank)
            .count()
            == 1;
        unique
            .then(|| self.resolve_member(best_idx, name, method))
            .flatten()
    }

    pub(crate) fn build_link(
        &self,
        item_idx: usize,
        member_idx: Option<usize>,
    ) -> ResolvedApiLink<'_> {
        let item = &self.items[item_idx];
        let krate = &self.crates[usize::from(item.crate_idx)];
        let route = item.route(&krate.name);
        match member_idx.map(|m| &item.members[m]) {
            Some(m) => ResolvedApiLink {
                krate,
                item,
                item_idx,
                member: Some(m),
                route,
                anchor: Some(m.anchor_id()),
                signature: m.declaration(item.language),
                summary: if m.summary.is_empty() {
                    &item.summary
                } else {
                    &m.summary
                },
                display_path: format!(
                    "{}{}{}",
                    item.display_path(&krate.lib_name),
                    item.language.path_sep(),
                    m.name
                ),
            },
            None => ResolvedApiLink {
                krate,
                item,
                item_idx,
                member: None,
                route,
                anchor: None,
                signature: &item.signature,
                summary: &item.summary,
                display_path: item.display_path(&krate.lib_name),
            },
        }
    }
}

/// `name`, `name!`, `name()`, `name(args...)`, `a::b`, or `a::b::c(args...)` with plain
/// identifier segments.
struct SimplePath<'s> {
    segments: Vec<&'s str>,
    is_macro: bool,
    is_call: bool,
    has_args: bool,
}

fn parse_simple_path(code: &str, lang: ApiLanguage) -> Option<SimplePath<'_>> {
    let (rest, is_macro) = match (lang, code.strip_suffix('!')) {
        (ApiLanguage::Rust, Some(s)) => (s, true),
        _ => (code, false),
    };
    let (rest, is_call, has_args) = if !is_macro && rest.ends_with(')') {
        match strip_balanced_call_args(rest) {
            Some((head, non_empty_args)) => (head, true, non_empty_args),
            None => (rest, false, false),
        }
    } else {
        (rest, false, false)
    };
    let segments: Vec<&str> = rest.split(lang.path_sep()).collect();
    segments
        .iter()
        .all(|s| is_rust_ident(s))
        .then_some(SimplePath {
            segments,
            is_macro,
            is_call,
            has_args,
        })
}

/// Strips a balanced trailing `(...)` argument list from `s` (e.g. `"set_zoom(2.0)"` ->
/// `Some(("set_zoom", true))`, `"list_devices()"` -> `Some(("list_devices", false))`).
fn strip_balanced_call_args(s: &str) -> Option<(&str, bool)> {
    let bytes = s.as_bytes();
    if bytes.last() != Some(&b')') {
        return None;
    }
    let mut depth = 0usize;
    for (idx, &b) in bytes.iter().enumerate().rev() {
        match b {
            b')' => depth += 1,
            b'(' => {
                depth -= 1;
                if depth == 0 {
                    if idx == 0 {
                        return None;
                    }
                    let inner = s[idx + 1..s.len() - 1].trim();
                    return Some((&s[..idx], !inner.is_empty()));
                }
            }
            _ => {}
        }
    }
    None
}

/// Owner preference for unqualified members: production types before test doubles, then
/// concrete types before traits before the rest.
fn owner_rank(item: &ApiItem) -> (bool, u8) {
    let tier = match item.kind {
        ApiItemKind::Struct | ApiItemKind::Class | ApiItemKind::Enum => 0,
        ApiItemKind::Trait | ApiItemKind::Interface => 1,
        _ => 2,
    };
    (is_test_double(&item.name), tier)
}

/// Test doubles and in-memory backends (`MemoryCameraBackend`, `InMemoryStore`, `MockClock`,
/// `StubHost`, `FakeClient`): docs mention them beside the production type (`DirectCameraClient`)
/// but an unqualified `client.list_devices()` means the production one.
pub(crate) fn is_test_double(name: &str) -> bool {
    let prefixed = |prefix: &str| {
        name.strip_prefix(prefix)
            .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_uppercase()))
    };
    ["Mock", "Stub", "Fake", "InMemory"]
        .into_iter()
        .any(prefixed)
        || (prefixed("Memory") && name.ends_with("Backend"))
}

fn item_rank(item: &ApiItem, prefer_fn: bool) -> (u8, u8, usize) {
    let root_prio = u8::from(!item.module_path.is_empty());
    let kind_prio = if prefer_fn {
        match item.kind {
            ApiItemKind::Function => 0,
            ApiItemKind::Macro => 1,
            _ => 2,
        }
    } else {
        match item.kind {
            ApiItemKind::Struct
            | ApiItemKind::Class
            | ApiItemKind::Enum
            | ApiItemKind::Trait
            | ApiItemKind::Interface => 0,
            ApiItemKind::Function | ApiItemKind::Macro => 1,
            _ => 2,
        }
    };
    (root_prio, kind_prio, item.module_path.len())
}

pub(crate) fn is_rust_ident(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}
