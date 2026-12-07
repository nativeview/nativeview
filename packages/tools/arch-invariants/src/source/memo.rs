//! Process-wide content-addressed memoization for expensive pure analyses (`proc_macro2` lexing,
//! `syn` parsing for module trees / `#[cfg(test)]` ranges / production LOC, and clone-detector
//! function extraction).
//!
//! Keyed by `(extra, text.len(), xxh64(text, 0), xxh64(text, GOLDEN))` so identical source texts
//! across guards and [`crate::RepoIndex::overlaid`] passes are parsed at most once per process,
//! under a read-heavy [`RwLock`] with zero heap allocation on lookup.

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::{Arc, LazyLock, RwLock};

use super::lexer::{Lang, LexSpan};
use crate::Violation;

const SECOND_SEED: u64 = 0x9e37_79b9_7f4a_7c15;

type MemoKey<K> = (K, usize, u64, u64);

pub struct ContentMemo<K, V> {
    cache: RwLock<HashMap<MemoKey<K>, V>>,
}

impl<K, V> Default for ContentMemo<K, V> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K, V> ContentMemo<K, V> {
    #[must_use]
    pub fn new() -> Self {
        Self { cache: RwLock::new(HashMap::new()) }
    }
}

impl<K: Eq + Hash, V: Clone> ContentMemo<K, V> {
    /// Returns the memoized value for `(extra, text)`, computing and caching it on miss.
    pub fn get_or_insert(&self, extra: K, text: &str, compute: impl FnOnce() -> V) -> V {
        let bytes = text.as_bytes();
        let key = (
            extra,
            bytes.len(),
            nativeview_hash::xxh64(bytes, 0),
            nativeview_hash::xxh64(bytes, SECOND_SEED),
        );
        if let Ok(guard) = self.cache.read()
            && let Some(hit) = guard.get(&key)
        {
            return hit.clone();
        }
        let value = compute();
        if let Ok(mut guard) = self.cache.write() {
            return guard.entry(key).or_insert(value).clone();
        }
        value
    }
}

static LEX_MEMO: LazyLock<ContentMemo<Lang, Arc<[LexSpan]>>> = LazyLock::new(ContentMemo::new);

pub fn get_or_lex(lang: Lang, text: &str, lex: impl FnOnce(Lang, &str) -> Vec<LexSpan>) -> Arc<[LexSpan]> {
    LEX_MEMO.get_or_insert(lang, text, || lex(lang, text).into())
}

/// Zero-allocation content-addressed key `(guard_tag, path_len, path_h1, path_h2, ctx_len, ctx_h1, ctx_h2)`
/// for pure per-file violation scanners that also depend on an extra context string (such as `rel_in_crate`).
type FileScanKey = (&'static str, usize, u64, u64, usize, u64, u64);

static FILE_SCAN_MEMO: LazyLock<ContentMemo<FileScanKey, Arc<[Violation]>>> =
    LazyLock::new(ContentMemo::new);

/// Memoizes a pure per-file violation scan `(rel, text) -> Vec<Violation>` under `guard`.
/// Unchanged files across [`crate::RepoIndex::overlaid`] passes hit the shared read-locked cache
/// with zero heap allocation on lookup.
pub fn memo_file_scan(
    guard: &'static str,
    rel: &str,
    text: &str,
    scan: impl FnOnce(&str, &str) -> Vec<Violation>,
) -> Arc<[Violation]> {
    memo_file_scan_ctx(guard, rel, "", text, scan)
}

/// Like [`memo_file_scan`], additionally partitioning the cache by `ctx` (e.g. `rel_in_crate`).
pub fn memo_file_scan_ctx(
    guard: &'static str,
    rel: &str,
    ctx: &str,
    text: &str,
    scan: impl FnOnce(&str, &str) -> Vec<Violation>,
) -> Arc<[Violation]> {
    let rb = rel.as_bytes();
    let cb = ctx.as_bytes();
    let key = (
        guard,
        rb.len(),
        nativeview_hash::xxh64(rb, 0),
        nativeview_hash::xxh64(rb, SECOND_SEED),
        cb.len(),
        nativeview_hash::xxh64(cb, 0),
        nativeview_hash::xxh64(cb, SECOND_SEED),
    );
    FILE_SCAN_MEMO.get_or_insert(key, text, || scan(rel, text).into())
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    #[test]
    fn content_memo_reuses_hits_and_separates_changed_text_or_key() {
        let memo: ContentMemo<u8, usize> = ContentMemo::new();
        let calls = AtomicUsize::new(0);
        let run = |k: u8, s: &str| {
            memo.get_or_insert(k, s, || {
                calls.fetch_add(1, Ordering::Relaxed);
                s.len() + usize::from(k)
            })
        };
        assert_eq!(run(1, "hello"), 6);
        assert_eq!(run(1, "hello"), 6);
        assert_eq!(calls.load(Ordering::Relaxed), 1, "identical (key, text) hits cache");
        assert_eq!(run(2, "hello"), 7);
        assert_eq!(run(1, "world!"), 7);
        assert_eq!(calls.load(Ordering::Relaxed), 3, "distinct key or text recomputes");
    }

    #[test]
    fn memo_file_scan_caches_by_guard_path_and_content() {
        let calls = AtomicUsize::new(0);
        let v1 = memo_file_scan("test_memo_guard", "a.rs", "body", |r, _| {
            calls.fetch_add(1, Ordering::Relaxed);
            vec![Violation::new(r, 1, "body", "hit")]
        });
        let v2 = memo_file_scan("test_memo_guard", "a.rs", "body", |r, _| {
            calls.fetch_add(1, Ordering::Relaxed);
            vec![Violation::new(r, 1, "body", "hit")]
        });
        assert_eq!(v1.len(), 1);
        assert_eq!(v1, v2);
        assert_eq!(calls.load(Ordering::Relaxed), 1);

        let v3 = memo_file_scan("test_memo_guard", "b.rs", "body", |r, _| {
            calls.fetch_add(1, Ordering::Relaxed);
            vec![Violation::new(r, 1, "body", "hit")]
        });
        assert_eq!(v3[0].path, "b.rs");
        assert_eq!(calls.load(Ordering::Relaxed), 2, "different path does not collide");
    }
}
