//! Compact, `wasm32`-clean Rust API reference index (`api.nv-api`) shared between the build-time
//! rustdoc JSON extractor (`cargo nv docs api`) and `nativeview-docs` native API pages + inline
//! code auto-linking.

mod codec;
mod resolve;

pub use codec::{API_INDEX_FILE_NAME, API_INDEX_MAGIC, API_INDEX_VERSION, ApiIndexError};
pub use resolve::{ApiSearchHit, ResolvedApiLink};

/// Kind of top-level public Rust API item in an [`ApiIndex`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ApiItemKind {
    /// Rust `mod` item.
    Module = 0,
    /// Rust `struct` definition.
    Struct = 1,
    /// Rust `enum` definition.
    Enum = 2,
    /// Rust `trait` definition.
    Trait = 3,
    /// Free Rust `fn`.
    Function = 4,
    /// Declarative (`macro_rules!`) or procedural macro.
    Macro = 5,
    /// Rust `type` alias.
    TypeAlias = 6,
    /// Rust `const` or `static` value.
    Constant = 7,
}

impl ApiItemKind {
    /// All item kinds in canonical docs.rs display order.
    pub const ALL: [Self; 8] = [
        Self::Macro,
        Self::Function,
        Self::Struct,
        Self::Enum,
        Self::Trait,
        Self::TypeAlias,
        Self::Constant,
        Self::Module,
    ];

    /// URL filename prefix matching docs.rs conventions (`"struct"`, `"fn"`, `"macro"`, ...).
    #[must_use]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::Module => "mod",
            Self::Struct => "struct",
            Self::Enum => "enum",
            Self::Trait => "trait",
            Self::Function => "fn",
            Self::Macro => "macro",
            Self::TypeAlias => "type",
            Self::Constant => "const",
        }
    }

    /// Parse an [`ApiItemKind`] from its URL slug (`"struct"`, `"fn"`, `"macro"`, ...).
    #[must_use]
    pub fn from_slug(slug: &str) -> Option<Self> {
        match slug {
            "mod" => Some(Self::Module),
            "struct" => Some(Self::Struct),
            "enum" => Some(Self::Enum),
            "trait" => Some(Self::Trait),
            "fn" => Some(Self::Function),
            "macro" => Some(Self::Macro),
            "type" => Some(Self::TypeAlias),
            "const" => Some(Self::Constant),
            _ => None,
        }
    }

    /// Singular human-readable label (e.g. `"Struct"`, `"Function"`, `"Macro"`).
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Module => "Module",
            Self::Struct => "Struct",
            Self::Enum => "Enum",
            Self::Trait => "Trait",
            Self::Function => "Function",
            Self::Macro => "Macro",
            Self::TypeAlias => "Type Alias",
            Self::Constant => "Constant",
        }
    }

    /// Plural section heading used on crate overview pages and the API sidebar.
    #[must_use]
    pub const fn plural_label(self) -> &'static str {
        match self {
            Self::Module => "Modules",
            Self::Struct => "Structs",
            Self::Enum => "Enums",
            Self::Trait => "Traits",
            Self::Function => "Functions",
            Self::Macro => "Macros",
            Self::TypeAlias => "Type Aliases",
            Self::Constant => "Constants",
        }
    }

    pub(crate) const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Module),
            1 => Some(Self::Struct),
            2 => Some(Self::Enum),
            3 => Some(Self::Trait),
            4 => Some(Self::Function),
            5 => Some(Self::Macro),
            6 => Some(Self::TypeAlias),
            7 => Some(Self::Constant),
            _ => None,
        }
    }
}

/// Kind of child member documented under an [`ApiItem`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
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

    pub(crate) const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Field),
            1 => Some(Self::Variant),
            2 => Some(Self::Method),
            3 => Some(Self::AssocType),
            4 => Some(Self::AssocConst),
            _ => None,
        }
    }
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
}

impl ApiMember {
    /// HTML heading anchor ID for this member (e.g. `"method.take_photo"`).
    #[must_use]
    pub fn anchor_id(&self) -> String {
        format!("{}.{}", self.kind.anchor_prefix(), self.name)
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

/// One public Rust item documented inside an [`ApiCrate`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiItem {
    /// Index into [`ApiIndex::crates`].
    pub crate_idx: u16,
    /// Item kind (`Struct`, `Function`, `Macro`, ...).
    pub kind: ApiItemKind,
    /// Unqualified public item name (e.g. `"DirectCameraClient"`, `"view"`).
    pub name: String,
    /// Module path relative to the crate root (empty string `""` when exported at crate root).
    pub module_path: String,
    /// Formatted Rust signature (e.g. `"pub fn use_direct_host() -> DirectHostHandle"`).
    pub signature: String,
    /// First-sentence plain summary for quick-doc hover cards and tables.
    pub summary: String,
    /// Full rustdoc markdown documentation.
    pub docs: String,
    /// Repository-relative source file path (e.g. `"packages/modules/camera/src/table.rs"`).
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
            let mod_slug = self.module_path.replace("::", "/");
            format!(
                "/api/{crate_name}/{mod_slug}/{}.{}",
                self.kind.slug(),
                self.name
            )
        }
    }

    /// Qualified Rust display path (e.g. `"nativeview_camera::DirectCameraClient"` or `"nativeview_view::view!"`).
    #[must_use]
    pub fn display_path(&self, lib_name: &str) -> String {
        let suffix = if self.kind == ApiItemKind::Macro {
            "!"
        } else {
            ""
        };
        if self.module_path.is_empty() {
            format!("{lib_name}::{}{suffix}", self.name)
        } else {
            format!("{lib_name}::{}::{}{suffix}", self.module_path, self.name)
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
}

impl ApiIndex {
    /// Returns `true` when no crates or items are indexed.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.crates.is_empty() || self.items.is_empty()
    }

    /// Look up a crate index and metadata by Cargo package name or Rust library identifier.
    #[must_use]
    pub fn crate_by_name(&self, name: &str) -> Option<(usize, &ApiCrate)> {
        self.crates
            .iter()
            .enumerate()
            .find(|(_, c)| c.name == name || c.lib_name == name)
    }

    /// Iterate over all items belonging to `crate_idx`.
    pub fn items_for_crate(&self, crate_idx: usize) -> impl Iterator<Item = &ApiItem> {
        self.items
            .iter()
            .filter(move |it| usize::from(it.crate_idx) == crate_idx)
    }

    /// Parse a content route under `/api/...` into either the API root, a crate page, or an item page.
    #[must_use]
    pub fn lookup_route(&self, content_route: &str) -> Option<ApiRouteMatch<'_>> {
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
        let (crate_idx, krate) = self.crate_by_name(crate_seg)?;
        let Some(tail) = tail else {
            return Some(ApiRouteMatch::Crate { crate_idx, krate });
        };

        let (mod_path, leaf) = match tail.rsplit_once('/') {
            Some((m, l)) => (m.replace('/', "::"), l),
            None => (String::new(), tail),
        };
        let (kind_slug, item_name) = leaf.split_once('.')?;
        let kind = ApiItemKind::from_slug(kind_slug)?;
        let item = self.items.iter().find(|it| {
            usize::from(it.crate_idx) == crate_idx
                && it.kind == kind
                && it.name == item_name
                && it.module_path == mod_path
        })?;
        Some(ApiRouteMatch::Item {
            crate_idx,
            krate,
            item,
        })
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
            if !para.is_empty() {
                break;
            }
            continue;
        }
        if in_fence || trimmed.starts_with("![") || trimmed.starts_with('#') {
            if !para.is_empty() {
                break;
            }
            continue;
        }
        if trimmed.is_empty() {
            if !para.is_empty() {
                break;
            }
            continue;
        }
        if !para.is_empty() {
            para.push(' ');
        }
        para.push_str(trimmed);
        if para.len() >= 220 {
            break;
        }
    }
    clean_inline_summary(&para)
}

fn clean_inline_summary(s: &str) -> String {
    // Strip simple markdown link wrappers `[label](target)` / ``[`Item`]`` to readable plain text.
    let mut out = String::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'[' {
            if let Some(close_b) = s[i + 1..].find(']') {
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
