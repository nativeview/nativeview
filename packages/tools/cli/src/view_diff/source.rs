//! Warm per-file `view!` baseline: one source version with its reusable token tables, parse-free
//! `view!` sites, and lazily parsed `view!` bodies.
//!
//! The watch loop keeps the last accepted version of every file as a [`ViewSource`], so a save
//! lexes and scans only the new text and parses only the `view!` bodies whose tokens changed
//! (instead of re-lexing and re-parsing both versions of the whole file).

use std::cell::OnceCell;

use nativeview_view_syntax::{
    Lex, LexError, LexTables, SyntaxError, ViewBlock, ViewSite, scan_lex_view_sites,
};

use super::ViewDiffOutcome;

/// One version of a watched `.rs` file, lexed on first use.
#[derive(Debug)]
pub struct ViewSource {
    src: String,
    index: OnceCell<Result<ViewIndex, LexError>>,
}

/// Token tables, `view!` sites (pre-order), and per-site lazily parsed bodies of one source.
/// Its buffers are recycled across saves (see [`ViewSource::into_index`]), so indexing a new
/// version allocates nothing once their capacity suffices.
#[derive(Debug, Default)]
pub struct ViewIndex {
    tables: LexTables,
    pub(super) sites: Vec<ViewSite>,
    bodies: Vec<OnceCell<Result<ViewBlock, SyntaxError>>>,
}

impl ViewSource {
    /// Lazily indexed source: files seeded at startup are only lexed once they change.
    pub fn new(src: String) -> Self {
        Self {
            src,
            index: OnceCell::new(),
        }
    }

    /// Eagerly indexed source, built in the buffers of a recycled `index` (see
    /// [`Self::into_index`]; `ViewIndex::default()` for none).
    pub fn lexed(src: String, index: ViewIndex) -> Self {
        let index = index.build(&src);
        Self {
            src,
            index: OnceCell::from(index),
        }
    }

    /// Returns the raw Rust source text held by this baseline.
    #[inline]
    pub fn src(&self) -> &str {
        &self.src
    }

    /// Releases this version's index buffers for reuse by the next [`Self::lexed`].
    pub fn into_index(self) -> Option<ViewIndex> {
        self.index.into_inner()?.ok()
    }

    /// Classifies the edit from this (baseline) version to `new` for the file at `rel_file`.
    pub fn diff(&self, rel_file: &str, new: &ViewSource, generation: u64) -> ViewDiffOutcome {
        super::diff::diff_sources(rel_file, self, new, generation)
    }

    pub(super) fn index(&self) -> Result<&ViewIndex, &LexError> {
        self.index
            .get_or_init(|| ViewIndex::default().build(&self.src))
            .as_ref()
    }
}

impl ViewIndex {
    fn build(mut self, src: &str) -> Result<Self, LexError> {
        self.tables.tokenize_into(src)?;
        scan_lex_view_sites(&self.tables.lex(src), &mut self.sites);
        self.bodies.clear();
        self.bodies.resize_with(self.sites.len(), OnceCell::new);
        Ok(self)
    }

    #[inline]
    pub(super) fn lex<'a>(&'a self, src: &'a ViewSource) -> Lex<'a> {
        self.tables.lex(&src.src)
    }

    /// Parsed body of site `idx` (parsed once per source version, then cached).
    pub(super) fn body(
        &self,
        idx: usize,
        lex: &Lex<'_>,
        rel_file: &str,
    ) -> &Result<ViewBlock, SyntaxError> {
        self.bodies[idx].get_or_init(|| self.sites[idx].parse(lex, rel_file))
    }
}
