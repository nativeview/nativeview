//! Identifiers: which names JavaScript accepts as written and how any other is made into one.

/// Whether `name` can be written without quotes as a member name or an object key.
///
/// Reserved words are rejected even though modern JavaScript allows them in both positions,
/// so that the output stays valid under any parser.
pub fn is_plain_ident(name: &str) -> bool {
    let mut chars = name.chars();
    let valid = match chars.next() {
        Some(c) => c.is_ascii_alphabetic() || c == '_' || c == '$',
        None => false,
    };
    valid && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$') && !is_reserved(name)
}

/// Whether `name` is a JavaScript reserved word.
pub fn is_reserved(name: &str) -> bool {
    matches!(
        name,
        "await"
            | "break"
            | "case"
            | "catch"
            | "class"
            | "const"
            | "continue"
            | "debugger"
            | "default"
            | "delete"
            | "do"
            | "else"
            | "enum"
            | "export"
            | "extends"
            | "false"
            | "finally"
            | "for"
            | "function"
            | "if"
            | "implements"
            | "import"
            | "in"
            | "instanceof"
            | "interface"
            | "let"
            | "new"
            | "null"
            | "package"
            | "private"
            | "protected"
            | "public"
            | "return"
            | "static"
            | "super"
            | "switch"
            | "this"
            | "throw"
            | "true"
            | "try"
            | "typeof"
            | "var"
            | "void"
            | "while"
            | "with"
            | "yield"
    )
}

/// Turns an arbitrary name into a usable JavaScript identifier.
///
/// Characters outside `[A-Za-z0-9_$]` become `_`, so a Rust path separator `::` turns into
/// `__`. A name that starts with a digit or that collides with a reserved word is prefixed
/// with `_`. The mapping is not injective: append a hash when uniqueness matters.
pub fn sanitize_ident(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 1);
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '$' {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    if out.is_empty() || out.starts_with(|c: char| c.is_ascii_digit()) || is_reserved(&out) {
        out.insert(0, '_');
    }
    out
}
