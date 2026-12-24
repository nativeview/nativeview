//! Identifier and size rules every flat descriptor obeys, so the generated code compiles in every
//! target language.

use crate::abi::spell;

/// Upper bound on wire element/op/depth/string byte counts so `count * 8` and `(bytes + 3) & ~3`
/// always fit signed 32-bit `int` across Java, Dart, Swift (`arm64_32`), C++, and TypeScript
/// without overflow.
pub(in crate::abi) const MAX_SAFE_COUNT: u32 = 0x0FFF_FFFF;

/// Reserved words across C++, Swift, Java, Dart, and TypeScript that cannot be op or field names.
const RESERVED_NAMES: &[&str] = &[
    "abstract", "as", "assert", "async", "auto", "await", "bool", "boolean", "break", "byte",
    "case", "catch", "char", "class", "const", "continue", "debugger", "default", "defer",
    "deinit", "delete", "do", "double", "else", "enum", "export", "extends", "extension",
    "extern", "fallthrough", "false", "final", "finally", "float", "for", "func", "function",
    "goto", "guard", "if", "implements", "import", "in", "init", "inline", "inout", "instanceof",
    "int", "interface", "internal", "is", "let", "long", "mutating", "namespace", "native", "new",
    "nil", "noexcept", "none", "null", "nullptr", "operator", "override", "package", "private",
    "protected", "protocol", "public", "register", "repeat", "rethrow", "rethrows", "return",
    "self", "short", "signed", "sizeof", "static", "struct", "subscript", "super", "switch",
    "synchronized", "template", "this", "throw", "throws", "transient", "true", "try",
    "typealias", "typedef", "typename", "typeof", "union", "unsigned", "using", "var", "virtual",
    "void", "volatile", "where", "while", "with", "yield",
];

/// Whether `name` is a keyword in one of the target languages.
pub(in crate::abi) fn is_reserved_name(name: &str) -> bool {
    RESERVED_NAMES.contains(&name)
}

/// `MAX_OPS` -> `MaxOps`.
pub(in crate::abi) fn screaming_to_pascal(s: &str) -> String {
    let mut out = spell::camel(s);
    if let Some(first) = out.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    out
}

/// `[A-Z][A-Za-z0-9]*`.
pub(in crate::abi) fn is_pascal_ident(s: &str) -> bool {
    let mut chars = s.chars();
    chars.next().is_some_and(|c| c.is_ascii_uppercase())
        && chars.all(|c| c.is_ascii_alphanumeric())
}

/// `[a-z][a-z0-9_]*`.
pub(in crate::abi) fn is_snake_ident(s: &str) -> bool {
    let mut chars = s.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// `[A-Z][A-Z0-9_]*`.
pub(in crate::abi) fn is_screaming_ident(s: &str) -> bool {
    let mut chars = s.chars();
    chars.next().is_some_and(|c| c.is_ascii_uppercase())
        && chars.all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}
