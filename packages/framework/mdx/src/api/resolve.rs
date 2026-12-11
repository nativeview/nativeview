//! Symbol resolution over [`ApiIndex`]: inline code spans, `Type::member` paths, unqualified
//! members (scoped by [`ApiScope`]), and full-text API search.

use crate::api::{ApiCrate, ApiIndex, ApiItem, ApiItemKind, ApiMember, ApiMemberKind, ApiScope};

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

/// Ranked API hit returned by [`ApiIndex::search`] for unified `⌘K` search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiSearchHit<'a> {
    /// Owning crate metadata.
    pub krate: &'a ApiCrate,
    /// Matching API item.
    pub item: &'a ApiItem,
    /// Optional matching member.
    pub member: Option<&'a ApiMember>,
    /// Canonical content route.
    pub route: String,
    /// Optional member anchor.
    pub anchor: Option<String>,
    /// Display title shown in the search modal.
    pub title: String,
    /// Subtitle / summary snippet.
    pub summary: &'a str,
    /// Relevance score (higher is better).
    pub score: u32,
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
                    | ApiItemKind::Enum
                    | ApiItemKind::Trait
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

/// Generic Rust keywords, stdlib types, and common words that must never be auto-linked.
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
        if self.is_empty() {
            return None;
        }
        let trimmed = raw_code.trim();
        if trimmed.is_empty() || trimmed.len() > 120 {
            return None;
        }
        match parse_simple_path(trimmed) {
            Some(path) => self.resolve_simple_path(&path, scope),
            // Expressions and type expressions (`client.cancel(req_id)`, `Option<CameraFormatInfo>`):
            // link the chip to its primary symbol, the first call, else the first type.
            None => {
                let refs = self.resolve_code_refs(trimmed, scope);
                let mut api = refs.into_iter().filter_map(|r| r.target.into_api());
                let mut first_type = None;
                for link in api.by_ref() {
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
        }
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
                if IGNORED_IDENTIFIERS.contains(ident) || (want == Want::Any && ident.len() < 3) {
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
                    return self.resolve_in_crate(cidx, second, want, None);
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
                self.resolve_in_crate(cidx, second, want, Some(first))
            }
            [first, second, third] => {
                let (cidx, _) = self.crate_by_name(first)?;
                if let Some(owner) = self.resolve_in_crate(cidx, second, Want::Type, None)
                    && let Some(link) = self.resolve_member(owner.item_idx, third, None)
                {
                    return Some(link);
                }
                self.resolve_in_crate(cidx, third, want, Some(second))
            }
            _ => None,
        }
    }

    /// Resolve an unqualified type or trait name inside a rendered signature (`Struct`, `Enum`,
    /// `Trait`, `TypeAlias`, `ALL_CAPS` constants), scoped to the scope's crate first.
    #[must_use]
    pub fn resolve_type_reference(
        &self,
        ident: &str,
        scope: &ApiScope,
    ) -> Option<ResolvedApiLink<'_>> {
        if ident.len() < 2
            || !ident.as_bytes()[0].is_ascii_uppercase()
            || !is_rust_ident(ident)
            || IGNORED_IDENTIFIERS.contains(&ident)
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

    /// Search indexed API items and methods by case-insensitive substring/prefix match.
    #[must_use]
    pub fn search(&self, query: &str, limit: usize) -> Vec<ApiSearchHit<'_>> {
        let q = query.trim().trim_end_matches("()").trim_end_matches('!');
        if q.is_empty() || limit == 0 {
            return Vec::new();
        }
        let mut hits: Vec<ApiSearchHit<'_>> = Vec::new();
        let qualified_q = q.split_once("::");

        for item in &self.items {
            let krate = &self.crates[usize::from(item.crate_idx)];
            let full_exact = qualified_q.is_some_and(|(lhs, rhs)| {
                krate.lib_name.eq_ignore_ascii_case(lhs) && item.name.eq_ignore_ascii_case(rhs)
            });
            let full_contains = qualified_q.is_some_and(|(lhs, rhs)| {
                ends_with_ascii_ci(&krate.lib_name, lhs)
                    && matches!(
                        match_ascii_ci(&item.name, rhs),
                        AsciiMatch::Exact | AsciiMatch::Prefix
                    )
            }) || match_ascii_ci(&krate.lib_name, q) != AsciiMatch::None;

            let mut score = if full_exact {
                1000
            } else {
                match match_ascii_ci(&item.name, q) {
                    AsciiMatch::Exact => 1000,
                    AsciiMatch::Prefix => 700,
                    AsciiMatch::Contains => 450,
                    AsciiMatch::None if full_contains => 300,
                    AsciiMatch::None if match_ascii_ci(&item.summary, q) != AsciiMatch::None => 120,
                    AsciiMatch::None => 0,
                }
            };

            if score > 0 {
                if item.module_path.is_empty() {
                    score += 40;
                }
                hits.push(ApiSearchHit {
                    krate,
                    item,
                    member: None,
                    route: item.route(&krate.name),
                    anchor: None,
                    title: item.display_name(),
                    summary: if item.summary.is_empty() {
                        &item.signature
                    } else {
                        &item.summary
                    },
                    score,
                });
            }

            if q.len() >= 3 {
                for member in &item.members {
                    let m_score = match match_ascii_ci(&member.name, q) {
                        AsciiMatch::Exact => 650,
                        AsciiMatch::Prefix => 420,
                        AsciiMatch::Contains => 220,
                        AsciiMatch::None => 0,
                    };
                    if m_score > 0 {
                        hits.push(ApiSearchHit {
                            krate,
                            item,
                            member: Some(member),
                            route: item.route(&krate.name),
                            anchor: Some(member.anchor_id()),
                            title: format!("{}::{}", item.name, member.name),
                            summary: if member.summary.is_empty() {
                                &member.signature
                            } else {
                                &member.summary
                            },
                            score: m_score,
                        });
                    }
                }
            }
        }

        hits.sort_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then_with(|| a.title.len().cmp(&b.title.len()))
                .then_with(|| a.title.cmp(&b.title))
        });
        hits.truncate(limit);
        hits
    }

    /// Resolve `name` among the items of crate `crate_idx` (optionally inside `module`).
    pub(crate) fn resolve_in_crate(
        &self,
        crate_idx: usize,
        name: &str,
        want: Want,
        module: Option<&str>,
    ) -> Option<ResolvedApiLink<'_>> {
        let prefer_fn = want == Want::Function;
        self.items
            .iter()
            .enumerate()
            .filter(|(_, it)| {
                usize::from(it.crate_idx) == crate_idx
                    && it.name == name
                    && want.accepts(it)
                    && module.is_none_or(|m| it.module_path == m)
            })
            .min_by_key(|(_, it)| item_rank(it, prefer_fn))
            .map(|(idx, _)| self.build_link(idx, None))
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
            && let Some((cidx, _)) = self.crate_by_name(pref)
        {
            let local = self
                .items
                .iter()
                .enumerate()
                .filter(|(_, it)| {
                    usize::from(it.crate_idx) == cidx && it.name == name && want.accepts(it)
                })
                .min_by_key(|(_, it)| item_rank(it, prefer_fn));
            if let Some((idx, _)) = local {
                return Some(self.build_link(idx, None));
            }
        }

        let mut matches: Vec<(usize, &ApiItem)> = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, it)| it.name == name && want.accepts(it))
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
    /// scope's crate (structs and enums before traits; ambiguity resolves to nothing).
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
            .and_then(|p| self.crate_by_name(p))
            .map(|(idx, _)| idx);
        let mut owners: Vec<(usize, &ApiItem)> = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, it)| {
                crate_idx.is_none_or(|c| usize::from(it.crate_idx) == c)
                    && it.members.iter().any(|m| {
                        m.name == name && (!method_only || m.kind == ApiMemberKind::Method)
                    })
            })
            .collect();
        // One owner per crate and name: a root re-export shadows its defining module's copy.
        owners.sort_by_key(|(_, it)| {
            (
                owner_tier(it),
                it.crate_idx,
                it.name.clone(),
                !it.module_path.is_empty(),
            )
        });
        owners.dedup_by(|b, a| a.1.crate_idx == b.1.crate_idx && a.1.name == b.1.name);
        let (best_idx, best) = *owners.first()?;
        let tier = owner_tier(best);
        let unique = owners
            .iter()
            .filter(|(_, it)| owner_tier(it) == tier)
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
                signature: &m.signature,
                summary: if m.summary.is_empty() {
                    &item.summary
                } else {
                    &m.summary
                },
                display_path: format!("{}::{}", item.display_path(&krate.lib_name), m.name),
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

/// `name`, `name!`, `name()`, `a::b`, or `a::b::c()` with plain identifier segments.
struct SimplePath<'s> {
    segments: Vec<&'s str>,
    is_macro: bool,
    is_call: bool,
}

fn parse_simple_path(code: &str) -> Option<SimplePath<'_>> {
    let (rest, is_macro) = match code.strip_suffix('!') {
        Some(s) => (s, true),
        None => (code, false),
    };
    let (rest, is_call) = match rest.strip_suffix("()") {
        Some(s) if !is_macro => (s, true),
        _ => (rest, false),
    };
    let segments: Vec<&str> = rest.split("::").collect();
    segments
        .iter()
        .all(|s| is_rust_ident(s))
        .then_some(SimplePath {
            segments,
            is_macro,
            is_call,
        })
}

/// Owner preference for unqualified members: concrete types before traits before the rest.
fn owner_tier(item: &ApiItem) -> u8 {
    match item.kind {
        ApiItemKind::Struct | ApiItemKind::Enum => 0,
        ApiItemKind::Trait => 1,
        _ => 2,
    }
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
            ApiItemKind::Struct | ApiItemKind::Enum | ApiItemKind::Trait => 0,
            ApiItemKind::Function | ApiItemKind::Macro => 1,
            _ => 2,
        }
    };
    (root_prio, kind_prio, item.module_path.len())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AsciiMatch {
    Exact,
    Prefix,
    Contains,
    None,
}

#[inline]
fn match_ascii_ci(haystack: &str, needle: &str) -> AsciiMatch {
    let hb = haystack.as_bytes();
    let nb = needle.as_bytes();
    if nb.is_empty() || nb.len() > hb.len() {
        return AsciiMatch::None;
    }
    if hb[..nb.len()].eq_ignore_ascii_case(nb) {
        return if hb.len() == nb.len() {
            AsciiMatch::Exact
        } else {
            AsciiMatch::Prefix
        };
    }
    if hb[1..]
        .windows(nb.len())
        .any(|w| w.eq_ignore_ascii_case(nb))
    {
        AsciiMatch::Contains
    } else {
        AsciiMatch::None
    }
}

#[inline]
fn ends_with_ascii_ci(haystack: &str, suffix: &str) -> bool {
    haystack
        .len()
        .checked_sub(suffix.len())
        .and_then(|start| haystack.as_bytes().get(start..))
        .is_some_and(|tail| tail.eq_ignore_ascii_case(suffix.as_bytes()))
}

pub(crate) fn is_rust_ident(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}
