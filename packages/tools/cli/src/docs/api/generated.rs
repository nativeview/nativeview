//! Direct `nativeview-codegen` [`GeneratedApi`] consumer for multi-language [`ApiIndex`] shards.
//!
//! 1. Extracts real Swift, Kotlin, Dart, C++, and TypeScript [`GeneratedApi`] inventories straight
//!    from `nativeview-codegen` (`parse_hybrid_rust_spec_file` + `generate_hybrid_target`) for
//!    every selected workspace package that ships `src/spec.rs`.
//! 2. Optionally layers `*.json` files serialized from [`GeneratedApi`] (single object or array,
//!    with optional `"crate_name"` / `"source_file"` envelope fields) and pre-encoded `*.nv-api`
//!    shards from `<target>/nv-docs-api/generated/` (or `--generated-dir`) into [`ApiIndex`].

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use nativeview_codegen::{
    GeneratedApi, GeneratedApiKind, HybridTarget, generate_hybrid_target, naming,
    parse_hybrid_rust_spec_file,
};
use nativeview_mdx::{
    ApiCrate, ApiIndex, ApiItem, ApiItemKind, ApiLanguage, ApiMember, ApiMemberKind,
    first_doc_summary,
};
use serde::Deserialize;

/// Foreign SDK codegen targets emitted alongside rustdoc JSON.
const CODEGEN_TARGETS: &[HybridTarget] = &[
    HybridTarget::Swift,
    HybridTarget::Kotlin,
    HybridTarget::Dart,
    HybridTarget::Cpp,
    HybridTarget::TypeScript,
];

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

/// Optional JSON envelope wrapping [`GeneratedApi`] with an explicit Cargo `crate_name` / `source_file`.
#[derive(Debug, Deserialize)]
struct GeneratedApiJsonEntry {
    #[serde(default)]
    crate_name: Option<String>,
    #[serde(default)]
    source_file: Option<String>,
    #[serde(flatten)]
    api: GeneratedApi,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum GeneratedApiJsonDoc {
    One(GeneratedApiJsonEntry),
    Many(Vec<GeneratedApiJsonEntry>),
}

/// Loads multi-language [`GeneratedApi`] inventories for every selected package declaring
/// `[package.metadata.nativeview] spec` in Cargo metadata.
///
/// Prefers the `<generated_dir>/<crate_name>.json` file emitted by each spec crate's `build.rs`
/// (`nativeview_codegen::build::emit_spec_bindings()`); falls back to parsing `spec_rel` directly
/// when the crate's `build.rs` has not run yet.
pub(crate) fn extract_codegen_apis_for_packages(
    workspace_root: &Path,
    generated_dir: Option<&Path>,
    packages: &[(&str, &str, bool, &Path, Option<&str>)],
    index: &mut ApiIndex,
) -> Result<GeneratedLoadSummary, String> {
    let mut summary = GeneratedLoadSummary::default();
    for &(crate_name, version, published, manifest_path, spec_rel) in packages {
        let Some(spec_rel) = spec_rel else {
            continue;
        };
        let Some(pkg_dir) = manifest_path.parent() else {
            continue;
        };
        // Fast path: consume the JSON written by this crate's own `build.rs`.
        if let Some(dir) = generated_dir {
            let cached_json = dir.join(format!("{crate_name}.json"));
            if cached_json.is_file() {
                let mut meta = HashMap::new();
                meta.insert(crate_name.to_owned(), (version.to_owned(), published));
                let loaded = load_generated_json_file(&cached_json, &meta, index)?;
                summary.files += loaded.files;
                summary.crates += loaded.crates;
                summary.items += loaded.items;
                continue;
            }
        }
        let spec_path = pkg_dir.join(spec_rel);
        if !spec_path.is_file() {
            continue;
        }
        let source_file = spec_path
            .strip_prefix(workspace_root)
            .ok()
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|| spec_path.to_string_lossy().replace('\\', "/"));
        let shards =
            extract_codegen_shards_from_spec(crate_name, version, published, &spec_path, &source_file)?;
        if shards.is_empty() {
            continue;
        }
        summary.files += 1;
        for shard in shards {
            summary.crates += 1;
            summary.items += shard.items.len();
            *index = index.merge_crate_shard(&shard);
        }
    }
    Ok(summary)
}

/// Parses one `src/spec.rs` and emits single-`(crate, language)` [`ApiIndex`] shards for all five
/// foreign SDK targets directly from [`GeneratedApi`].
pub(crate) fn extract_codegen_shards_from_spec(
    crate_name: &str,
    version: &str,
    published: bool,
    spec_path: &Path,
    source_file: &str,
) -> Result<Vec<ApiIndex>, String> {
    let spec = parse_hybrid_rust_spec_file(spec_path)
        .map_err(|e| format!("parse hybrid spec {}: {e}", spec_path.display()))?;
    let mut out = Vec::with_capacity(CODEGEN_TARGETS.len());
    for &target in CODEGEN_TARGETS {
        let generated = generate_hybrid_target(&spec, target)
            .map_err(|e| format!("codegen `{crate_name}` ({target:?}): {e}"))?;
        let shard =
            codegen_api_to_shard(crate_name, version, published, source_file, &generated.api)?;
        if !shard.items.is_empty() {
            out.push(shard);
        }
    }
    Ok(out)
}

/// Converts a `nativeview-codegen` [`GeneratedApi`] directly into a single-crate, single-language
/// [`ApiIndex`] shard ready for [`ApiIndex::merge_crate_shard`].
pub(crate) fn codegen_api_to_shard(
    crate_name: &str,
    version: &str,
    published: bool,
    source_file: &str,
    api: &GeneratedApi,
) -> Result<ApiIndex, String> {
    let language = ApiLanguage::parse(&api.language).ok_or_else(|| {
        format!(
            "unknown codegen API language `{}` for `{crate_name}`",
            api.language
        )
    })?;
    let lib_name = crate_name.replace('-', "_");

    let mut items: Vec<ApiItem> = Vec::new();
    let mut parent_idx: HashMap<&str, usize> = HashMap::new();
    let mut crate_docs = String::new();

    for entry in &api.items {
        if entry.parent.is_some() {
            continue;
        }
        let doc = entry.doc.as_deref().unwrap_or_default().to_owned();
        if crate_docs.is_empty() && entry.kind == GeneratedApiKind::Client && !doc.is_empty() {
            crate_docs = doc.clone();
        }
        let idx = items.len();
        parent_idx.entry(entry.name.as_str()).or_insert(idx);
        items.push(ApiItem {
            crate_idx: 0,
            language,
            kind: map_codegen_item_kind(entry.kind),
            name: entry.name.clone(),
            module_path: String::new(),
            signature: entry.signature.clone(),
            summary: first_doc_summary(&doc),
            docs: doc,
            source_file: source_file.to_owned(),
            source_line: 0,
            members: Vec::new(),
        });
    }

    for entry in &api.items {
        let Some(parent_name) = entry.parent.as_deref() else {
            continue;
        };
        let doc = entry.doc.as_deref().unwrap_or_default().to_owned();
        if let Some(&idx) = parent_idx.get(parent_name) {
            items[idx].members.push(ApiMember {
                kind: map_codegen_member_kind(entry.kind),
                name: entry.name.clone(),
                signature: entry.signature.clone(),
                summary: first_doc_summary(&doc),
                examples: nativeview_mdx::extract_member_examples(&doc),
                docs: doc,
            });
        } else {
            items.push(ApiItem {
                crate_idx: 0,
                language,
                kind: map_codegen_item_kind(entry.kind),
                name: entry.name.clone(),
                module_path: parent_name.to_owned(),
                signature: entry.signature.clone(),
                summary: first_doc_summary(&doc),
                docs: doc,
                source_file: source_file.to_owned(),
                source_line: 0,
                members: Vec::new(),
            });
        }
    }

    let krate = ApiCrate {
        name: crate_name.to_owned(),
        lib_name,
        version: version.to_owned(),
        summary: first_doc_summary(&crate_docs),
        docs: crate_docs,
        published,
    };
    Ok(ApiIndex::new(vec![krate], items))
}

const fn map_codegen_item_kind(kind: GeneratedApiKind) -> ApiItemKind {
    match kind {
        GeneratedApiKind::Client | GeneratedApiKind::BatchBuilder => ApiItemKind::Class,
        GeneratedApiKind::HostProtocol => ApiItemKind::Interface,
        GeneratedApiKind::Struct => ApiItemKind::Struct,
        GeneratedApiKind::Enum => ApiItemKind::Enum,
        GeneratedApiKind::Method | GeneratedApiKind::Event => ApiItemKind::Function,
        GeneratedApiKind::Field | GeneratedApiKind::Variant | GeneratedApiKind::Constant => {
            ApiItemKind::Constant
        }
    }
}

const fn map_codegen_member_kind(kind: GeneratedApiKind) -> ApiMemberKind {
    match kind {
        GeneratedApiKind::Field => ApiMemberKind::Field,
        GeneratedApiKind::Variant => ApiMemberKind::Variant,
        GeneratedApiKind::Constant => ApiMemberKind::AssocConst,
        GeneratedApiKind::Method
        | GeneratedApiKind::Event
        | GeneratedApiKind::Client
        | GeneratedApiKind::HostProtocol
        | GeneratedApiKind::Struct
        | GeneratedApiKind::Enum
        | GeneratedApiKind::BatchBuilder => ApiMemberKind::Method,
    }
}

/// Loads all codegen-produced [`GeneratedApi`] JSON files and pre-encoded `*.nv-api` shards from
/// `dir` into `index`.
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
                let loaded = load_generated_json_file(&path, pkg_meta, index)?;
                summary.files += loaded.files;
                summary.crates += loaded.crates;
                summary.items += loaded.items;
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

fn load_generated_json_file(
    path: &Path,
    pkg_meta: &HashMap<String, (String, bool)>,
    index: &mut ApiIndex,
) -> Result<GeneratedLoadSummary, String> {
    let raw = fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let doc: GeneratedApiJsonDoc =
        serde_json::from_str(&raw).map_err(|e| format!("parse {}: {e}", path.display()))?;
    let entries = match doc {
        GeneratedApiJsonDoc::One(entry) => vec![entry],
        GeneratedApiJsonDoc::Many(entries) => entries,
    };
    let mut summary = GeneratedLoadSummary { files: 1, ..Default::default() };
    for entry in entries {
        let crate_name = entry.crate_name.unwrap_or_else(|| {
            let kebab = naming::to_snake_case(&entry.api.namespace).replace('_', "-");
            format!("nativeview-{kebab}")
        });
        let (version, published) = pkg_meta
            .get(&crate_name)
            .map(|(v, p)| (v.as_str(), *p))
            .unwrap_or(("0.1.0", false));
        let source_file = entry.source_file.as_deref().unwrap_or("");
        let shard = codegen_api_to_shard(
            &crate_name,
            version,
            published,
            source_file,
            &entry.api,
        )?;
        if shard.items.is_empty() {
            continue;
        }
        summary.crates += 1;
        summary.items += shard.items.len();
        *index = index.merge_crate_shard(&shard);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn repo_root() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(|p| p.parent())
            .and_then(|p| p.parent())
            .expect("repo root")
            .to_path_buf()
    }

    #[test]
    fn loads_codegen_generated_api_json_alongside_rust_items() {
        let dir = std::env::temp_dir().join(format!("nv_cli_gen_api_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("mkdir");

        let mut api = GeneratedApi::new(HybridTarget::Swift, "clipboard");
        api.push(
            "ClipboardClient",
            GeneratedApiKind::Client,
            "public final class ClipboardClient: Sendable",
            Some("Reads and writes the system clipboard."),
        );
        api.push_member(
            "ClipboardClient",
            "readText",
            GeneratedApiKind::Method,
            "public func readText() throws -> String?",
            Some("Returns the current plain-text clipboard entry."),
        );
        let json = serde_json::to_string(&api).expect("serialize GeneratedApi");
        fs::write(dir.join("clipboard.swift.json"), json).expect("write json");

        let mut index = ApiIndex::default();
        let pkg_meta =
            HashMap::from([("nativeview-clipboard".to_owned(), ("0.2.0".to_owned(), true))]);
        let summary = load_generated_dir(&dir, true, &pkg_meta, &mut index).expect("load");
        assert_eq!(summary.files, 1);
        assert_eq!(summary.crates, 1);
        assert_eq!(summary.items, 1);
        assert_eq!(index.crates.len(), 1);
        assert_eq!(index.crates[0].name, "nativeview-clipboard");
        assert_eq!(index.crates[0].version, "0.2.0");
        assert!(index.crates[0].published);
        assert!(index.crate_has_language(0, ApiLanguage::Swift));
        assert!(!index.crate_has_language(0, ApiLanguage::Rust));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn extracts_real_clipboard_spec_into_all_five_foreign_languages() {
        let root = repo_root();
        let manifest = root.join("packages/modules/clipboard/Cargo.toml");
        let mut index = ApiIndex::default();
        let summary = extract_codegen_apis_for_packages(
            &root,
            None,
            &[(
                "nativeview-clipboard",
                "0.1.0",
                true,
                manifest.as_path(),
                Some("src/spec.rs"),
            )],
            &mut index,
        )
        .expect("extract clipboard spec");

        assert_eq!(summary.files, 1);
        assert_eq!(summary.crates, 5);
        assert!(summary.items >= 15);
        assert_eq!(index.crates.len(), 1);
        for lang in [
            ApiLanguage::Swift,
            ApiLanguage::Kotlin,
            ApiLanguage::Dart,
            ApiLanguage::Cpp,
            ApiLanguage::TypeScript,
        ] {
            assert!(
                index.crate_has_language(0, lang),
                "missing language {lang:?} for nativeview-clipboard"
            );
            let client = index
                .items_for_crate_in(0, lang)
                .find(|it| it.kind == ApiItemKind::Class && it.name == "ClipboardClient")
                .unwrap_or_else(|| panic!("missing ClipboardClient in {lang:?}"));
            assert!(
                client.members.iter().any(|m| m.name == "readText" || m.name == "read_text"),
                "ClipboardClient in {lang:?} missing readText/read_text member"
            );
            assert!(
                !client.docs.is_empty(),
                "ClipboardClient in {lang:?} missing spec docs"
            );
            assert_eq!(client.source_file, "packages/modules/clipboard/src/spec.rs");
        }
    }

    #[test]
    fn extracts_all_workspace_spec_modules_without_error() {
        let meta = crate::cargo_env::load_cargo_metadata(None).expect("load cargo metadata");
        let mut spec_count = 0usize;
        for pkg in &meta.packages {
            let Some(spec_rel) = pkg.spec_rel.as_deref() else {
                continue;
            };
            spec_count += 1;
            let pkg_dir = pkg.manifest_path.parent().expect("manifest parent");
            let spec_path = pkg_dir.join(spec_rel);
            let source_file = spec_path
                .strip_prefix(&meta.workspace_root)
                .expect("under workspace")
                .to_string_lossy()
                .replace('\\', "/");
            let shards = extract_codegen_shards_from_spec(
                &pkg.name,
                &pkg.version,
                true,
                &spec_path,
                &source_file,
            )
            .unwrap_or_else(|e| panic!("failed to extract {source_file}: {e}"));
            assert!(
                !shards.is_empty(),
                "{source_file} produced zero non-Rust API surfaces"
            );
        }
        assert!(spec_count >= 20, "expected >= 20 spec crates from cargo metadata, found {spec_count}");
    }

    #[test]
    fn loads_build_rs_emitted_generated_api_json_for_clipboard() {
        let root = repo_root();
        let dir = std::env::temp_dir().join(format!("nv_cli_build_rs_api_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("mkdir");
        // Run the real `build.rs` helper targeting a temp docs-api dir (read-only wrt repo leaves
        // by only emitting API JSON from a copied fixture or via check=false into temp).
        let clipboard_dir = root.join("packages/modules/clipboard");
        let report = nativeview_codegen::build::emit_spec_bindings_with(
            &nativeview_codegen::build::EmitSpecOptions {
                crate_dir: &clipboard_dir,
                out_dir: None,
                target_docs_api_dir: Some(&dir),
                source_file_prefix: Some("packages/modules/clipboard"),
                check: false,
                emit_cargo_directives: false,
            },
        )
        .expect("emit clipboard api json");
        assert!(report.api_json_paths.iter().any(|p| p.ends_with("nativeview-clipboard.json")));

        let manifest = clipboard_dir.join("Cargo.toml");
        let mut index = ApiIndex::default();
        let summary = extract_codegen_apis_for_packages(
            &root,
            Some(&dir),
            &[(
                "nativeview-clipboard",
                "0.1.0",
                true,
                manifest.as_path(),
                Some("src/spec.rs"),
            )],
            &mut index,
        )
        .expect("load build.rs emitted JSON");
        assert_eq!(summary.files, 1);
        assert_eq!(summary.crates, 5);
        assert!(index.crate_has_language(0, ApiLanguage::Swift));
        assert!(index.crate_has_language(0, ApiLanguage::TypeScript));
        let _ = fs::remove_dir_all(&dir);
    }
}
