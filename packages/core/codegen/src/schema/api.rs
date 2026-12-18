//! Structured public API surface emitted alongside [`super::export::GeneratedFile`]s for each
//! target language. Consumed by documentation generators (`ApiIndex` shards) so every language's
//! API signatures and `///` doc comments come straight from the emitters with zero hand-typing.

use serde::{Deserialize, Serialize};

use crate::schema::hybrid::HybridTarget;

/// Structural kind of one public API item emitted for a target language.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GeneratedApiKind {
    /// Unified caller client class / struct (`<Pascal>Client`).
    Client,
    /// Host-implementer protocol / interface (`Hybrid<Pascal>Host`).
    HostProtocol,
    /// Callable method on a client or host protocol.
    Method,
    /// Typed event stream / subscription item.
    Event,
    /// Generated data struct / interface / data class.
    Struct,
    /// Generated field of a struct.
    Field,
    /// Generated enum type.
    Enum,
    /// Generated variant of an enum.
    Variant,
    /// Generated constant (service ID, schema hash, method/event ID).
    Constant,
    /// Generated `#[batchable]` command-buffer builder.
    BatchBuilder,
}

/// One public API item emitted by a target language emitter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GeneratedApiItem {
    /// Unqualified item name in the target language (e.g. `"ClipboardClient"`, `"readText"`).
    pub name: String,
    /// Enclosing type/namespace name if this item is a member (e.g. `Some("ClipboardClient")`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// Structural kind of the item.
    pub kind: GeneratedApiKind,
    /// Rendered declaration signature in the target language.
    pub signature: String,
    /// Documentation text carried verbatim from the spec's `///` comments, if present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc: Option<String>,
}

/// Structured public API inventory produced alongside [`super::export::GeneratedFile`]s for one
/// spec and one target language.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GeneratedApi {
    /// Canonical lowercase language slug (`"swift"`, `"kotlin"`, `"dart"`, `"cpp"`, `"typescript"`).
    pub language: String,
    /// Spec namespace / stem (e.g. `"clipboard"`).
    pub namespace: String,
    /// Public API items in deterministic emission order.
    pub items: Vec<GeneratedApiItem>,
}

/// Canonical lowercase slug for a [`HybridTarget`] used in [`GeneratedApi::language`].
#[must_use]
pub const fn hybrid_target_slug(target: HybridTarget) -> &'static str {
    match target {
        HybridTarget::Cpp => "cpp",
        HybridTarget::Swift => "swift",
        HybridTarget::Kotlin => "kotlin",
        HybridTarget::Dart => "dart",
        HybridTarget::TypeScript => "typescript",
    }
}

/// Rewrites Rust-specific doc-comment tokens (`Ok(None)`, `None`, `InvalidArg`, etc.) into
/// target-language idioms so generated SDK docs and [`GeneratedApi`] never leak Rust jargon.
#[must_use]
pub fn sanitize_sdk_doc(raw: &str, language: &str) -> String {
    let (null_lit, invalid_arg) = match language {
        "swift" => ("nil", "ModStatus.invalidArg"),
        "kotlin" => ("null", "WireCodec.ModStatus.INVALID_ARG"),
        "dart" => ("null", "ModStatus.invalidArg"),
        "cpp" => ("std::nullopt", "NV_MOD_INVALID_ARG"),
        "typescript" => ("null", "ModStatus.InvalidArg"),
        _ => ("null", "InvalidArg"),
    };
    raw.replace("`Ok(None)`", &format!("`{null_lit}`"))
        .replace("Ok(None)", &format!("`{null_lit}`"))
        .replace("`Ok(())`", "succeeds")
        .replace("Ok(())", "succeeds")
        .replace("`Err(InvalidArg)`", &format!("`{invalid_arg}`"))
        .replace("Err(InvalidArg)", &format!("`{invalid_arg}`"))
        .replace("`InvalidArg`", &format!("`{invalid_arg}`"))
        .replace("`None`", &format!("`{null_lit}`"))
}

impl GeneratedApi {
    /// Creates an empty [`GeneratedApi`] for `target` and `namespace`.
    #[must_use]
    pub fn new(target: HybridTarget, namespace: impl Into<String>) -> Self {
        Self {
            language: hybrid_target_slug(target).to_owned(),
            namespace: namespace.into(),
            items: Vec::new(),
        }
    }

    /// Records a top-level public API item (sanitizing Rust-specific doc jargon for `self.language`).
    pub fn push(
        &mut self,
        name: impl Into<String>,
        kind: GeneratedApiKind,
        signature: impl Into<String>,
        doc: Option<&str>,
    ) {
        self.items.push(GeneratedApiItem {
            name: name.into(),
            parent: None,
            kind,
            signature: signature.into(),
            doc: doc.map(|d| sanitize_sdk_doc(d, &self.language)),
        });
    }

    /// Records a member API item scoped under `parent` (e.g. a client method or enum variant).
    pub fn push_member(
        &mut self,
        parent: impl Into<String>,
        name: impl Into<String>,
        kind: GeneratedApiKind,
        signature: impl Into<String>,
        doc: Option<&str>,
    ) {
        self.items.push(GeneratedApiItem {
            name: name.into(),
            parent: Some(parent.into()),
            kind,
            signature: signature.into(),
            doc: doc.map(|d| sanitize_sdk_doc(d, &self.language)),
        });
    }
}

/// Writes `/// ...` doc comments (Swift, Dart, C++) when `doc` is present.
pub(crate) fn write_triple_slash_doc(
    out: &mut crate::writer::CodeWriter,
    indent: &str,
    doc: Option<&str>,
) {
    let Some(text) = doc else { return };
    for line in text.lines() {
        if line.is_empty() {
            writeln!(out, "{indent}///");
        } else {
            writeln!(out, "{indent}/// {line}");
        }
    }
}

/// Writes sanitized `/// ...` doc comments for `language` (Swift, Dart, C++).
pub(crate) fn write_sdk_triple_slash_doc(
    out: &mut crate::writer::CodeWriter,
    indent: &str,
    doc: Option<&str>,
    language: &str,
) {
    let Some(text) = doc else { return };
    let clean = sanitize_sdk_doc(text, language);
    write_triple_slash_doc(out, indent, Some(&clean));
}

/// Writes `/** ... */` doc comments (TypeScript, Kotlin) when `doc` is present.
pub(crate) fn write_block_doc(
    out: &mut crate::writer::CodeWriter,
    indent: &str,
    doc: Option<&str>,
) {
    let Some(text) = doc else { return };
    let lines: Vec<&str> = text.lines().collect();
    if lines.len() == 1 {
        let escaped = lines[0].replace("*/", "* /");
        writeln!(out, "{indent}/** {escaped} */");
    } else if !lines.is_empty() {
        writeln!(out, "{indent}/**");
        for line in lines {
            let escaped = line.replace("*/", "* /");
            if escaped.is_empty() {
                writeln!(out, "{indent} *");
            } else {
                writeln!(out, "{indent} * {escaped}");
            }
        }
        writeln!(out, "{indent} */");
    }
}

/// Writes sanitized `/** ... */` doc comments for `language` (TypeScript, Kotlin).
pub(crate) fn write_sdk_block_doc(
    out: &mut crate::writer::CodeWriter,
    indent: &str,
    doc: Option<&str>,
    language: &str,
) {
    let Some(text) = doc else { return };
    let clean = sanitize_sdk_doc(text, language);
    write_block_doc(out, indent, Some(&clean));
}
