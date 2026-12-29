//! Tree-sitter CST + universal language-neutral semantic resolver for all 6 SDK languages.
//!
//! Architecture:
//! - Tree-sitter parses each snippet into a real Concrete Syntax Tree (CST), eliminating
//!   hand-rolled lexers and token-stream state machines.
//! - [`SemanticContext`] holds the 100% language-agnostic resolution engine: lexical scope stack
//!   ([`Bindings`]), `ApiIndex` + `ApiScope` lookup, bidirectional expected-type propagation,
//!   record-field and shorthand-variant resolution, signature type inference, and official stdlib
//!   documentation URLs.
//! - Six small per-language CST walkers (`rust`, `swift`, `kotlin`, `dart`, `cpp`, `typescript`)
//!   traverse their language's CST and drive [`SemanticContext`].

mod cpp;
mod dart;
mod kotlin;
mod rust;
mod signatures;
mod swift;
mod typescript;

use std::cell::RefCell;

use tree_sitter::{Language, Node, Parser, Tree};

use crate::api::code_refs::bindings::Bindings;
use crate::api::code_refs::std_urls::{is_passthrough_std_method, is_std_method, std_doc_url};
use crate::api::code_refs::{CodeRef, CodeRefTarget};
use crate::api::resolve::{Want, is_ignored_identifier};
use crate::api::{ApiIndex, ApiItemKind, ApiLanguage, ApiMemberKind, ApiScope, ResolvedApiLink};

use signatures::{SignatureInfo, extract_callable_info, extract_field_type};

thread_local! {
    static TS_PARSER: RefCell<Parser> = RefCell::new(Parser::new());
}

/// Returns the Tree-sitter [`Language`] grammar for `lang`.
pub(super) fn ts_language(lang: ApiLanguage) -> Language {
    match lang {
        ApiLanguage::Rust => tree_sitter_rust::LANGUAGE.into(),
        ApiLanguage::Swift => tree_sitter_swift::LANGUAGE.into(),
        ApiLanguage::Kotlin => tree_sitter_kotlin_ng::LANGUAGE.into(),
        ApiLanguage::Dart => tree_sitter_dart::LANGUAGE.into(),
        ApiLanguage::Cpp => tree_sitter_cpp::LANGUAGE.into(),
        ApiLanguage::TypeScript => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
    }
}

/// Parses `source` with the Tree-sitter grammar for `lang`, reusing the thread-local [`Parser`].
pub(super) fn parse_cst(lang: ApiLanguage, source: &str) -> Option<Tree> {
    TS_PARSER.with(|cell| {
        let mut parser = cell.borrow_mut();
        parser.set_language(&ts_language(lang)).ok()?;
        parser.parse(source, None)
    })
}

/// Result of resolving a callable or member access.
#[derive(Debug, Default)]
struct CallResolution {
    pub ty: Option<usize>,
    pub sig: SignatureInfo,
}

/// Language-agnostic semantic resolver driven by per-language Tree-sitter CST walkers.
struct SemanticContext<'a, 's> {
    pub index: &'a ApiIndex,
    pub scope: &'s ApiScope,
    pub src: &'s str,
    base_offset: usize,
    orig_len: usize,
    pub refs: Vec<CodeRef<'a>>,
    pub bindings: Bindings<'s>,
}

impl<'a, 's> SemanticContext<'a, 's> {
    fn new(
        index: &'a ApiIndex,
        scope: &'s ApiScope,
        src: &'s str,
        base_offset: usize,
        orig_len: usize,
    ) -> Self {
        Self {
            index,
            scope,
            src,
            base_offset,
            orig_len,
            refs: Vec::new(),
            bindings: Bindings::new(),
        }
    }

    #[inline]
    pub fn lang(&self) -> ApiLanguage {
        self.scope.language
    }

    #[inline]
    pub fn text(&self, node: Node<'_>) -> &'s str {
        &self.src[node.byte_range()]
    }

    /// Returns the source text of `node` or its first named descendant whose Tree-sitter node
    /// kind matches `kind`.
    pub(super) fn first_descendant_text(&self, node: Node<'_>, kind: &str) -> Option<&'s str> {
        if node.kind() == kind {
            return Some(self.text(node));
        }
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            if let Some(name) = self.first_descendant_text(child, kind) {
                return Some(name);
            }
        }
        None
    }

    pub fn preferred_crate(&self) -> Option<usize> {
        let name = self.scope.preferred_crate.as_deref()?;
        self.index.crate_by_name(name).map(|(c, _)| c)
    }

    pub fn push(&mut self, node: Node<'_>, target: CodeRefTarget<'a>) {
        // Ignore tokens recovered inside an unterminated string literal `ERROR` node.
        let mut cur = node.parent();
        while let Some(p) = cur {
            if p.is_error() && self.text(p).trim_start().starts_with('"') {
                return;
            }
            cur = p.parent();
        }
        let range = node.byte_range();
        let end_limit = self.base_offset + self.orig_len;
        if range.start >= self.base_offset && range.end <= end_limit && range.start < range.end {
            self.refs.push(CodeRef {
                range: (range.start - self.base_offset)..(range.end - self.base_offset),
                target,
            });
        }
    }

    pub fn link(&mut self, node: Node<'_>, link: Option<ResolvedApiLink<'a>>) -> Option<usize> {
        let link = link?;
        let idx = link.item_idx;
        self.push(node, CodeRefTarget::Api(link));
        Some(idx)
    }

    /// Resolves a single type identifier node (API item or language stdlib type).
    /// Returns `Some(item_idx)` when it resolved to an indexed API type (excluding constants).
    pub fn resolve_type_ident(&mut self, node: Node<'_>) -> Option<usize> {
        let name = self.text(node);
        if name.is_empty() {
            return None;
        }
        if let Some(link) = self.index.resolve_type_reference(name, self.scope) {
            let is_const = link.item.kind == ApiItemKind::Constant;
            let idx = self.link(node, Some(link))?;
            return (!is_const).then_some(idx);
        }
        if let Some(url) = std_doc_url(self.lang(), name) {
            self.push(node, CodeRefTarget::Std(url));
        }
        None
    }

    /// Resolves a single identifier in expression position (variable lookup, type/constant, or
    /// stdlib type).
    pub fn resolve_value_ident(&mut self, node: Node<'_>) -> Option<usize> {
        let name = self.text(node);
        if name.is_empty() {
            return None;
        }
        if let Some(ty) = self.bindings.get(name) {
            return Some(ty);
        }
        if is_ignored_identifier(self.lang(), name) && std_doc_url(self.lang(), name).is_none() {
            return None;
        }
        let upper = name.as_bytes()[0].is_ascii_uppercase();
        if upper || std_doc_url(self.lang(), name).is_some() {
            return self.resolve_type_ident(node);
        }
        None
    }

    /// Resolves a free function or constructor call (`foo(...)`, `ClipboardClient(...)`, `new Foo(...)`).
    pub fn resolve_callee_ident(&mut self, node: Node<'_>) -> CallResolution {
        let name = self.text(node);
        if name.is_empty() {
            return CallResolution::default();
        }
        let upper = name.as_bytes()[0].is_ascii_uppercase();
        if upper {
            if let Some(link) = self.index.resolve_type_reference(name, self.scope) {
                let idx = link.item_idx;
                let sig = extract_callable_info(self.index, self.scope, &link);
                self.push(node, CodeRefTarget::Api(link));
                return CallResolution {
                    ty: Some(idx),
                    sig,
                };
            }
            if let Some(url) = std_doc_url(self.lang(), name) {
                self.push(node, CodeRefTarget::Std(url));
            }
            return CallResolution::default();
        }
        if is_ignored_identifier(self.lang(), name) {
            return CallResolution::default();
        }
        if let Some(link) = self
            .index
            .resolve_item(name, Want::Function, self.scope, true)
        {
            let sig = extract_callable_info(self.index, self.scope, &link);
            let ret_ty = sig.ret_ty;
            self.push(node, CodeRefTarget::Api(link));
            return CallResolution { ty: ret_ty, sig };
        }
        CallResolution::default()
    }

    /// Resolves a Rust macro invocation (`view!`, `vec!`).
    pub fn resolve_macro_ident(&mut self, node: Node<'_>) {
        let name = self.text(node);
        if name.is_empty() || is_ignored_identifier(self.lang(), name) {
            return;
        }
        let link = self
            .index
            .resolve_item(name, Want::Macro, self.scope, false);
        self.link(node, link);
    }

    /// Resolves a member access (`receiver.member`, `receiver?.member`, `receiver->member`,
    /// `Type.Variant`, `Type.staticMethod()`).
    pub fn resolve_member_access(
        &mut self,
        receiver_ty: Option<usize>,
        member_node: Node<'_>,
        is_call: bool,
    ) -> CallResolution {
        let name = self.text(member_node);
        if name.is_empty() {
            return CallResolution::default();
        }
        let link = match receiver_ty {
            Some(owner) => self
                .index
                .resolve_member(owner, name, Some(is_call))
                .or_else(|| (!is_call).then(|| self.index.resolve_member(owner, name, None)).flatten()),
            None if is_call && !is_std_method(self.lang(), name) => {
                self.index.resolve_scoped_member(name, true, self.scope)
            }
            None => None,
        };
        if let Some(link) = link {
            let (ty, sig) = if is_call {
                let sig = extract_callable_info(self.index, self.scope, &link);
                (sig.ret_ty, sig)
            } else if link
                .member
                .is_some_and(|m| m.kind == ApiMemberKind::Variant)
            {
                (Some(link.item_idx), SignatureInfo::default())
            } else {
                (
                    extract_field_type(self.index, self.scope, &link),
                    SignatureInfo::default(),
                )
            };
            self.push(member_node, CodeRefTarget::Api(link));
            CallResolution { ty, sig }
        } else if is_call && is_passthrough_std_method(self.lang(), name) {
            CallResolution {
                ty: receiver_ty,
                sig: SignatureInfo::default(),
            }
        } else {
            CallResolution::default()
        }
    }

    /// Resolves a leading-dot enum variant shorthand (Swift `.html`) using `expected_ty` first,
    /// then falling back to a unique `Enum` in `scope.types`.
    pub fn resolve_shorthand_variant(
        &mut self,
        expected_ty: Option<usize>,
        variant_node: Node<'_>,
    ) -> Option<usize> {
        let name = self.text(variant_node);
        if name.is_empty() {
            return None;
        }
        if let Some(owner) = expected_ty
            && self.index.items[owner].kind == ApiItemKind::Enum
            && let Some(link) = self.index.resolve_member(owner, name, Some(false))
        {
            self.push(variant_node, CodeRefTarget::Api(link));
            return Some(owner);
        }
        // Fallback: unique enum in scope.types owning this variant.
        let mut found: Option<usize> = None;
        for &idx in &self.scope.types {
            if self.index.items[idx].kind == ApiItemKind::Enum
                && self
                    .index
                    .resolve_member(idx, name, Some(false))
                    .is_some()
            {
                if found.is_some() {
                    return None;
                }
                found = Some(idx);
            }
        }
        let owner = found?;
        let link = self.index.resolve_member(owner, name, Some(false))?;
        self.push(variant_node, CodeRefTarget::Api(link));
        Some(owner)
    }

    /// Resolves a struct/record/named-argument field (`plainText: ...`, `plainText = ...`,
    /// Rust struct literal shorthand `id`) against `owner_ty`.
    /// Returns the field's resolved type (for nested literals).
    pub fn resolve_record_field(&mut self, owner_ty: usize, field_node: Node<'_>) -> Option<usize> {
        let name = self.text(field_node);
        if name.is_empty() {
            return None;
        }
        let link = self.index.resolve_member(owner_ty, name, Some(false))?;
        let fty = extract_field_type(self.index, self.scope, &link);
        self.push(field_node, CodeRefTarget::Api(link));
        fty
    }

    /// Resolves a qualified multi-segment path (`a::b::c`, `nv::hybrid::Type::Variant`,
    /// `std::optional`, `io.github.nativeview.hybrid.ClipboardClient`).
    pub fn resolve_qualified_path(
        &mut self,
        segs: &[Node<'_>],
        is_call: bool,
        is_macro: bool,
    ) -> CallResolution {
        if segs.is_empty() {
            return CallResolution::default();
        }
        if segs.len() == 1 {
            let node = segs[0];
            if is_macro {
                self.resolve_macro_ident(node);
                return CallResolution::default();
            }
            return if is_call {
                self.resolve_callee_ident(node)
            } else {
                CallResolution {
                    ty: self.resolve_value_ident(node),
                    sig: SignatureInfo::default(),
                }
            };
        }

        let first = self.text(segs[0]);

        // C++ `std::...` standard-library links.
        if self.lang() == ApiLanguage::Cpp && first == "std" {
            if let Some(&last) = segs.last()
                && let Some(url) = std_doc_url(ApiLanguage::Cpp, self.text(last))
            {
                self.push(last, CodeRefTarget::Std(url));
            }
            return CallResolution::default();
        }

        // Rust `std::` / `core::` / `alloc::` / `self::` / `super::` / `Self::`.
        if self.lang() == ApiLanguage::Rust
            && matches!(first, "std" | "core" | "alloc" | "self" | "super" | "Self")
        {
            return CallResolution::default();
        }

        let (crate_idx, rest) = if let Some((cidx, c)) = self.index.crate_by_name(first) {
            self.push(segs[0], CodeRefTarget::Crate(c));
            (Some(cidx), &segs[1..])
        } else if self.lang() == ApiLanguage::Rust && first == "crate" {
            (self.preferred_crate(), &segs[1..])
        } else {
            (None, segs)
        };
        if rest.is_empty() {
            return CallResolution::default();
        }

        // Find the first uppercase (type) segment, else the last segment.
        let k = rest
            .iter()
            .position(|n| self.text(*n).as_bytes().first().is_some_and(u8::is_ascii_uppercase))
            .unwrap_or(rest.len() - 1);
        let item_node = rest[k];
        let members = &rest[k + 1..];
        let name = self.text(item_node);
        let want = match (members.is_empty(), is_macro, is_call) {
            (false, _, _) => Want::Type,
            (true, true, _) => Want::Macro,
            (true, false, true) => Want::Function,
            (true, false, false) => Want::Any,
        };
        let lang = self.lang();
        let link = if k > 0 && lang == ApiLanguage::Rust {
            let module = rest[..k]
                .iter()
                .map(|n| self.text(*n))
                .collect::<Vec<_>>()
                .join("::");
            crate_idx.or_else(|| self.preferred_crate()).and_then(|c| {
                self.index
                    .resolve_in_crate(c, name, want, Some(&module), lang)
                    .or_else(|| self.index.resolve_in_crate(c, name, want, None, lang))
            })
        } else {
            match crate_idx {
                Some(c) => self.index.resolve_in_crate(c, name, want, None, lang),
                None => self.index.resolve_item(name, want, self.scope, is_call),
            }
        };
        let Some(owner) = self.link(item_node, link) else {
            // If a C++/Swift/Kotlin/Dart/TS constructor `ns::Type(...)` matched Want::Type, retry Want::Type.
            if is_call && members.is_empty() && name.as_bytes().first().is_some_and(u8::is_ascii_uppercase) {
                let ctor = match crate_idx {
                    Some(c) => self.index.resolve_in_crate(c, name, Want::Type, None, lang),
                    None => self.index.resolve_item(name, Want::Type, self.scope, false),
                };
                if let Some(ctor_link) = ctor {
                    let idx = ctor_link.item_idx;
                    let sig = extract_callable_info(self.index, self.scope, &ctor_link);
                    self.push(item_node, CodeRefTarget::Api(ctor_link));
                    return CallResolution { ty: Some(idx), sig };
                }
            }
            return CallResolution::default();
        };

        let Some(&member_node) = members.first() else {
            if is_call {
                let l = self.index.build_link(owner, None);
                let sig = extract_callable_info(self.index, self.scope, &l);
                let ty = if matches!(
                    self.index.items[owner].kind,
                    ApiItemKind::Struct | ApiItemKind::Class
                ) {
                    Some(owner)
                } else {
                    sig.ret_ty
                };
                return CallResolution { ty, sig };
            }
            return CallResolution {
                ty: Some(owner),
                sig: SignatureInfo::default(),
            };
        };

        self.resolve_member_access(Some(owner), member_node, is_call)
    }

    /// Resolves a crate/module import path (`use nativeview_camera::{A, B}`, `import a.b.C`).
    pub fn resolve_import_ident(&mut self, crate_idx: usize, node: Node<'_>) {
        let name = self.text(node);
        if name.is_empty() {
            return;
        }
        let link = self
            .index
            .resolve_in_crate(crate_idx, name, Want::Any, None, self.lang());
        self.link(node, link);
    }
}

/// Language-specific synthetic wrappers tried when `source` is a statement, expression, or
/// member-signature fragment that does not parse error-free at top level.
fn fragment_wrappers(lang: ApiLanguage) -> &'static [(&'static str, &'static str)] {
    match lang {
        ApiLanguage::Rust => &[
            ("fn __nv() {\n", "\n}"),
            ("", ";"),
            ("let __nv", ";"),
            ("struct __Nv {\n", "\n}"),
            ("trait __Nv {\n", ";\n}"),
        ],
        ApiLanguage::Cpp => &[
            ("void __nv() {\n", "\n}"),
            ("struct __Nv {\n", ";\n};"),
        ],
        ApiLanguage::Dart => &[
            ("void __nv() async {\n", "\n}"),
            ("class __Nv {\n", ";\n}"),
        ],
        ApiLanguage::TypeScript => &[
            ("class __Nv {\n", ";\n}"),
            ("interface __Nv {\n", ";\n}"),
            ("let __nv", ";"),
        ],
        ApiLanguage::Swift => &[
            ("struct __Nv {\n", "\n}"),
            ("func __nv() async throws {\n", "\n}"),
            ("let __nv", ""),
        ],
        ApiLanguage::Kotlin => &[
            ("class __Nv {\n", "\n}"),
            ("fun __nv() {\n", "\n}"),
            ("val __nv", ""),
        ],
    }
}

fn walk_type_identifiers<'a, 's>(ctx: &mut SemanticContext<'a, 's>, node: Node<'_>) {
    match node.kind() {
        "type_identifier" => {
            ctx.resolve_type_ident(node);
        }
        _ => {
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                walk_type_identifiers(ctx, child);
            }
        }
    }
}

fn count_errors(node: Node<'_>) -> usize {
    if !node.has_error() {
        return 0;
    }
    let mut n = usize::from(node.is_error() || node.is_missing());
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.has_error() {
            n += count_errors(child);
        }
    }
    n
}

/// Parses `source` in `lang`, trying lightweight synthetic wrappers when `source` is a bare
/// fragment or signature with top-level parse errors, returning `(parsed_text, base_offset, tree)`.
fn parse_best_cst(lang: ApiLanguage, source: &str) -> Option<(std::borrow::Cow<'_, str>, usize, Tree)> {
    let direct = parse_cst(lang, source)?;
    let mut best_errs = count_errors(direct.root_node());
    if best_errs == 0 {
        return Some((std::borrow::Cow::Borrowed(source), 0, direct));
    }
    let mut best: (std::borrow::Cow<'_, str>, usize, Tree) =
        (std::borrow::Cow::Borrowed(source), 0, direct);
    for &(prefix, suffix) in fragment_wrappers(lang) {
        let wrapped = format!("{prefix}{source}{suffix}");
        if let Some(tree) = parse_cst(lang, &wrapped) {
            let errs = count_errors(tree.root_node());
            if errs < best_errs {
                best_errs = errs;
                best = (std::borrow::Cow::Owned(wrapped), prefix.len(), tree);
                if errs == 0 {
                    break;
                }
            }
        }
    }
    Some(best)
}

/// Analyzes `source` in `scope.language` using Tree-sitter CSTs and [`SemanticContext`].
pub(crate) fn analyze<'a>(
    index: &'a ApiIndex,
    source: &str,
    scope: &ApiScope,
) -> Vec<CodeRef<'a>> {
    if source.trim().is_empty() {
        return Vec::new();
    }
    let Some((parsed_src, base_offset, tree)) = parse_best_cst(scope.language, source) else {
        return Vec::new();
    };
    let mut ctx = SemanticContext::new(index, scope, &parsed_src, base_offset, source.len());
    let root = tree.root_node();
    match scope.language {
        ApiLanguage::Rust => { let _ = rust::eval(&mut ctx, root, None, &[]); }
        ApiLanguage::Swift => { let _ = swift::eval(&mut ctx, root, None, &[]); }
        ApiLanguage::Kotlin => { let _ = kotlin::eval(&mut ctx, root, None, &[]); }
        ApiLanguage::Dart => { let _ = dart::eval(&mut ctx, root, None, &[]); }
        ApiLanguage::Cpp => { let _ = cpp::eval(&mut ctx, root, None, &[]); }
        ApiLanguage::TypeScript => { let _ = typescript::eval(&mut ctx, root, None, &[]); }
    }
    ctx.refs.sort_by_key(|r| r.range.start);
    ctx.refs.dedup_by(|b, a| b.range.start < a.range.end);
    ctx.refs
}
