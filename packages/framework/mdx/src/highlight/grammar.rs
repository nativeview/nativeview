//! `limn-hl` grammar resolution and token-kind mapping tables for [`super`].

#[cfg(feature = "highlight-core")]
use limn::{Grammar, TokenKind as LimnTokenKind};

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
        // lang-systems
        "rs" | "rust" => limn::lang::rs(),
        "c" | "h" => limn::lang::c(),
        "cpp" | "c++" | "cxx" | "cc" | "hpp" => limn::lang::cpp(),
        "objc" | "objective-c" | "obj-c" => limn::lang::objc(),
        "objcpp" | "objective-c++" | "obj-c++" | "mm" => limn::lang::objcpp(),
        "go" | "golang" => limn::lang::go(),
        "zig" => limn::lang::zig(),
        "glsl" => limn::lang::glsl(),
        "wgsl" => limn::lang::wgsl(),
        "asm" => limn::lang::asm(),
        // lang-shell
        "sh" | "bash" | "zsh" | "shell" | "console" => limn::lang::bash(),
        "diff" | "patch" => limn::lang::diff(),
        "docker" | "dockerfile" => limn::lang::docker(),
        "make" | "makefile" => limn::lang::make(),
        "powershell" | "ps1" | "pwsh" => limn::lang::powershell(),
        "http" => limn::lang::http(),
        "log" => limn::lang::log(),
        // lang-data
        "toml" => limn::lang::toml(),
        "json" | "jsonc" | "json5" | "jsonl" | "ndjson" => limn::lang::json(),
        "yaml" | "yml" => limn::lang::yaml(),
        "cmake" => limn::lang::cmake(),
        "sql" | "postgres" | "postgresql" | "psql" | "plsql" | "tsql" | "sqlite" | "mysql" => {
            limn::lang::sql()
        }
        "ini" => limn::lang::ini(),
        "proto" | "protobuf" => limn::lang::proto(),
        "graphql" | "gql" => limn::lang::graphql(),
        // lang-web
        "html" | "htm" | "xhtml" => limn::lang::html(),
        "xml" | "plist" => limn::lang::xml(),
        "svg" => limn::lang::svg(),
        "css" => limn::lang::css(),
        "scss" => limn::lang::scss(),
        "sass" => limn::lang::sass(),
        // lang-docs
        "md" | "markdown" | "mdx" => limn::lang::md(),
        "mermaid" => limn::lang::mermaid(),
        "tex" | "latex" => limn::lang::tex(),
        "typst" | "typ" => limn::lang::typst(),
        // lang-app / lang-js / lang-scripting (gated behind `highlight-full`)
        #[cfg(feature = "highlight-full")]
        "swift" => limn::lang::swift(),
        #[cfg(feature = "highlight-full")]
        "kt" | "kts" | "kotlin" => limn::lang::kt(),
        #[cfg(feature = "highlight-full")]
        "java" => limn::lang::java(),
        #[cfg(feature = "highlight-full")]
        "dart" => limn::lang::dart(),
        #[cfg(feature = "highlight-full")]
        "cs" | "csharp" | "c#" => limn::lang::cs(),
        #[cfg(feature = "highlight-full")]
        "ts" | "typescript" | "mts" | "cts" => limn::lang::ts(),
        #[cfg(feature = "highlight-full")]
        "tsx" => limn::lang::tsx(),
        #[cfg(feature = "highlight-full")]
        "js" | "javascript" | "mjs" | "cjs" => limn::lang::js(),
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
    // Fallback for uncommon enabled grammars (e.g. `hcl`, `nginx`, `svelte`, `fortran`).
    limn::lang::all().lookup(norm)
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
