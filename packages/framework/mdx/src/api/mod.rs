//! Compact, `wasm32`-clean Rust API reference index (`api.nv-api`) shared between the build-time
//! rustdoc JSON extractor (`cargo nv docs api`) and `nativeview-docs` native API pages + inline
//! code auto-linking.

use nativeview_codec::NvCodec;

mod code_refs;
mod codec;
mod language;
mod lookup;
mod resolve;
mod rustdoc;
mod scope;
mod search;
mod shard;
mod stored;
#[cfg(test)]
mod tests;

pub use code_refs::{CodeRef, CodeRefTarget, LinkedRun, highlighted_source, overlay_code_refs};
#[cfg(feature = "compile")]
pub use code_refs::{rust_std_doc_url, std_doc_url};
pub use codec::{
    API_INDEX_FILE_NAME, API_INDEX_MAGIC, API_INDEX_VERSION, API_MANIFEST_FILE_NAME,
    ApiIndexError, api_crate_shard_path,
};
pub use language::ApiLanguage;
pub use lookup::is_valid_api_route;
pub use rustdoc::{extract_member_examples, member_prose_for_display, strip_member_examples_section};
pub use resolve::ResolvedApiLink;
pub use search::ApiSearchHit;
pub use scope::ApiScope;
pub use stored::StoredCodeRefs;

/// Kind of top-level public API item in an [`ApiIndex`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, NvCodec)]
pub enum ApiItemKind {
    /// Module or namespace (`mod`, `namespace`).
    Module = 0,
    /// Struct or value type (`struct`, `data class`).
    Struct = 1,
    /// Enum definition (`enum`).
    Enum = 2,
    /// Rust `trait` definition.
    Trait = 3,
    /// Free function (`fn`, `func`, `fun`, `function`).
    Function = 4,
    /// Declarative (`macro_rules!`) or procedural macro.
    Macro = 5,
    /// Type alias (`type`, `typealias`, `typedef`, `using`).
    TypeAlias = 6,
    /// Constant or static value (`const`, `static`, `let`, `val`).
    Constant = 7,
    /// Class definition (`class`).
    Class = 8,
    /// Interface or protocol definition (`protocol`, `interface`).
    Interface = 9,
}

impl ApiItemKind {
    /// All item kinds in canonical display order.
    pub const ALL: [Self; 10] = [
        Self::Macro,
        Self::Function,
        Self::Class,
        Self::Struct,
        Self::Enum,
        Self::Interface,
        Self::Trait,
        Self::TypeAlias,
        Self::Constant,
        Self::Module,
    ];

    /// Single-source metadata `(slug, singular label, plural label)` indexed by discriminant.
    const META: [(&'static str, &'static str, &'static str); 10] = [
        ("mod", "Module", "Modules"),
        ("struct", "Struct", "Structs"),
        ("enum", "Enum", "Enums"),
        ("trait", "Trait", "Traits"),
        ("fn", "Function", "Functions"),
        ("macro", "Macro", "Macros"),
        ("type", "Type Alias", "Type Aliases"),
        ("const", "Constant", "Constants"),
        ("class", "Class", "Classes"),
        ("interface", "Interface", "Interfaces"),
    ];

    /// URL filename prefix matching docs.rs conventions (`"struct"`, `"fn"`, `"class"`, ...).
    #[must_use]
    pub const fn slug(self) -> &'static str {
        Self::META[self as usize].0
    }

    /// Parse an [`ApiItemKind`] from its URL slug (`"struct"`, `"fn"`, `"class"`, ...).
    #[must_use]
    pub fn from_slug(slug: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.slug() == slug)
    }

    /// Singular human-readable label (e.g. `"Struct"`, `"Class"`, `"Function"`).
    #[must_use]
    pub const fn label(self) -> &'static str {
        Self::META[self as usize].1
    }

    /// Plural section heading used on crate overview pages and the API sidebar.
    #[must_use]
    pub const fn plural_label(self) -> &'static str {
        Self::META[self as usize].2
    }

    /// Language-idiomatic short badge text for this item kind.
    #[must_use]
    pub const fn badge_label_in(self, lang: ApiLanguage) -> &'static str {
        match (self, lang) {
            (Self::Interface, ApiLanguage::Swift) => "protocol",
            (Self::Function, ApiLanguage::Swift) => "func",
            (Self::Function, ApiLanguage::Kotlin) => "fun",
            (Self::Function, ApiLanguage::TypeScript) => "function",
            (Self::TypeAlias, ApiLanguage::Swift | ApiLanguage::Kotlin) => "typealias",
            (Self::TypeAlias, ApiLanguage::Dart) => "typedef",
            (Self::TypeAlias, ApiLanguage::Cpp) => "using",
            (Self::Constant, ApiLanguage::Swift) => "let",
            (Self::Constant, ApiLanguage::Kotlin) => "val",
            (Self::Module, ApiLanguage::Cpp) => "namespace",
            _ => self.slug(),
        }
    }

    /// Language-idiomatic plural section heading (e.g. `"Protocols"` for Swift interfaces).
    #[must_use]
    pub const fn plural_label_in(self, lang: ApiLanguage) -> &'static str {
        match (self, lang) {
            (Self::Interface, ApiLanguage::Swift) => "Protocols",
            (Self::Module, ApiLanguage::Cpp) => "Namespaces",
            _ => self.plural_label(),
        }
    }
}

/// Kind of child member documented under an [`ApiItem`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, NvCodec)]
pub enum ApiMemberKind {
    /// Public struct field.
    Field = 0,
    /// Public enum variant.
    Variant = 1,
    /// Inherent or trait method / associated function.
    Method = 2,
    /// Associated type on a trait.
    AssocType = 3,
    /// Associated constant on a struct, enum, or trait.
    AssocConst = 4,
}

impl ApiMemberKind {
    /// Anchor prefix matching docs.rs (`"field"`, `"variant"`, `"method"`, ...).
    #[must_use]
    pub const fn anchor_prefix(self) -> &'static str {
        match self {
            Self::Field => "field",
            Self::Variant => "variant",
            Self::Method => "method",
            Self::AssocType => "associatedtype",
            Self::AssocConst => "associatedconstant",
        }
    }

    /// Parses a docs.rs member anchor prefix (`"field"`, `"variant"`, `"method"`, ...).
    #[must_use]
    pub fn from_anchor_prefix(prefix: &str) -> Option<Self> {
        match prefix {
            "field" => Some(Self::Field),
            "variant" => Some(Self::Variant),
            "method" => Some(Self::Method),
            "associatedtype" => Some(Self::AssocType),
            "associatedconstant" => Some(Self::AssocConst),
            _ => None,
        }
    }

    /// Plural section heading on an API item page.
    #[must_use]
    pub const fn section_title(self) -> &'static str {
        match self {
            Self::Field => "Fields",
            Self::Variant => "Variants",
            Self::Method => "Methods",
            Self::AssocType => "Associated Types",
            Self::AssocConst => "Associated Constants",
        }
    }
}

/// One structured example extracted from a member's `# Examples` rustdoc section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiMemberExample {
    /// Optional short label or caption describing the example value or snippet.
    pub label: Option<String>,
    /// Example code snippet or concrete value (rustdoc hidden `# ` lines stripped).
    pub code: String,
    /// Optional syntax highlighting language tag (`Some("rust")`, `None` for bare value literals).
    pub language: Option<String>,
}

/// Single documented field, variant, method, or associated item inside an [`ApiItem`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiMember {
    /// Member kind (field, variant, method, associated type/const).
    pub kind: ApiMemberKind,
    /// Unqualified member name (e.g. `"take_photo"`, `"Cover"`, `"session_id"`).
    pub name: String,
    /// Formatted Rust signature line.
    pub signature: String,
    /// First-sentence plain summary for quick-doc popovers and compact lists.
    pub summary: String,
    /// Full rustdoc markdown documentation for this member.
    pub docs: String,
    /// Structured examples extracted from any `# Examples` / `# Example` section in [`Self::docs`].
    pub examples: Vec<ApiMemberExample>,
}

impl ApiMember {
    /// HTML heading anchor ID for this member (e.g. `"method.take_photo"`).
    #[must_use]
    pub fn anchor_id(&self) -> String {
        format!("{}.{}", self.kind.anchor_prefix(), self.name)
    }

    /// Declaration in `language` without leading Rust `pub ` visibility.
    #[must_use]
    pub fn declaration(&self, language: ApiLanguage) -> &str {
        let sig = self.signature.trim();
        match language {
            ApiLanguage::Rust => sig.strip_prefix("pub ").unwrap_or(sig),
            _ => sig,
        }
    }

    /// Rest of a field's or variant's declaration after its name (`: u32`), which API pages show
    /// next to the name.
    #[must_use]
    pub fn declaration_after_name(&self, language: ApiLanguage) -> Option<&str> {
        matches!(self.kind, ApiMemberKind::Field | ApiMemberKind::Variant)
            .then(|| self.declaration(language).strip_prefix(self.name.as_str()))
            .flatten()
    }
}

/// One indexed workspace crate in an [`ApiIndex`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiCrate {
    /// Cargo package name (e.g. `"nativeview-camera"`).
    pub name: String,
    /// Rust library identifier (e.g. `"nativeview_camera"`).
    pub lib_name: String,
    /// Package version string (e.g. `"0.1.0-rc.1"`).
    pub version: String,
    /// Short single-sentence crate summary.
    pub summary: String,
    /// Full crate-level rustdoc markdown body.
    pub docs: String,
    /// Whether this crate is published on crates.io / docs.rs.
    pub published: bool,
}

impl ApiCrate {
    /// Content route for this crate's overview page (e.g. `"/api/nativeview-camera"`).
    #[must_use]
    pub fn route(&self) -> String {
        format!("/api/{}", self.name)
    }
}

/// One public API item documented inside an [`ApiCrate`] for a specific [`ApiLanguage`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiItem {
    /// Index into [`ApiIndex::crates`].
    pub crate_idx: u16,
    /// SDK language this item's signature and name belong to.
    pub language: ApiLanguage,
    /// Item kind (`Struct`, `Class`, `Function`, `Macro`, ...).
    pub kind: ApiItemKind,
    /// Unqualified public item name (e.g. `"DirectCameraClient"`, `"ClipboardClient"`, `"view"`).
    pub name: String,
    /// Module path relative to the crate root (empty string `""` when exported at crate root).
    pub module_path: String,
    /// Formatted declaration signature in [`Self::language`].
    pub signature: String,
    /// First-sentence plain summary for quick-doc hover cards and tables.
    pub summary: String,
    /// Full markdown documentation.
    pub docs: String,
    /// Repository-relative source file path (e.g. `"packages/modules/camera/src/spec.rs"`).
    pub source_file: String,
    /// 1-based starting line number in `source_file` (`0` if unknown).
    pub source_line: u32,
    /// Public fields, variants, methods, and associated items.
    pub members: Vec<ApiMember>,
}

impl ApiItem {
    /// Canonical content route for this item (e.g. `"/api/nativeview-view/macro.view"`).
    #[must_use]
    pub fn route(&self, crate_name: &str) -> String {
        if self.module_path.is_empty() {
            format!("/api/{crate_name}/{}.{}", self.kind.slug(), self.name)
        } else {
            let mod_slug = self.module_path.replace("::", "/").replace('.', "/");
            format!(
                "/api/{crate_name}/{mod_slug}/{}.{}",
                self.kind.slug(),
                self.name
            )
        }
    }

    /// Qualified display path formatted with [`ApiLanguage::path_sep`]
    /// (e.g. `"nativeview_camera::DirectCameraClient"` in Rust, `"ClipboardClient"` in Swift).
    #[must_use]
    pub fn display_path(&self, lib_name: &str) -> String {
        let suffix = if self.kind == ApiItemKind::Macro {
            "!"
        } else {
            ""
        };
        let sep = self.language.path_sep();
        match (self.language, self.module_path.is_empty()) {
            (ApiLanguage::Rust, true) => format!("{lib_name}{sep}{}{suffix}", self.name),
            (ApiLanguage::Rust, false) => {
                format!("{lib_name}{sep}{}{sep}{}{suffix}", self.module_path, self.name)
            }
            (_, true) => format!("{}{suffix}", self.name),
            (_, false) => format!("{}{sep}{}{suffix}", self.module_path, self.name),
        }
    }

    /// Display name with trailing `!` for macros.
    #[must_use]
    pub fn display_name(&self) -> String {
        if self.kind == ApiItemKind::Macro {
            format!("{}!", self.name)
        } else {
            self.name.clone()
        }
    }
}

/// Complete decoded API reference index for a documentation site.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ApiIndex {
    /// Indexed crates sorted deterministically by Cargo package name.
    pub crates: Vec<ApiCrate>,
    /// Public API items across all indexed crates.
    pub items: Vec<ApiItem>,
    /// Name lookups built on first query (mutate `crates`/`items` only before querying).
    lookup: lookup::ApiLookup,
    /// Build-time analysis of the crates whose shards are loaded.
    pub(crate) stored: stored::StoredCrates,
}

impl ApiIndex {
    /// Index of `crates` and their `items`.
    #[must_use]
    pub fn new(crates: Vec<ApiCrate>, items: Vec<ApiItem>) -> Self {
        Self {
            crates,
            items,
            lookup: lookup::ApiLookup::default(),
            stored: stored::StoredCrates::new(),
        }
    }

    /// Returns `true` when no crates or items are indexed.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.crates.is_empty() || self.items.is_empty()
    }

    /// Look up a crate index and metadata by Cargo package name or Rust library identifier.
    #[must_use]
    pub fn crate_by_name(&self, name: &str) -> Option<(usize, &ApiCrate)> {
        let idx = self.crate_idx(name)?;
        Some((idx, &self.crates[idx]))
    }

    /// Iterate over all Rust items belonging to `crate_idx`.
    pub fn items_for_crate(&self, crate_idx: usize) -> impl Iterator<Item = &ApiItem> {
        self.items_for_crate_in(crate_idx, ApiLanguage::Rust)
    }

    /// Iterate over all items belonging to `crate_idx` in `language`.
    pub fn items_for_crate_in(
        &self,
        crate_idx: usize,
        language: ApiLanguage,
    ) -> impl Iterator<Item = &ApiItem> {
        self.items
            .iter()
            .filter(move |it| usize::from(it.crate_idx) == crate_idx && it.language == language)
    }

    /// Returns `true` when `crate_idx` has at least one indexed item in `language`.
    #[must_use]
    pub fn crate_has_language(&self, crate_idx: usize, language: ApiLanguage) -> bool {
        self.items_for_crate_in(crate_idx, language).next().is_some()
    }

    /// Languages that have at least one indexed item for `crate_idx`, in canonical order.
    #[must_use]
    pub fn crate_languages(&self, crate_idx: usize) -> Vec<ApiLanguage> {
        let mut mask = 0u8;
        for it in &self.items {
            if usize::from(it.crate_idx) == crate_idx {
                mask |= 1u8 << (it.language as u8);
            }
        }
        ApiLanguage::ALL
            .into_iter()
            .filter(|l| (mask & (1u8 << (*l as u8))) != 0)
            .collect()
    }

    /// Total number of items indexed for `language` across all crates.
    #[must_use]
    pub fn item_count_in(&self, language: ApiLanguage) -> usize {
        self.items.iter().filter(|it| it.language == language).count()
    }

    /// Parse a content route under `/api/...` in Rust.
    #[must_use]
    pub fn lookup_route(&self, content_route: &str) -> Option<ApiRouteMatch<'_>> {
        self.lookup_route_in(content_route, ApiLanguage::Rust)
    }

    /// Parse a content route under `/api/...` in `language`.
    ///
    /// Returns [`ApiRouteMatch::Crate`] for any indexed crate even if it has zero items in
    /// `language`, so views can render an explicit per-crate "not available in `<lang>`" state.
    #[must_use]
    pub fn lookup_route_in(
        &self,
        content_route: &str,
        language: ApiLanguage,
    ) -> Option<ApiRouteMatch<'_>> {
        let trimmed = content_route.trim().trim_end_matches('/');
        if trimmed == "/api" {
            return Some(ApiRouteMatch::Index);
        }
        let rest = trimmed.strip_prefix("/api/")?;
        if rest.is_empty() {
            return Some(ApiRouteMatch::Index);
        }
        let (crate_seg, tail) = match rest.split_once('/') {
            Some((c, t)) => (c, Some(t)),
            None => (rest, None),
        };
        if crate_seg.is_empty() {
            return None;
        }
        let (crate_idx, krate) = self.crate_by_name(crate_seg)?;
        let Some(tail) = tail else {
            return Some(ApiRouteMatch::Crate { crate_idx, krate });
        };
        if tail.is_empty() || tail.split('/').any(str::is_empty) {
            return None;
        }

        let (mod_slug, leaf) = match tail.rsplit_once('/') {
            Some((m, l)) => (m, l),
            None => ("", tail),
        };
        let (kind_slug, item_name) = leaf.split_once('.')?;
        let kind = ApiItemKind::from_slug(kind_slug)?;
        let item = self.items_named(item_name).iter().map(|&i| &self.items[i]).find(|it| {
            usize::from(it.crate_idx) == crate_idx
                && it.language == language
                && it.kind == kind
                && it.module_path.replace("::", "/").replace('.', "/") == mod_slug
        })?;
        Some(ApiRouteMatch::Item {
            crate_idx,
            krate,
            item,
        })
    }

    /// When `/api/<crate>/<tail>` has no item in the active language, resolves the owning crate
    /// plus the item name and every language where that exact route does exist.
    #[must_use]
    pub fn unavailable_route_context(
        &self,
        content_route: &str,
    ) -> Option<(usize, String, Vec<ApiLanguage>)> {
        let rest = content_route
            .trim()
            .trim_end_matches('/')
            .strip_prefix("/api/")?;
        let (crate_seg, tail) = rest.split_once('/')?;
        if crate_seg.is_empty() || tail.is_empty() || tail.split('/').any(str::is_empty) {
            return None;
        }
        let (crate_idx, _) = self.crate_by_name(crate_seg)?;
        let (mod_slug, leaf) = match tail.rsplit_once('/') {
            Some((m, l)) => (m, l),
            None => ("", tail),
        };
        let item_name = leaf
            .split_once('.')
            .map_or(leaf, |(_, name)| name)
            .to_owned();
        let kind = leaf
            .split_once('.')
            .and_then(|(k, _)| ApiItemKind::from_slug(k));
        let mut langs = Vec::new();
        if let Some(kind) = kind {
            for lang in ApiLanguage::ALL {
                let exists = self.items_named(&item_name).iter().any(|&i| {
                    let it = &self.items[i];
                    usize::from(it.crate_idx) == crate_idx
                        && it.language == lang
                        && it.kind == kind
                        && it.module_path.replace("::", "/").replace('.', "/") == mod_slug
                });
                if exists {
                    langs.push(lang);
                }
            }
        }
        Some((crate_idx, item_name, langs))
    }

    /// Encode this index into the checksummed binary `api.nv-api` wire format.
    pub fn encode(&self) -> Result<Vec<u8>, ApiIndexError> {
        codec::encode_api_index(self)
    }

    /// Decode a checksummed binary `api.nv-api` buffer without panicking on untrusted input.
    pub fn decode(bytes: &[u8]) -> Result<Self, ApiIndexError> {
        codec::decode_api_index(bytes)
    }
}

/// Matched target for a content route starting with `/api`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApiRouteMatch<'a> {
    /// Root `/api` crate directory page.
    Index,
    /// Single crate page `/api/<crate>`.
    Crate {
        /// Index into [`ApiIndex::crates`].
        crate_idx: usize,
        /// Crate metadata.
        krate: &'a ApiCrate,
    },
    /// Single item page `/api/<crate>/<kind>.<Item>`.
    Item {
        /// Index into [`ApiIndex::crates`].
        crate_idx: usize,
        /// Owning crate metadata.
        krate: &'a ApiCrate,
        /// Documented API item.
        item: &'a ApiItem,
    },
}

/// Extract a concise single-sentence plain summary from a rustdoc markdown string.
#[must_use]
pub fn first_doc_summary(docs: &str) -> String {
    let mut para = String::new();
    let mut in_fence = false;
    for raw in docs.lines() {
        let trimmed = raw.trim();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            if !para.is_empty() { break; }
            continue;
        }
        if in_fence || trimmed.starts_with("![") || trimmed.starts_with('#') || trimmed.is_empty() {
            if !para.is_empty() { break; }
            continue;
        }
        if !para.is_empty() { para.push(' '); }
        para.push_str(trimmed);
        if para.len() >= 220 { break; }
    }
    clean_inline_summary(&para)
}

fn clean_inline_summary(s: &str) -> String {
    // Strip simple markdown link wrappers `[label](target)` / ``[`Item`]`` to readable plain text.
    let mut out = String::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'['
            && let Some(close_b) = s[i + 1..].find(']')
        {
            let label = &s[i + 1..i + 1 + close_b];
            let after = i + 1 + close_b + 1;
            if after < bytes.len() && bytes[after] == b'(' {
                if let Some(close_p) = s[after + 1..].find(')') {
                    out.push_str(label.trim_matches('`'));
                    i = after + 1 + close_p + 1;
                    continue;
                }
            } else if after < bytes.len() && bytes[after] == b'[' {
                if let Some(close_r) = s[after + 1..].find(']') {
                    out.push_str(label.trim_matches('`'));
                    i = after + 1 + close_r + 1;
                    continue;
                }
            } else if label.starts_with('`') && label.ends_with('`') {
                out.push_str(label.trim_matches('`'));
                i = after;
                continue;
            }
        }
        let ch = s[i..].chars().next().unwrap_or(' ');
        if ch == '`' {
            i += 1;
            continue;
        }
        if (ch == '*' || ch == '_') && i + 1 < bytes.len() && bytes[i + 1] == ch as u8 {
            i += 2;
            continue;
        }
        out.push(ch);
        i += ch.len_utf8();
    }
    let clean = out.trim();
    if clean.len() <= 200 {
        clean.to_owned()
    } else {
        let mut end = 197;
        while end > 0 && !clean.is_char_boundary(end) {
            end -= 1;
        }
        format!("{}…", clean[..end].trim_end())
    }
}
