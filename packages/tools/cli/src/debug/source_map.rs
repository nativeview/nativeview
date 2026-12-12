//! Zero-binary-bloat `AnchorKey -> SourceOrigin` index maintained out-of-band by `nv dev`.
//!
//! Uses `nativeview-view-syntax` (the exact same scanner and `AnchorKey` hasher as `view!` and
//! `view_diff`) to resolve live `AnchorKey`s from connected hosts into `(file, line, col, tag,
//! authored_class)` without embedding file paths or source spans in app binaries.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use nativeview_engine::devtools::{DevToolsResponse, SourceOrigin};
use nativeview_view_syntax::{
    LexTables, ViewArg, ViewBlock, ViewNode, resolve_workspace_rel_file, scan_lex_view_sites,
};

/// Lazily populated workspace index mapping `AnchorKey` raw `u64` hashes to [`SourceOrigin`].
#[derive(Debug, Default)]
pub(crate) struct SourceOriginIndex {
    roots: Vec<PathBuf>,
    seeded: bool,
    entries: HashMap<u64, SourceOrigin>,
    file_keys: HashMap<PathBuf, Vec<u64>>,
}

impl SourceOriginIndex {
    pub(crate) fn new(roots: Vec<PathBuf>) -> Self {
        Self {
            roots,
            seeded: false,
            entries: HashMap::new(),
            file_keys: HashMap::new(),
        }
    }

    /// Re-indexes a list of modified `.rs` files (no-op if the index hasn't been seeded yet).
    pub(crate) fn refresh_paths(&mut self, paths: &[PathBuf]) {
        if !self.seeded {
            return;
        }
        for p in paths {
            if p.extension().and_then(|e| e.to_str()) == Some("rs") {
                self.index_file(p);
            }
        }
    }

    /// Ensures every watched `.rs` file has been scanned at least once.
    fn ensure_seeded(&mut self) {
        if self.seeded {
            return;
        }
        self.seeded = true;
        let roots = self.roots.clone();
        let mut rs_files = Vec::new();
        for root in &roots {
            collect_rs_files(root, &mut rs_files);
        }
        for file in rs_files {
            self.index_file(&file);
        }
    }

    /// Looks up the [`SourceOrigin`] for an `AnchorKey` hash (`0` returns `None`).
    pub(crate) fn lookup(&mut self, anchor_key: u64) -> Option<SourceOrigin> {
        if anchor_key == 0 {
            return None;
        }
        self.ensure_seeded();
        self.entries.get(&anchor_key).cloned()
    }

    /// Enriches any `AnchorKey`-bearing records in `resp` with resolved [`SourceOrigin`] metadata.
    pub(crate) fn enrich_response(&mut self, resp: &mut DevToolsResponse) {
        match resp {
            DevToolsResponse::Tree(tree) => {
                for node in &mut tree.nodes {
                    if node.source.is_none() && node.anchor_key != 0 {
                        node.source = self.lookup(node.anchor_key);
                    }
                }
            }
            DevToolsResponse::NodeDetail(detail) => {
                if detail.source.is_none() && detail.anchor_key != 0 {
                    detail.source = self.lookup(detail.anchor_key);
                }
            }
            DevToolsResponse::Warnings(list) => {
                for item in list {
                    if item.source.is_none() && item.anchor_key != 0 {
                        item.source = self.lookup(item.anchor_key);
                    }
                }
            }
            DevToolsResponse::HitTest(_)
            | DevToolsResponse::ReactivityGraph(_)
            | DevToolsResponse::A11yAudit(_)
            | DevToolsResponse::Timeline(_)
            | DevToolsResponse::PluginList(_)
            | DevToolsResponse::PluginData { .. }
            | DevToolsResponse::PluginFrame(_)
            | DevToolsResponse::Ack { .. }
            | DevToolsResponse::Error { .. } => {}
        }
    }

    fn index_file(&mut self, path: &Path) {
        if let Some(old_keys) = self.file_keys.remove(path) {
            for k in old_keys {
                self.entries.remove(&k);
            }
        }
        let Ok(src) = fs::read_to_string(path) else {
            return;
        };
        if !src.contains("view!") {
            return;
        }
        let Ok(tables) = LexTables::tokenize(&src) else {
            return;
        };
        let lex = tables.lex(&src);
        let mut sites = Vec::new();
        scan_lex_view_sites(&lex, &mut sites);
        if sites.is_empty() {
            return;
        }

        let rel_file = resolve_workspace_rel_file(path, None);
        let line_starts = compute_line_starts(&src);
        let mut added_keys = Vec::new();

        for site in &sites {
            if let Ok(block) = site.parse(&lex, &rel_file) {
                collect_block_origins(
                    &block,
                    &rel_file,
                    &line_starts,
                    &mut self.entries,
                    &mut added_keys,
                );
            }
        }
        if !added_keys.is_empty() {
            self.file_keys.insert(path.to_path_buf(), added_keys);
        }
    }
}

fn collect_block_origins(
    block: &ViewBlock,
    rel_file: &str,
    line_starts: &[usize],
    entries: &mut HashMap<u64, SourceOrigin>,
    added_keys: &mut Vec<u64>,
) {
    for node in &block.children {
        match node {
            ViewNode::Element(el) => {
                let key = el.anchor.raw();
                if key != 0 {
                    let (line, col) = byte_offset_to_line_col(line_starts, el.span.start as usize);
                    let authored_class = el.args.as_ref().and_then(|args| {
                        args.iter().find_map(|arg| match arg {
                            ViewArg::Named { name, .. } if name == "class" => arg
                                .analyze_string_literal()
                                .ok()
                                .flatten()
                                .and_then(|s| s.as_static().map(str::to_owned)),
                            _ => None,
                        })
                    });
                    entries.insert(
                        key,
                        SourceOrigin {
                            file: rel_file.to_owned(),
                            line,
                            col,
                            tag: el.path_segments.join("::"),
                            authored_class,
                        },
                    );
                    added_keys.push(key);
                }
                if let Some(ref children) = el.children {
                    collect_block_origins(children, rel_file, line_starts, entries, added_keys);
                }
            }
            ViewNode::TextLit(t) => {
                let key = t.anchor.raw();
                if key != 0 {
                    let (line, col) = byte_offset_to_line_col(line_starts, t.span.start as usize);
                    entries.insert(
                        key,
                        SourceOrigin {
                            file: rel_file.to_owned(),
                            line,
                            col,
                            tag: "Text".to_owned(),
                            authored_class: None,
                        },
                    );
                    added_keys.push(key);
                }
            }
            ViewNode::If(n) => {
                for br in &n.branches {
                    collect_block_origins(&br.body, rel_file, line_starts, entries, added_keys);
                }
                if let Some(ref eb) = n.else_branch {
                    collect_block_origins(eb, rel_file, line_starts, entries, added_keys);
                }
            }
            ViewNode::Match(n) => {
                for arm in &n.arms {
                    collect_block_origins(&arm.body, rel_file, line_starts, entries, added_keys);
                }
            }
            ViewNode::For(n) => {
                collect_block_origins(&n.body, rel_file, line_starts, entries, added_keys);
            }
            ViewNode::Expr(_) => {}
        }
    }
}

fn compute_line_starts(src: &str) -> Vec<usize> {
    let mut starts = vec![0usize];
    for (i, b) in src.bytes().enumerate() {
        if b == b'\n' {
            starts.push(i + 1);
        }
    }
    starts
}

fn byte_offset_to_line_col(line_starts: &[usize], offset: usize) -> (u32, u32) {
    let idx = match line_starts.binary_search(&offset) {
        Ok(i) => i,
        Err(i) => i.saturating_sub(1),
    };
    let line = (idx + 1) as u32;
    let col = (offset.saturating_sub(line_starts[idx]) + 1) as u32;
    (line, col)
}

fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    if dir.is_file() {
        if dir.extension().and_then(|e| e.to_str()) == Some("rs") {
            out.push(dir.to_path_buf());
        }
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        if let Some(name) = p.file_name().and_then(|n| n.to_str())
            && matches!(name, "target" | ".git" | "node_modules" | "pkg" | "dist")
        {
            continue;
        }
        if p.is_dir() {
            collect_rs_files(&p, out);
        } else if p.extension().and_then(|e| e.to_str()) == Some("rs") {
            out.push(p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_view_syntax::compute_anchor_key;

    #[test]
    fn source_origin_index_resolves_view_anchor_and_class() {
        let tmp = tempfile::tempdir().unwrap();
        fs::write(tmp.path().join("Cargo.toml"), "[workspace]\nmembers = []\n").unwrap();
        let src_dir = tmp.path().join("src");
        fs::create_dir_all(&src_dir).unwrap();
        let app_rs = src_dir.join("app.rs");
        fs::write(
            &app_rs,
            "fn demo() {\n    let _ = view! {\n        Node(class: \"p-4 flex\") {\n            Text(\"Hi\")\n        }\n    };\n}\n",
        )
        .unwrap();

        let mut idx = SourceOriginIndex::new(vec![src_dir]);
        let root_key = compute_anchor_key("src/app.rs", 0, &[0]).raw();
        let origin = idx.lookup(root_key).expect("resolved root view! anchor");
        assert_eq!(origin.file, "src/app.rs");
        assert_eq!(origin.line, 3);
        assert_eq!(origin.tag, "Node");
        assert_eq!(origin.authored_class.as_deref(), Some("p-4 flex"));
    }
}
