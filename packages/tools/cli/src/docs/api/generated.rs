//! Loader for codegen-produced per-language API metadata alongside the rustdoc JSON path.
//!
//! Reads `*.json` files (single [`GeneratedCrateApi`] object or array of objects) and pre-encoded
//! `*.nv-api` shards from `<target>/nv-docs-api/generated/` (or `--generated-dir`) and merges them
//! into the unified [`ApiIndex`] without clobbering Rust or other languages.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use nativeview_mdx::{
    ApiIndex, ApiItemKind, ApiLanguage, ApiMemberKind, GeneratedApiItem, GeneratedApiMember,
    GeneratedCrateApi,
};

/// Default directory under `<target-dir>` scanned for codegen-produced API files.
pub(crate) fn default_generated_api_dir(target_dir: &Path) -> PathBuf {
    target_dir.join("nv-docs-api").join("generated")
}

/// Summary of codegen-produced API items merged into an [`ApiIndex`].
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct GeneratedLoadSummary {
    pub files: usize,
    pub crates: usize,
    pub items: usize,
}

/// Loads all codegen-produced API files from `dir` into `index`.
///
/// Missing default directories return `Ok(Default::default())`; an explicit `--generated-dir` that
/// does not exist returns an error.
pub(crate) fn load_generated_dir(
    dir: &Path,
    explicit: bool,
    pkg_meta: &HashMap<String, (String, bool)>,
    index: &mut ApiIndex,
) -> Result<GeneratedLoadSummary, String> {
    if !dir.is_dir() {
        if explicit {
            return Err(format!("generated API directory not found: {}", dir.display()));
        }
        return Ok(GeneratedLoadSummary::default());
    }

    let mut paths: Vec<PathBuf> = Vec::new();
    collect_files(dir, &mut paths)?;
    paths.sort();

    let mut summary = GeneratedLoadSummary::default();
    for path in paths {
        match path.extension().and_then(|e| e.to_str()) {
            Some("json") => {
                let raw = fs::read_to_string(&path)
                    .map_err(|e| format!("read {}: {e}", path.display()))?;
                let apis = parse_generated_json(&raw)
                    .map_err(|e| format!("parse {}: {e}", path.display()))?;
                summary.files += 1;
                for api in apis {
                    let (version, published) = pkg_meta
                        .get(&api.crate_name)
                        .map(|(v, p)| (v.as_str(), *p))
                        .unwrap_or(("0.1.0", false));
                    summary.crates += 1;
                    summary.items += api.items.len();
                    index.merge_generated_api(api, version, published);
                }
            }
            Some("nv-api") => {
                let bytes =
                    fs::read(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
                let shard = ApiIndex::decode(&bytes)
                    .map_err(|e| format!("decode {}: {e}", path.display()))?;
                summary.files += 1;
                summary.crates += shard.crates.len();
                summary.items += shard.items.len();
                *index = index.merge_crate_shard(&shard);
            }
            _ => {}
        }
    }

    Ok(summary)
}

fn collect_files(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    let entries =
        fs::read_dir(dir).map_err(|e| format!("read_dir {}: {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("read_dir entry in {}: {e}", dir.display()))?;
        let path = entry.path();
        if path.is_dir() {
            collect_files(&path, out)?;
        } else if path.is_file() {
            out.push(path);
        }
    }
    Ok(())
}

/// Parses one JSON document containing either a single [`GeneratedCrateApi`] object or a JSON
/// array of [`GeneratedCrateApi`] objects.
pub(crate) fn parse_generated_json(raw: &str) -> Result<Vec<GeneratedCrateApi>, String> {
    let value: serde_json::Value =
        serde_json::from_str(raw).map_err(|e| format!("invalid JSON: {e}"))?;
    match value {
        serde_json::Value::Array(arr) => arr.iter().map(parse_crate_api).collect(),
        serde_json::Value::Object(_) => Ok(vec![parse_crate_api(&value)?]),
        _ => Err("expected JSON object or array of generated crate APIs".to_owned()),
    }
}

fn parse_crate_api(val: &serde_json::Value) -> Result<GeneratedCrateApi, String> {
    let crate_name = req_str(val, "crate_name")?;
    let lang_raw = req_str(val, "language")?;
    let language = ApiLanguage::parse(lang_raw)
        .ok_or_else(|| format!("unknown API language `{lang_raw}` for `{crate_name}`"))?;
    let module_name = opt_str(val, "module_name").unwrap_or_default().to_owned();
    let docs = opt_str(val, "docs").unwrap_or_default().to_owned();
    let items_val = val
        .get("items")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| format!("missing `items` array for `{crate_name}` ({lang_raw})"))?;

    let mut items = Vec::with_capacity(items_val.len());
    for item_val in items_val {
        items.push(parse_item(item_val)?);
    }

    Ok(GeneratedCrateApi {
        crate_name: crate_name.to_owned(),
        language,
        module_name,
        docs,
        items,
    })
}

fn parse_item(val: &serde_json::Value) -> Result<GeneratedApiItem, String> {
    let kind_raw = req_str(val, "kind")?;
    let kind = parse_item_kind(kind_raw)
        .ok_or_else(|| format!("unknown API item kind `{kind_raw}`"))?;
    let name = req_str(val, "name")?.to_owned();
    let module_path = opt_str(val, "module_path").unwrap_or_default().to_owned();
    let signature = req_str(val, "signature")?.to_owned();
    let docs = opt_str(val, "docs").unwrap_or_default().to_owned();
    let source_file = opt_str(val, "source_file").unwrap_or_default().to_owned();
    let source_line = val
        .get("source_line")
        .and_then(serde_json::Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
        .unwrap_or(0);
    let mut members = Vec::new();
    if let Some(arr) = val.get("members").and_then(serde_json::Value::as_array) {
        for m in arr {
            members.push(parse_member(m)?);
        }
    }
    Ok(GeneratedApiItem {
        kind,
        name,
        module_path,
        signature,
        docs,
        source_file,
        source_line,
        members,
    })
}

fn parse_member(val: &serde_json::Value) -> Result<GeneratedApiMember, String> {
    let kind_raw = req_str(val, "kind")?;
    let kind = parse_member_kind(kind_raw)
        .ok_or_else(|| format!("unknown API member kind `{kind_raw}`"))?;
    Ok(GeneratedApiMember {
        kind,
        name: req_str(val, "name")?.to_owned(),
        signature: req_str(val, "signature")?.to_owned(),
        docs: opt_str(val, "docs").unwrap_or_default().to_owned(),
    })
}

fn req_str<'a>(val: &'a serde_json::Value, key: &str) -> Result<&'a str, String> {
    val.get(key)
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| format!("missing string field `{key}`"))
}

fn opt_str<'a>(val: &'a serde_json::Value, key: &str) -> Option<&'a str> {
    val.get(key).and_then(serde_json::Value::as_str)
}

fn parse_item_kind(raw: &str) -> Option<ApiItemKind> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "mod" | "module" | "namespace" => Some(ApiItemKind::Module),
        "struct" | "data_class" => Some(ApiItemKind::Struct),
        "class" => Some(ApiItemKind::Class),
        "enum" => Some(ApiItemKind::Enum),
        "trait" => Some(ApiItemKind::Trait),
        "interface" | "protocol" => Some(ApiItemKind::Interface),
        "fn" | "func" | "fun" | "function" => Some(ApiItemKind::Function),
        "macro" => Some(ApiItemKind::Macro),
        "type" | "type_alias" | "typealias" | "typedef" | "using" => Some(ApiItemKind::TypeAlias),
        "const" | "constant" | "static" => Some(ApiItemKind::Constant),
        _ => None,
    }
}

fn parse_member_kind(raw: &str) -> Option<ApiMemberKind> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "field" | "property" | "prop" => Some(ApiMemberKind::Field),
        "variant" | "case" | "enum_case" => Some(ApiMemberKind::Variant),
        "method" | "func" | "fun" | "function" => Some(ApiMemberKind::Method),
        "assoc_type" | "associatedtype" | "type" => Some(ApiMemberKind::AssocType),
        "assoc_const" | "associatedconstant" | "const" => Some(ApiMemberKind::AssocConst),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_generated_json_and_merges_alongside_rust_items() {
        let dir = std::env::temp_dir().join(format!("nv_cli_gen_api_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("mkdir");
        fs::write(
            dir.join("clipboard.swift.json"),
            r#"{
              "crate_name": "nativeview-clipboard",
              "language": "swift",
              "module_name": "NativeViewClipboard",
              "docs": "Clipboard access on Apple platforms.",
              "items": [
                {
                  "kind": "class",
                  "name": "ClipboardClient",
                  "signature": "public final class ClipboardClient",
                  "docs": "Reads and writes text and images on the system clipboard.",
                  "source_file": "packages/modules/clipboard/src/spec.rs",
                  "source_line": 10,
                  "members": [
                    {
                      "kind": "method",
                      "name": "readText",
                      "signature": "public func readText() throws -> String?",
                      "docs": "Returns the current plain-text clipboard entry."
                    }
                  ]
                }
              ]
            }"#,
        )
        .expect("write json");

        let mut index = ApiIndex::default();
        let pkg_meta = HashMap::from([("nativeview-clipboard".to_owned(), ("0.2.0".to_owned(), true))]);
        let summary = load_generated_dir(&dir, true, &pkg_meta, &mut index).expect("load");
        assert_eq!(summary.files, 1);
        assert_eq!(summary.crates, 1);
        assert_eq!(summary.items, 1);
        assert_eq!(index.crates.len(), 1);
        assert_eq!(index.crates[0].version, "0.2.0");
        assert!(index.crates[0].published);
        assert!(index.crate_has_language(0, ApiLanguage::Swift));
        assert!(!index.crate_has_language(0, ApiLanguage::Rust));

        let _ = fs::remove_dir_all(&dir);
    }
}
