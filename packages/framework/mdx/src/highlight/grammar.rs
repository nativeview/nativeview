//! `limn-hl` grammar resolution and token-kind mapping tables for [`super`].

#[cfg(all(feature = "highlight-core", not(feature = "highlight-full")))]
use std::sync::OnceLock;

#[cfg(feature = "highlight-core")]
use limn::{Grammar, Registry, TokenKind as LimnTokenKind};

#[cfg(feature = "highlight-core")]
use super::MdxTokenKind;

/// Normalize legacy language aliases not built into `limn-hl` without allocating.
#[cfg(feature = "highlight-core")]
#[inline]
pub(super) fn normalize_lang_tag(raw: &str) -> &str {
    let s = raw.trim();
    if s.eq_ignore_ascii_case("cmakelists") {
        "cmake"
    } else if s.eq_ignore_ascii_case("hxx") {
        "cpp"
    } else if s.eq_ignore_ascii_case("objc++") {
        "objcpp"
    } else if s.eq_ignore_ascii_case("m") {
        "objc"
    } else {
        s
    }
}

/// Resolve a common language tag directly to its individual lazy `limn::lang::<fn>()` grammar
/// without eagerly compiling the full `limn::lang::all()` registry.
#[cfg(feature = "highlight-core")]
fn resolve_direct_grammar(norm: &str) -> Option<&'static Grammar> {
    let mut buf = [0u8; 32];
    let bytes = norm.as_bytes();
    if bytes.is_empty() || bytes.len() > buf.len() {
        return None;
    }
    for (dst, &src) in buf.iter_mut().zip(bytes.iter()) {
        *dst = src.to_ascii_lowercase();
    }
    let lower = core::str::from_utf8(&buf[..bytes.len()]).ok()?;
    let g = match lower {
        // Core languages (always enabled under `highlight-core`, including all 6 SDK languages)
        "rs" | "rust" => limn::lang::rs(),
        "swift" => limn::lang::swift(),
        "kt" | "kts" | "kotlin" => limn::lang::kt(),
        "dart" => limn::lang::dart(),
        "c" | "h" => limn::lang::c(),
        "cpp" | "c++" | "cxx" | "cc" | "hpp" => limn::lang::cpp(),
        "ts" | "typescript" | "mts" | "cts" => limn::lang::ts(),
        "tsx" => limn::lang::tsx(),
        "js" | "javascript" | "mjs" | "cjs" => limn::lang::js(),
        "sh" | "bash" | "zsh" | "shell" | "console" => limn::lang::bash(),
        "diff" | "patch" => limn::lang::diff(),
        "toml" => limn::lang::toml(),
        "json" | "jsonc" | "json5" | "jsonl" | "ndjson" => limn::lang::json(),
        "yaml" | "yml" => limn::lang::yaml(),
        "sql" | "postgres" | "postgresql" | "psql" | "plsql" | "tsql" | "sqlite" | "mysql" => {
            limn::lang::sql()
        }
        "html" | "htm" | "xhtml" => limn::lang::html(),
        "xml" | "plist" => limn::lang::xml(),
        "css" => limn::lang::css(),
        "md" | "markdown" => limn::lang::md(),
        "mdx" => limn::lang::mdx(),
        // Extended languages (gated behind `highlight-full` so slim `wasm32` builds LTO-strip them)
        #[cfg(feature = "highlight-full")]
        "objc" | "objective-c" | "obj-c" => limn::lang::objc(),
        #[cfg(feature = "highlight-full")]
        "objcpp" | "objective-c++" | "obj-c++" | "mm" => limn::lang::objcpp(),
        #[cfg(feature = "highlight-full")]
        "go" | "golang" => limn::lang::go(),
        #[cfg(feature = "highlight-full")]
        "zig" => limn::lang::zig(),
        #[cfg(feature = "highlight-full")]
        "glsl" => limn::lang::glsl(),
        #[cfg(feature = "highlight-full")]
        "wgsl" => limn::lang::wgsl(),
        #[cfg(feature = "highlight-full")]
        "asm" => limn::lang::asm(),
        #[cfg(feature = "highlight-full")]
        "docker" | "dockerfile" => limn::lang::docker(),
        #[cfg(feature = "highlight-full")]
        "make" | "makefile" => limn::lang::make(),
        #[cfg(feature = "highlight-full")]
        "powershell" | "ps1" | "pwsh" => limn::lang::powershell(),
        #[cfg(feature = "highlight-full")]
        "http" => limn::lang::http(),
        #[cfg(feature = "highlight-full")]
        "log" => limn::lang::log(),
        #[cfg(feature = "highlight-full")]
        "cmake" => limn::lang::cmake(),
        #[cfg(feature = "highlight-full")]
        "ini" => limn::lang::ini(),
        #[cfg(feature = "highlight-full")]
        "proto" | "protobuf" => limn::lang::proto(),
        #[cfg(feature = "highlight-full")]
        "graphql" | "gql" => limn::lang::graphql(),
        #[cfg(feature = "highlight-full")]
        "svg" => limn::lang::svg(),
        #[cfg(feature = "highlight-full")]
        "scss" => limn::lang::scss(),
        #[cfg(feature = "highlight-full")]
        "sass" => limn::lang::sass(),
        #[cfg(feature = "highlight-full")]
        "mermaid" => limn::lang::mermaid(),
        #[cfg(feature = "highlight-full")]
        "tex" | "latex" => limn::lang::tex(),
        #[cfg(feature = "highlight-full")]
        "typst" | "typ" => limn::lang::typst(),
        #[cfg(feature = "highlight-full")]
        "java" => limn::lang::java(),
        #[cfg(feature = "highlight-full")]
        "cs" | "csharp" | "c#" => limn::lang::cs(),
        #[cfg(feature = "highlight-full")]
        "jsx" => limn::lang::jsx(),
        #[cfg(feature = "highlight-full")]
        "py" | "python" | "py3" => limn::lang::py(),
        #[cfg(feature = "highlight-full")]
        s if s.strip_suffix('3') == Some("python") => limn::lang::py(),
        #[cfg(feature = "highlight-full")]
        "rb" | "ruby" => limn::lang::rb(),
        #[cfg(feature = "highlight-full")]
        "lua" => limn::lang::lua(),
        #[cfg(feature = "highlight-full")]
        "nix" => limn::lang::nix(),
        #[cfg(feature = "highlight-full")]
        "perl" | "pl" => limn::lang::perl(),
        _ => return None,
    };
    Some(g)
}

/// Scoped embedded sub-language [`Registry`] containing only the grammars enabled by the current
/// Cargo feature set (so slim `wasm32` `highlight-core` builds never link `limn::lang::all()`).
#[cfg(all(feature = "highlight-core", not(feature = "highlight-full")))]
static CORE_EMBEDDED_REGISTRY: OnceLock<Registry> = OnceLock::new();

#[cfg(all(feature = "highlight-core", not(feature = "highlight-full")))]
fn core_embedded_registry() -> &'static Registry {
    CORE_EMBEDDED_REGISTRY.get_or_init(|| {
        Registry::new([
            limn::lang::rs().clone(),
            limn::lang::swift().clone(),
            limn::lang::kt().clone(),
            limn::lang::dart().clone(),
            limn::lang::c().clone(),
            limn::lang::cpp().clone(),
            limn::lang::ts().clone(),
            limn::lang::tsx().clone(),
            limn::lang::js().clone(),
            limn::lang::bash().clone(),
            limn::lang::diff().clone(),
            limn::lang::toml().clone(),
            limn::lang::json().clone(),
            limn::lang::yaml().clone(),
            limn::lang::sql().clone(),
            limn::lang::html().clone(),
            limn::lang::xml().clone(),
            limn::lang::css().clone(),
            limn::lang::md().clone(),
            limn::lang::mdx().clone(),
        ])
    })
}

/// Returns the scoped embedded sub-language [`Registry`] only for host grammars that can delegate
/// to nested languages (e.g. HTML `<script>`/`<style>`, Markdown/MDX fences, SVG).
#[cfg(feature = "highlight-core")]
#[inline]
pub(super) fn embedded_registry(grammar: &Grammar) -> Option<&'static Registry> {
    let embeds = matches!(
        grammar.name(),
        "html" | "xml" | "svg" | "md" | "mdx" | "svelte" | "vue" | "astro" | "php" | "jinja" | "erb"
    );
    if !embeds {
        return None;
    }
    #[cfg(feature = "highlight-full")]
    {
        Some(limn::lang::all())
    }
    #[cfg(not(feature = "highlight-full"))]
    {
        Some(core_embedded_registry())
    }
}

/// Eagerly initializes every grammar and embedded registry enabled by the current Cargo feature
/// set without pulling `limn::lang::all()` into lean `highlight-core` builds.
#[cfg(feature = "highlight-core")]
pub(super) fn warm_grammars() {
    #[cfg(feature = "highlight-full")]
    {
        let _ = limn::lang::all();
    }
    #[cfg(not(feature = "highlight-full"))]
    {
        let _ = core_embedded_registry();
    }
}

/// Resolve a fence language tag to a compiled `limn-hl` [`Grammar`] with zero allocations.
#[cfg(feature = "highlight-core")]
#[inline]
pub(super) fn resolve_grammar(lang_tag: Option<&str>) -> Option<&'static Grammar> {
    let raw = lang_tag?;
    let norm = normalize_lang_tag(raw);
    if norm.is_empty() || norm.len() > 32 {
        return None;
    }
    if norm.eq_ignore_ascii_case("plain")
        || norm.eq_ignore_ascii_case("text")
        || norm.eq_ignore_ascii_case("txt")
        || norm.eq_ignore_ascii_case("plaintext")
    {
        return None;
    }
    if let Some(g) = resolve_direct_grammar(norm) {
        return Some(g);
    }
    // Fallback for uncommon enabled grammars (e.g. `hcl`, `nginx`, `svelte`, `fortran`) in full builds.
    #[cfg(feature = "highlight-full")]
    {
        limn::lang::all().lookup(norm)
    }
    #[cfg(not(feature = "highlight-full"))]
    {
        None
    }
}

/// Branchless lookup table from `limn::TokenKind::index()` (`0..limn::KIND_COUNT`) to
/// [`MdxTokenKind`].
#[cfg(feature = "highlight-core")]
const LIMN_TOKEN_TABLE: [MdxTokenKind; limn::KIND_COUNT] = [
    MdxTokenKind::Plain,       // 0: Plain
    MdxTokenKind::Keyword,     // 1: Keyword
    MdxTokenKind::TypeName,    // 2: Type
    MdxTokenKind::TypeName,    // 3: Constant
    MdxTokenKind::Number,      // 4: Number
    MdxTokenKind::StringLit,   // 5: String
    MdxTokenKind::StringLit,   // 6: Escape
    MdxTokenKind::Comment,     // 7: Comment
    MdxTokenKind::Function,    // 8: Func
    MdxTokenKind::Macro,       // 9: Variable
    MdxTokenKind::Attribute,   // 10: Property
    MdxTokenKind::Punctuation, // 11: Operator
    MdxTokenKind::Punctuation, // 12: Punctuation
    MdxTokenKind::Attribute,   // 13: Section
    MdxTokenKind::DiffAdd,     // 14: Inserted
    MdxTokenKind::DiffDel,     // 15: Deleted
    MdxTokenKind::Plain,       // 16: Error
];

/// Classify one `limn-hl` token into [`MdxTokenKind`] with language-specific macro/attribute rules.
#[cfg(feature = "highlight-core")]
#[inline]
pub(super) fn classify_limn_token(
    tok_kind: LimnTokenKind,
    text: &str,
    is_rust: bool,
    is_swift: bool,
    is_objc: bool,
) -> MdxTokenKind {
    let base = LIMN_TOKEN_TABLE[tok_kind.index()];
    let is_macro = (is_rust && tok_kind == LimnTokenKind::Func && text.ends_with('!'))
        || (is_swift && tok_kind == LimnTokenKind::Keyword && text.starts_with('#'));
    let is_attr = (text.starts_with('#')
        && matches!(tok_kind, LimnTokenKind::Keyword | LimnTokenKind::Constant))
        || (!is_objc
            && text.starts_with('@')
            && matches!(
                tok_kind,
                LimnTokenKind::Keyword
                    | LimnTokenKind::Type
                    | LimnTokenKind::Constant
                    | LimnTokenKind::Func
                    | LimnTokenKind::Variable
            ));
    if is_macro {
        MdxTokenKind::Macro
    } else if is_attr {
        MdxTokenKind::Attribute
    } else if is_rust && tok_kind == LimnTokenKind::Variable {
        // limn tags Rust bindings and some type positions (`&[CameraDeviceInfo]`) as variables:
        // capitalized ones are types, the rest plain bindings (never macro-colored).
        if text.as_bytes().first().is_some_and(u8::is_ascii_uppercase) {
            MdxTokenKind::TypeName
        } else {
            MdxTokenKind::Plain
        }
    } else {
        base
    }
}
