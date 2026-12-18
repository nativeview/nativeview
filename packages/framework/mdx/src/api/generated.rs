//! Consumer schema for codegen-produced per-language API metadata.
//!
//! Kept minimal and serialization-free so `nativeview-codegen` emitters can construct
//! [`GeneratedCrateApi`] directly (or emit matching JSON consumed by `cargo nv docs api`) and
//! merge it into [`ApiIndex`] alongside rustdoc JSON output.

use crate::api::{
    ApiCrate, ApiIndex, ApiItem, ApiItemKind, ApiLanguage, ApiMember, ApiMemberKind,
    first_doc_summary,
};

/// Structured API surface emitted by a language codegen target for one crate/module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedCrateApi {
    /// Cargo package name (e.g. `"nativeview-clipboard"`).
    pub crate_name: String,
    /// Target SDK language of every item in [`Self::items`].
    pub language: ApiLanguage,
    /// Language-native module/package/namespace name (e.g. `"NativeViewClipboard"`).
    pub module_name: String,
    /// Optional crate/module-level documentation markdown.
    pub docs: String,
    /// Top-level public API items emitted for this language.
    pub items: Vec<GeneratedApiItem>,
}

/// One top-level public API item emitted by a language codegen target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedApiItem {
    /// Item kind (`Class`, `Struct`, `Interface`, `Enum`, `Function`, …).
    pub kind: ApiItemKind,
    /// Unqualified public item name in the target language.
    pub name: String,
    /// Optional module/namespace path relative to the package root.
    pub module_path: String,
    /// Formatted declaration signature in the target language.
    pub signature: String,
    /// Full markdown documentation carried from the spec `///` comments.
    pub docs: String,
    /// Repository-relative spec or source file path (empty if unknown).
    pub source_file: String,
    /// 1-based line number in [`Self::source_file`] (`0` if unknown).
    pub source_line: u32,
    /// Public fields, variants, methods, and associated items.
    pub members: Vec<GeneratedApiMember>,
}

/// One member (method, property/field, enum case) emitted inside a [`GeneratedApiItem`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedApiMember {
    /// Member kind.
    pub kind: ApiMemberKind,
    /// Unqualified member name in the target language.
    pub name: String,
    /// Formatted member signature in the target language.
    pub signature: String,
    /// Full markdown documentation carried from the spec `///` comments.
    pub docs: String,
}

impl ApiIndex {
    /// Builds a single-crate, single-language [`ApiIndex`] shard from codegen output.
    #[must_use]
    pub fn from_generated(api: GeneratedCrateApi, version: &str, published: bool) -> Self {
        let mut index = Self::default();
        index.merge_generated_api(api, version, published);
        index
    }

    /// Merges codegen-produced API items for `(api.crate_name, api.language)` into `self`.
    ///
    /// Replaces any prior items for the same `(crate, language)` while leaving items in all other
    /// languages intact. Must be called before querying `self`'s lookup tables (or clone `self`).
    pub fn merge_generated_api(
        &mut self,
        api: GeneratedCrateApi,
        version: &str,
        published: bool,
    ) {
        let lib_name = if api.module_name.is_empty() {
            api.crate_name.replace('-', "_")
        } else {
            api.module_name
        };
        let crate_idx = match self.crates.iter().position(|c| c.name == api.crate_name) {
            Some(idx) => {
                if self.crates[idx].docs.is_empty() && !api.docs.is_empty() {
                    self.crates[idx].summary = first_doc_summary(&api.docs);
                    self.crates[idx].docs = api.docs;
                }
                idx
            }
            None => {
                let summary = first_doc_summary(&api.docs);
                self.crates.push(ApiCrate {
                    name: api.crate_name,
                    lib_name,
                    version: version.to_owned(),
                    summary,
                    docs: api.docs,
                    published,
                });
                self.crates.len() - 1
            }
        };
        let Ok(crate_u16) = u16::try_from(crate_idx) else {
            return;
        };

        self.items
            .retain(|it| !(it.crate_idx == crate_u16 && it.language == api.language));

        for item in api.items {
            let summary = first_doc_summary(&item.docs);
            let members = item
                .members
                .into_iter()
                .map(|m| ApiMember {
                    kind: m.kind,
                    name: m.name,
                    signature: m.signature,
                    summary: first_doc_summary(&m.docs),
                    docs: m.docs,
                })
                .collect();
            self.items.push(ApiItem {
                crate_idx: crate_u16,
                language: api.language,
                kind: item.kind,
                name: item.name,
                module_path: item.module_path,
                signature: item.signature,
                summary,
                docs: item.docs,
                source_file: item.source_file,
                source_line: item.source_line,
                members,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_multiple_languages_without_clobbering_other_languages() {
        let mut idx = ApiIndex::default();
        idx.merge_generated_api(
            GeneratedCrateApi {
                crate_name: "nativeview-clipboard".into(),
                language: ApiLanguage::Swift,
                module_name: "NativeViewClipboard".into(),
                docs: "Cross-platform clipboard access.".into(),
                items: vec![GeneratedApiItem {
                    kind: ApiItemKind::Class,
                    name: "ClipboardClient".into(),
                    module_path: String::new(),
                    signature: "public final class ClipboardClient".into(),
                    docs: "Reads and writes the system clipboard.".into(),
                    source_file: "packages/modules/clipboard/src/spec.rs".into(),
                    source_line: 12,
                    members: vec![GeneratedApiMember {
                        kind: ApiMemberKind::Method,
                        name: "readText".into(),
                        signature: "public func readText() throws -> String?".into(),
                        docs: "Reads UTF-8 text from the clipboard.".into(),
                    }],
                }],
            },
            "0.1.0",
            false,
        );
        idx.merge_generated_api(
            GeneratedCrateApi {
                crate_name: "nativeview-clipboard".into(),
                language: ApiLanguage::Kotlin,
                module_name: "io.github.nativeview.clipboard".into(),
                docs: String::new(),
                items: vec![GeneratedApiItem {
                    kind: ApiItemKind::Class,
                    name: "ClipboardClient".into(),
                    module_path: String::new(),
                    signature: "class ClipboardClient(transport: NvTransport)".into(),
                    docs: "Reads and writes the system clipboard.".into(),
                    source_file: "packages/modules/clipboard/src/spec.rs".into(),
                    source_line: 12,
                    members: vec![GeneratedApiMember {
                        kind: ApiMemberKind::Method,
                        name: "readText".into(),
                        signature: "fun readText(): String?".into(),
                        docs: "Reads UTF-8 text from the clipboard.".into(),
                    }],
                }],
            },
            "0.1.0",
            false,
        );

        assert_eq!(idx.crates.len(), 1);
        assert_eq!(idx.crate_languages(0), vec![ApiLanguage::Swift, ApiLanguage::Kotlin]);
        assert!(!idx.crate_has_language(0, ApiLanguage::Rust));
        assert!(idx.crate_has_language(0, ApiLanguage::Swift));
        assert!(idx.crate_has_language(0, ApiLanguage::Kotlin));
        assert_eq!(idx.items_for_crate_in(0, ApiLanguage::Swift).count(), 1);
        assert_eq!(idx.items_for_crate_in(0, ApiLanguage::Kotlin).count(), 1);

        let encoded = idx.encode().expect("encode");
        let decoded = ApiIndex::decode(&encoded).expect("decode");
        assert_eq!(decoded, idx);
    }
}
