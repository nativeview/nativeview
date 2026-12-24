//! Ambient [`CodeHighlighter`] context, bounded per-surface highlight cache, and deferred
//! streaming-tail highlighting marker shared across `MarkdownView`, `StreamingMarkdownView`,
//! `CodeBlockView`, and host frameworks such as `nativeview-docs`.

use std::cell::RefCell;
use std::hash::{BuildHasher, Hash, Hasher};
use std::rc::Rc;
use std::sync::Arc;

use nativeview_abi::hash::{FxBuildHasher, HashMap};
use nativeview_mdx::{CodeHighlighter, HighlightedCode, highlight_code, highlight_code_with};
use nativeview_reactive::{provide_context, try_use_context};

use crate::host::try_use_markdown_host_context;
use crate::view::try_use_markdown_callbacks;

const MAX_HIGHLIGHT_CACHE_ENTRIES: usize = 256;

struct HighlightCacheEntry {
    lang: Option<Box<str>>,
    code: Box<str>,
    highlight_lines: Box<[usize]>,
    result: Option<HighlightedCode>,
}

struct AmbientHighlighterInner {
    highlighter: Option<Arc<dyn CodeHighlighter>>,
    prehighlighted_at_parse: bool,
    mutable: bool,
    cache: HashMap<u64, HighlightCacheEntry>,
}

fn hash_highlight_key(lang: Option<&str>, code: &str, highlight_lines: &[usize]) -> u64 {
    let mut hasher = FxBuildHasher.build_hasher();
    lang.hash(&mut hasher);
    code.hash(&mut hasher);
    highlight_lines.hash(&mut hasher);
    hasher.finish()
}

/// Ambient syntax highlighter context with a bounded per-surface highlight cache shared across
/// [`crate::MarkdownView`], [`crate::StreamingMarkdownView`], [`super::CodeBlockView`], and host
/// shells such as `nativeview-docs`.
#[derive(Clone)]
pub struct AmbientCodeHighlighter {
    inner: Rc<RefCell<AmbientHighlighterInner>>,
}

impl AmbientCodeHighlighter {
    /// Creates a new ambient highlighter context.
    #[must_use]
    pub fn new(
        highlighter: Option<Arc<dyn CodeHighlighter>>,
        prehighlighted_at_parse: bool,
        mutable: bool,
    ) -> Self {
        Self {
            inner: Rc::new(RefCell::new(AmbientHighlighterInner {
                highlighter,
                prehighlighted_at_parse,
                mutable,
                cache: HashMap::default(),
            })),
        }
    }

    /// Synchronizes the stored highlighter, invalidating the cache when the active `Arc` changes.
    pub fn sync_highlighter(&self, next: Option<Arc<dyn CodeHighlighter>>) {
        let mut inner = self.inner.borrow_mut();
        let same = match (&inner.highlighter, &next) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if !same {
            inner.highlighter = next;
            inner.cache.clear();
        }
    }

    fn current_highlighter(&self) -> Option<Arc<dyn CodeHighlighter>> {
        self.inner.borrow().highlighter.clone()
    }

    fn matches_highlighter(&self, target: &Arc<dyn CodeHighlighter>) -> bool {
        self.inner
            .borrow()
            .highlighter
            .as_ref()
            .is_some_and(|h| Arc::ptr_eq(h, target))
    }

    fn matches_reusable(&self, target: Option<&Arc<dyn CodeHighlighter>>, pre: bool) -> bool {
        let inner = self.inner.borrow();
        !inner.mutable
            && inner.prehighlighted_at_parse == pre
            && match (inner.highlighter.as_ref(), target) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
    }

    pub(crate) fn prehighlighted_at_parse(&self) -> bool {
        self.inner.borrow().prehighlighted_at_parse
    }

    /// Highlights `code` through the stored [`CodeHighlighter`], caching up to 256 entries.
    pub fn highlight_cached(
        &self,
        lang: Option<&str>,
        code: &str,
        highlight_lines: &[usize],
    ) -> Option<HighlightedCode> {
        let key = hash_highlight_key(lang, code, highlight_lines);
        let highlighter = {
            let inner = self.inner.borrow();
            if let Some(entry) = inner.cache.get(&key)
                && entry.lang.as_deref() == lang
                && entry.code.as_ref() == code
                && entry.highlight_lines.as_ref() == highlight_lines
            {
                return entry.result.clone();
            }
            inner.highlighter.clone()?
        };

        let computed = highlighter.highlight(lang, code, highlight_lines);
        let mut inner = self.inner.borrow_mut();
        if inner
            .highlighter
            .as_ref()
            .is_some_and(|h| Arc::ptr_eq(h, &highlighter))
        {
            if inner.cache.len() >= MAX_HIGHLIGHT_CACHE_ENTRIES {
                inner.cache.clear();
            }
            inner.cache.insert(
                key,
                HighlightCacheEntry {
                    lang: lang.map(Box::from),
                    code: Box::from(code),
                    highlight_lines: Box::from(highlight_lines),
                    result: computed.clone(),
                },
            );
        }
        computed
    }

    /// Number of currently cached highlight entries (bounded `<= 256`).
    #[must_use]
    pub fn cache_len(&self) -> usize {
        self.inner.borrow().cache.len()
    }
}

/// Scoped marker telling [`super::CodeBlockView`] that an empty `block.highlighted` inside a
/// streaming tail is intentionally deferred (`StreamOptions::highlight_streaming_code == false`).
#[derive(Clone, Copy)]
struct DeferCodeHighlighting(bool);

/// Sets whether descendant [`super::CodeBlockView`]s should leave empty `block.highlighted`
/// unhighlighted.
pub fn provide_defer_code_highlighting(defer: bool) {
    provide_context(DeferCodeHighlighting(defer));
}

pub(crate) fn is_code_highlighting_deferred() -> bool {
    try_use_context::<DeferCodeHighlighting>().is_some_and(|d| d.0)
}

/// Returns `true` when any [`AmbientCodeHighlighter`] context is mounted in an ancestor scope.
#[must_use]
pub fn has_ambient_code_highlighter() -> bool {
    try_use_context::<AmbientCodeHighlighter>().is_some()
}

/// Returns `true` when the nearest enclosing [`AmbientCodeHighlighter`] is mutable.
#[must_use]
pub fn has_mutable_ambient_code_highlighter() -> bool {
    try_use_context::<AmbientCodeHighlighter>().is_some_and(|a| a.inner.borrow().mutable)
}

/// Returns `true` when an enclosing immutable [`AmbientCodeHighlighter`] matches `target` and
/// `prehighlighted_at_parse`.
#[must_use]
pub fn has_matching_ambient_code_highlighter(
    target: Option<&Arc<dyn CodeHighlighter>>,
    prehighlighted_at_parse: bool,
) -> bool {
    try_use_context::<AmbientCodeHighlighter>()
        .is_some_and(|ambient| ambient.matches_reusable(target, prehighlighted_at_parse))
}

/// Provides an immutable ambient [`CodeHighlighter`] (`Some` or `None`) for descendants.
pub fn provide_ambient_code_highlighter(
    highlighter: Option<Arc<dyn CodeHighlighter>>,
    prehighlighted_at_parse: bool,
) -> AmbientCodeHighlighter {
    let ambient = AmbientCodeHighlighter::new(highlighter, prehighlighted_at_parse, false);
    provide_context(ambient.clone());
    ambient
}

/// Provides a mutable ambient [`CodeHighlighter`] context that can be synchronized after mount.
pub fn provide_mutable_ambient_code_highlighter(
    highlighter: Option<Arc<dyn CodeHighlighter>>,
    prehighlighted_at_parse: bool,
) -> AmbientCodeHighlighter {
    let ambient = AmbientCodeHighlighter::new(highlighter, prehighlighted_at_parse, true);
    provide_context(ambient.clone());
    ambient
}

/// Resolves the winning [`CodeHighlighter`] (`MarkdownCallbacks` > `AmbientCodeHighlighter` >
/// `MarkdownHostContext`) alongside the enclosing [`AmbientCodeHighlighter`] cache only when its
/// active highlighter matches the winner by `Arc::ptr_eq`.
pub(crate) fn resolve_active_highlighter() -> (
    Option<Arc<dyn CodeHighlighter>>,
    Option<AmbientCodeHighlighter>,
) {
    let ambient = try_use_context::<AmbientCodeHighlighter>();
    if let Some(cb_hl) = try_use_markdown_callbacks().and_then(|cb| cb.code_highlighter) {
        let matching = ambient.filter(|a| a.matches_highlighter(&cb_hl));
        return (Some(cb_hl), matching);
    }
    if let Some(ambient) = ambient {
        let current = ambient.current_highlighter();
        let matching = current.is_some().then_some(ambient);
        return (current, matching);
    }
    let from_host = try_use_markdown_host_context().and_then(|h| h.code_highlighter());
    (from_host, None)
}

/// Resolves the active ambient [`CodeHighlighter`] from enclosing [`crate::MarkdownCallbacks`],
/// ambient [`AmbientCodeHighlighter`], or [`crate::MarkdownHostContext`].
#[must_use]
pub fn try_use_ambient_code_highlighter() -> Option<Arc<dyn CodeHighlighter>> {
    resolve_active_highlighter().0
}

/// Highlights `code` using the active [`CodeHighlighter`] when present (cached per surface when
/// matching the ambient cache), falling back to `limn-hl` ([`highlight_code`]). Skips highlighting
/// on empty input.
#[must_use]
pub fn highlight_with_ambient_highlighter(
    lang: Option<&str>,
    code: &str,
    highlight_lines: &[usize],
) -> HighlightedCode {
    if code.is_empty() {
        return HighlightedCode::new();
    }
    let (winner, matching_ambient) = resolve_active_highlighter();
    if let Some(ambient) = matching_ambient {
        if let Some(custom) = ambient.highlight_cached(lang, code, highlight_lines) {
            return custom;
        }
        return highlight_code(lang, code, highlight_lines);
    }
    if let Some(h) = winner {
        return highlight_code_with(Some(h.as_ref()), lang, code, highlight_lines);
    }
    highlight_code(lang, code, highlight_lines)
}
