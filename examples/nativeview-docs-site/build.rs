//! Build script that embeds `docs/content/`, `docs/progress.json`, `docs/progress-history.jsonl`,
//! `benchmarks/baseline.json`, and `benchmarks/history.jsonl` into `OUT_DIR` as static Rust
//! tables (parsed at build time via `nativeview-progress-schema` and `nativeview-bench-schema` so `wasm32`
//! stays completely free of `serde_json` and runtime filesystem I/O).
//!
//! Checkout independence: every `rerun-if-changed` path and emitted file path is strictly
//! package-relative (`tests/build_script_outputs.rs` enforces this).

mod build_emit;

use std::env;
use std::fmt::Write as _;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

const DOCS_CONTENT_DIR: &str = "../../docs/content";
const MODULES_ROOT_DIR: &str = "../../packages/modules";
const PROGRESS_JSON: &str = "../../docs/progress.json";
const PROGRESS_HISTORY: &str = "../../docs/progress-history.jsonl";
const BENCHMARK_BASELINE: &str = "../../benchmarks/baseline.json";
const BENCHMARK_HISTORY: &str = "../../benchmarks/history.jsonl";
const MAX_HISTORY_POINTS: usize = 60;

struct EmbeddedDocEntry {
    virtual_path: String,
    package_rel_path: String,
    repo_rel_path: Option<String>,
    disk_path: PathBuf,
}

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir.join("../..");
    let canonical_repo_root =
        fs::canonicalize(&repo_root).unwrap_or_else(|_| repo_root.clone());
    let content_root = manifest_dir.join(DOCS_CONTENT_DIR);
    let modules_root = manifest_dir.join(MODULES_ROOT_DIR);
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));

    println!("cargo:rerun-if-changed={DOCS_CONTENT_DIR}");

    let mut entries: Vec<EmbeddedDocEntry> = Vec::new();

    let mut content_files: Vec<String> = Vec::new();
    collect_docs_files(&content_root, &content_root, &mut content_files);
    content_files.sort();
    for rel in content_files {
        let disk_path = content_root.join(&rel);
        entries.push(EmbeddedDocEntry {
            package_rel_path: format!("{DOCS_CONTENT_DIR}/{rel}"),
            repo_rel_path: None,
            virtual_path: rel,
            disk_path,
        });
    }

    collect_colocated_module_docs(&modules_root, &mut entries);
    entries.sort_by(|a, b| a.virtual_path.cmp(&b.virtual_path));

    let mut compressed_blob = Vec::with_capacity(768 * 1024);
    let mut raw_total_len = 0usize;
    let mut index_entries: Vec<(&str, u32, u32, u32)> = Vec::with_capacity(entries.len());
    let mut headers: Vec<(&str, String)> = Vec::with_capacity(entries.len());
    let mut expanded_texts: Vec<(&str, String)> = Vec::with_capacity(entries.len());
    let mut emitted_includes: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for entry in &entries {
        println!("cargo:rerun-if-changed={}", entry.package_rel_path);
        let raw_text = fs::read_to_string(&entry.disk_path).expect("read embedded docs content");
        let text = if entry.virtual_path.ends_with(".mdx") || entry.virtual_path.ends_with(".md") {
            let expanded = nativeview_mdx::expand_code_includes(
                &raw_text,
                &entry.virtual_path,
                &entry.disk_path,
                &canonical_repo_root,
            );
            assert!(
                expanded.diagnostics.is_empty(),
                "docs include expansion failed for {}:\n{}",
                entry.virtual_path,
                expanded
                    .diagnostics
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("\n")
            );
            for inc in expanded.included_files {
                if let Ok(repo_rel) = inc.strip_prefix(&canonical_repo_root) {
                    let pkg_rel = format!(
                        "../../{}",
                        repo_rel.to_string_lossy().replace('\\', "/")
                    );
                    if emitted_includes.insert(pkg_rel.clone()) {
                        println!("cargo:rerun-if-changed={pkg_rel}");
                    }
                }
            }
            expanded.markdown
        } else {
            raw_text
        };
        raw_total_len += text.len();
        let offset =
            u32::try_from(compressed_blob.len()).expect("compressed docs blob fits in u32");
        let mut encoder =
            flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::best());
        encoder
            .write_all(text.as_bytes())
            .expect("compress embedded doc");
        let comp = encoder.finish().expect("finish embedded doc compression");
        let comp_len = u32::try_from(comp.len()).expect("compressed doc fits in u32");
        let raw_len = u32::try_from(text.len()).expect("raw doc fits in u32");
        compressed_blob.extend_from_slice(&comp);
        index_entries.push((entry.virtual_path.as_str(), offset, comp_len, raw_len));
        headers.push((
            entry.virtual_path.as_str(),
            extract_doc_header(&entry.virtual_path, &text),
        ));
        expanded_texts.push((entry.virtual_path.as_str(), text));
    }

    fs::write(
        out_dir.join("embedded_docs_blob.generated.deflate"),
        &compressed_blob,
    )
    .expect("write embedded_docs_blob.generated.deflate");

    let mut generated = String::with_capacity(entries.len() * 192 + 512);
    generated.push_str("// @generated by examples/nativeview-docs-site/build.rs — DO NOT EDIT.\n");
    let _ = writeln!(
        generated,
        "pub const EMBEDDED_DOCS_RAW_LEN: usize = {raw_total_len};"
    );
    generated.push_str(
        "pub const EMBEDDED_DOCS_BLOB_DEFLATE: &[u8] = include_bytes!(concat!(env!(\"OUT_DIR\"), \"/embedded_docs_blob.generated.deflate\"));\n\n",
    );
    generated.push_str("pub const EMBEDDED_DOCS_INDEX: &[(&str, u32, u32, u32)] = &[\n");
    for &(virtual_path, offset, comp_len, raw_len) in &index_entries {
        let _ = writeln!(
            generated,
            "    ({virtual_path:?}, {offset}, {comp_len}, {raw_len}),"
        );
    }
    generated.push_str("];\n\n");
    generated.push_str("pub const EMBEDDED_DOCS_HEADERS: &[(&str, &str)] = &[\n");
    for (virtual_path, header) in &headers {
        let _ = writeln!(generated, "    ({virtual_path:?}, {header:?}),");
    }
    generated.push_str("];\n\n");
    generated.push_str("pub const EMBEDDED_DOCS_REPO_PATHS: &[(&str, &str)] = &[\n");
    for entry in &entries {
        if let Some(repo_rel) = &entry.repo_rel_path {
            let _ = writeln!(generated, "    ({:?}, {:?}),", entry.virtual_path, repo_rel);
        }
    }
    generated.push_str("];\n");
    fs::write(out_dir.join("embedded_docs_content.generated.rs"), generated)
        .expect("write embedded_docs_content.generated.rs");

    // Browser `wasm32` builds lazy-fetch `/search.nv-idx` on Search open and never embed it.
    if env::var("CARGO_CFG_TARGET_ARCH").as_deref() != Ok("wasm32") {
        emit_embedded_search_index(&expanded_texts, &out_dir);
    }
    build_emit::emit_embedded_benchmarks(
        &manifest_dir,
        &out_dir,
        BENCHMARK_BASELINE,
        BENCHMARK_HISTORY,
        MAX_HISTORY_POINTS,
    );
    build_emit::emit_embedded_progress(
        &manifest_dir,
        &out_dir,
        PROGRESS_JSON,
        PROGRESS_HISTORY,
        MAX_HISTORY_POINTS,
    );
}

fn collect_colocated_module_docs(modules_root: &Path, out: &mut Vec<EmbeddedDocEntry>) {
    let Ok(entries) = fs::read_dir(modules_root) else {
        return;
    };
    let mut dirs: Vec<(String, PathBuf)> = entries
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let path = e.path();
            if !path.is_dir() {
                return None;
            }
            let slug = e.file_name().to_str()?.to_owned();
            if slug.starts_with('.') {
                return None;
            }
            let docs_dir = path.join("docs");
            docs_dir.is_dir().then_some((slug, docs_dir))
        })
        .collect();
    dirs.sort_by(|a, b| a.0.cmp(&b.0));

    for (slug, docs_dir) in dirs {
        println!("cargo:rerun-if-changed={MODULES_ROOT_DIR}/{slug}/docs");
        let mut mod_files = Vec::new();
        collect_docs_files(&docs_dir, &docs_dir, &mut mod_files);
        mod_files.sort();
        for rel in mod_files {
            out.push(EmbeddedDocEntry {
                virtual_path: format!("modules/{slug}/{rel}"),
                package_rel_path: format!("{MODULES_ROOT_DIR}/{slug}/docs/{rel}"),
                repo_rel_path: Some(format!("packages/modules/{slug}/docs/{rel}")),
                disk_path: docs_dir.join(&rel),
            });
        }
    }
}

fn emit_embedded_search_index(entries: &[(&str, String)], out_dir: &Path) {
    let mut source = nativeview_mdx::SiteSource::new();
    for (virtual_path, text) in entries {
        source.insert(*virtual_path, text.as_str());
    }
    let compiled = nativeview_mdx::compile_site(&source, &nativeview_mdx::CompileOptions::default());
    let encoded = compiled
        .search_index
        .encode()
        .expect("encode embedded search.nv-idx");
    fs::write(
        out_dir.join("embedded_search_index.generated.nv-idx"),
        encoded,
    )
    .expect("write embedded_search_index.generated.nv-idx");
}

fn collect_docs_files(root: &Path, dir: &Path, out: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
    paths.sort();

    for path in paths {
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        if path.is_dir() {
            collect_docs_files(root, &path, out);
        } else if name == "_meta.toml" || name.ends_with(".mdx") || name.ends_with(".md") {
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            out.push(rel);
        }
    }
}

/// Extracts only the lightweight metadata prefix (`_meta.toml` verbatim; for `.md`/`.mdx`,
/// frontmatter plus first H1 and first paragraph) so `wasm32` startup builds the full nav tree
/// with zero decompression work.
fn extract_doc_header(virtual_path: &str, text: &str) -> String {
    if virtual_path.ends_with("_meta.toml") {
        return text.to_owned();
    }
    let mut out = String::new();
    let mut lines = text.lines().peekable();
    if lines.peek().map(|l| l.trim()) == Some("---") {
        let _ = lines.next();
        out.push_str("---\n");
        let mut closed = false;
        for line in lines.by_ref() {
            out.push_str(line);
            out.push('\n');
            if line.trim() == "---" {
                closed = true;
                break;
            }
        }
        if !closed {
            return out;
        }
    }
    let mut saw_h1 = false;
    let mut saw_para = false;
    let mut in_fence = false;
    for raw_line in lines {
        let trimmed = raw_line.trim();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence || trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with("# ") && !saw_h1 {
            out.push_str(trimmed);
            out.push('\n');
            saw_h1 = true;
            continue;
        }
        if !trimmed.starts_with('#') && !trimmed.starts_with('<') && !saw_para {
            out.push_str(trimmed);
            out.push('\n');
            saw_para = true;
        }
        if saw_h1 && saw_para {
            break;
        }
    }
    out
}
