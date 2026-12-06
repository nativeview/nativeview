//! Process-wide memo of the source lexer ([`super::lexer::lex_spans_shared`]): every guard that
//! scans a file lexes the same text, and the Rust lexer (`proc_macro2`) is the dominant cost of a
//! repository scan, so each distinct text is lexed once per test process.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

use super::lexer::{Lang, LexSpan};

/// Keyed by language, length and two independent `xxh64` digests of the text (a collision needs
/// both to match).
type Key = (Lang, usize, u64, u64);

static CACHE: LazyLock<Mutex<HashMap<Key, Arc<[LexSpan]>>>> = LazyLock::new(Mutex::default);

pub fn get_or_lex(lang: Lang, text: &str, lex: impl FnOnce(Lang, &str) -> Vec<LexSpan>) -> Arc<[LexSpan]> {
    let bytes = text.as_bytes();
    let key = (lang, bytes.len(), nativeview_hash::xxh64(bytes, 0), nativeview_hash::xxh64(bytes, 0x9e37_79b9_7f4a_7c15));
    if let Some(hit) = CACHE.lock().ok().and_then(|c| c.get(&key).cloned()) {
        return hit;
    }
    let spans: Arc<[LexSpan]> = lex(lang, text).into();
    if let Ok(mut cache) = CACHE.lock() {
        cache.insert(key, Arc::clone(&spans));
    }
    spans
}
