//! Cached per-source-file `view!` ordinal & workspace-relative path lookup matching
//! `nativeview-cli`'s `view_diff` 1-to-1 via `nativeview-view-syntax`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

use nativeview_view_syntax::{
    normalize_rel_file, scan_file_views, workspace_rel_file, LineCol,
};

/// Resolved `(rel_file, ordinal)` for a `view!` macro invocation.
#[derive(Debug, Clone)]
pub(crate) struct ResolvedViewSite {
    pub(crate) rel_file: String,
    pub(crate) ordinal: u32,
}

struct ScannedFile {
    rel_file: String,
    by_end: HashMap<LineCol, u32>,
    by_start: HashMap<LineCol, u32>,
}

impl ScannedFile {
    fn lookup(&self, start: LineCol, end: LineCol) -> Option<u32> {
        self.by_end
            .get(&end)
            .or_else(|| self.by_start.get(&start))
            .copied()
    }
}

struct CachedFile {
    mtime: Option<SystemTime>,
    len: u64,
    scanned: Arc<ScannedFile>,
}

/// Resolves `(rel_file, ordinal)` for `call_span` using a per-file `(mtime, len)` cache backed by
/// `nativeview_view_syntax::scan_file_views`.
pub(crate) fn resolve_view_site(call_span: proc_macro::Span) -> Option<ResolvedViewSite> {
    let local_path = call_span.local_file()?;
    let raw_file = call_span.file();
    let scanned = scanned_for_file(&local_path, &raw_file)?;

    let s = call_span.start();
    let e = call_span.end();
    let start = LineCol::new(s.line() as u32, s.column() as u32);
    let end = LineCol::new(e.line() as u32, e.column() as u32);
    let ordinal = scanned.lookup(start, end)?;

    Some(ResolvedViewSite {
        rel_file: scanned.rel_file.clone(),
        ordinal,
    })
}

fn scanned_for_file(local_path: &Path, raw_file: &str) -> Option<Arc<ScannedFile>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, CachedFile>>> = OnceLock::new();

    let meta = std::fs::metadata(local_path).ok()?;
    let mtime = meta.modified().ok();
    let len = meta.len();

    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    {
        let guard = cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = guard.get(local_path)
            && entry.mtime.is_some()
            && entry.mtime == mtime
            && entry.len == len
        {
            return Some(Arc::clone(&entry.scanned));
        }
    }

    let src = std::fs::read_to_string(local_path).ok()?;
    let rel_file = canonical_rel_file(local_path, raw_file);
    let calls = scan_file_views(&src, &rel_file).ok()?;

    let mut by_end = HashMap::with_capacity(calls.len());
    let mut by_start = HashMap::with_capacity(calls.len());
    for call in &calls {
        by_end.insert(call.macro_end, call.ordinal);
        by_start.insert(call.macro_start, call.ordinal);
    }

    let scanned = Arc::new(ScannedFile {
        rel_file,
        by_end,
        by_start,
    });

    let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
    guard.insert(
        local_path.to_path_buf(),
        CachedFile {
            mtime,
            len,
            scanned: Arc::clone(&scanned),
        },
    );
    Some(scanned)
}

fn canonical_rel_file(local_path: &Path, raw_file: &str) -> String {
    if let Some(root) = find_workspace_root(local_path) {
        let local_str = local_path.to_string_lossy();
        let root_str = root.to_string_lossy();
        return workspace_rel_file(&local_str, &root_str);
    }
    let raw_path = Path::new(raw_file);
    if !raw_file.is_empty() && !raw_path.is_absolute() {
        return normalize_rel_file(raw_file);
    }
    if !raw_file.is_empty() {
        return normalize_rel_file(raw_file);
    }
    normalize_rel_file(&local_path.to_string_lossy())
}

fn find_workspace_root(path: &Path) -> Option<PathBuf> {
    let mut cur = path.parent();
    while let Some(dir) = cur {
        let manifest = dir.join("Cargo.toml");
        if manifest.is_file()
            && let Ok(text) = std::fs::read_to_string(&manifest)
            && text.contains("[workspace]")
        {
            return Some(dir.to_path_buf());
        }
        cur = dir.parent();
    }
    None
}
