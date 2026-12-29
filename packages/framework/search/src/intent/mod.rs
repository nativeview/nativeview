//! Natural-language intent and synonym matching (`IntentMap`, `IntentEntry`, `IntentMatch`).
//!
//! Matches user intents like `"change my password"`, `"turn on dark mode"`, or `"sign out"`
//! against command/settings entries even when the user's phrasing shares few or no literal words
//! with the destination title. Supports multi-word phrase intents, directional and bidirectional
//! synonyms, locale-friendly accent/case folding via [`crate::words`], configurable scoring, and
//! zero-allocation steady-state queries via [`IntentScratch`].

mod builder;

pub use builder::IntentMapBuilder;

use crate::words::{fold_into, query_in_budget, word_ranges};

/// Sentinel token ID for a query word absent from the built vocabulary.
const UNKNOWN_TOKEN: u32 = u32::MAX;

/// Default natural-language filler words ignored during intent token matching (preserved for exact
/// phrase tie-breaking).
pub const DEFAULT_STOP_WORDS: &[&str] = &[
    "a", "an", "and", "at", "can", "do", "for", "how", "i", "in", "is", "it", "me", "my", "of",
    "on", "or", "please", "the", "to", "want", "where", "with", "das", "der", "die", "ein", "eine",
    "ich", "mein", "meine", "mit", "und", "wie", "wo", "zu",
];

/// Configurable scoring weights for [`IntentMap`] and [`crate::Index`] intent integration.
///
/// Default values keep the ranking hierarchy deterministic when integrated into [`crate::Index`]:
/// exact title match > title prefix > exact intent phrase > contained/token intent > fuzzy typo.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IntentScoring {
    /// Score multiplier for an exact phrase match (verbatim or stop-word-normalized).
    pub exact_phrase: f32,
    /// Score multiplier when the query contains an intent phrase or vice versa.
    pub contained_phrase: f32,
    /// Base score multiplier for synonym-expanded token overlap.
    pub token_overlap: f32,
    /// Relative weight (`0.0..=1.0`) when a query token matches via a synonym rather than verbatim.
    pub synonym_factor: f32,
    /// Relative weight against the primary field's exact score when merged into [`crate::Index`].
    pub index_scale: f32,
}

impl Default for IntentScoring {
    fn default() -> Self {
        Self {
            exact_phrase: 1.0,
            contained_phrase: 0.78,
            token_overlap: 0.64,
            synonym_factor: 0.92,
            index_scale: 0.44,
        }
    }
}

impl IntentScoring {
    // Invalid multipliers fall back to their documented defaults, zero disables a weight.
    fn validated(self) -> Self {
        let defaults = Self::default();
        let weight = |value: f32, fallback| {
            if value.is_finite() && value >= 0.0 {
                value
            } else {
                fallback
            }
        };
        Self {
            exact_phrase: weight(self.exact_phrase, defaults.exact_phrase),
            contained_phrase: weight(self.contained_phrase, defaults.contained_phrase),
            token_overlap: weight(self.token_overlap, defaults.token_overlap),
            synonym_factor: weight(self.synonym_factor, defaults.synonym_factor).min(1.0),
            index_scale: weight(self.index_scale, defaults.index_scale),
        }
    }
}

/// How an [`IntentMatch`] matched a query.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum IntentMatchKind {
    /// Matched via stop-word-stripped, synonym-expanded intent tokens.
    TokenIntent = 1,
    /// Query contained an intent phrase (or an intent phrase contained the query).
    ContainedPhrase = 2,
    /// Query matched an intent phrase exactly (verbatim or after stripping stop words).
    ExactPhrase = 3,
}

/// One ranked destination matched by [`IntentMap`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IntentMatch {
    /// Target identifier (e.g. document index in [`crate::Index`] or command/setting ID).
    pub target: usize,
    /// Relevance score (higher is better).
    pub score: f32,
    /// Match tier for diagnostics and deterministic tie-breaking.
    pub kind: IntentMatchKind,
    /// Index of the winning phrase on the entry, when matched by a registered phrase.
    pub matched_phrase: Option<usize>,
}

/// Declarative intent specification for one target document, command, or setting.
#[derive(Clone, Debug, PartialEq)]
pub struct IntentEntry {
    /// Target identifier (e.g. document index in [`crate::Index`]).
    pub target: usize,
    /// Multi-word natural-language intent phrases (e.g. `"change my password"`, `"sign out"`).
    pub phrases: Vec<String>,
    /// Extra domain keywords or action verbs associated with this target.
    pub keywords: Vec<String>,
    /// Per-entry relevance multiplier (defaults to `1.0`).
    pub boost: f32,
}

impl IntentEntry {
    /// Creates an empty intent entry for `target` with default boost `1.0`.
    #[must_use]
    pub fn new(target: usize) -> Self {
        Self {
            target,
            phrases: Vec::new(),
            keywords: Vec::new(),
            boost: 1.0,
        }
    }

    /// Adds one natural-language intent phrase.
    #[must_use]
    pub fn phrase(mut self, phrase: impl Into<String>) -> Self {
        self.phrases.push(phrase.into());
        self
    }

    /// Adds multiple natural-language intent phrases.
    #[must_use]
    pub fn phrases<I, S>(mut self, phrases: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.phrases.extend(phrases.into_iter().map(Into::into));
        self
    }

    /// Adds one extra keyword associated with this target.
    #[must_use]
    pub fn keyword(mut self, keyword: impl Into<String>) -> Self {
        self.keywords.push(keyword.into());
        self
    }

    /// Adds multiple extra keywords associated with this target.
    #[must_use]
    pub fn keywords<I, S>(mut self, keywords: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.keywords.extend(keywords.into_iter().map(Into::into));
        self
    }

    /// Sets the per-entry score boost multiplier (clamped to positive finite values).
    #[must_use]
    pub fn boost(mut self, boost: f32) -> Self {
        if boost.is_finite() && boost > 0.0 {
            self.boost = boost;
        }
        self
    }
}

/// Reusable scratch buffers for zero-allocation steady-state [`IntentMap::query_into`] calls.
#[derive(Clone, Debug, Default)]
pub struct IntentScratch {
    word_buf: String,
    raw_tokens: Vec<u32>,
    content_tokens: Vec<u32>,
    rewrite_hits: Vec<(u32, usize)>,
    slot_concepts: Vec<u32>,
    slot_ranges: Vec<(usize, usize)>,
}

impl IntentScratch {
    /// Creates a reusable scratch workspace pre-sized for typical queries (zero steady-state
    /// heap allocations across [`IntentMap::query_into`]).
    #[must_use]
    pub fn new() -> Self {
        Self {
            word_buf: String::with_capacity(32),
            raw_tokens: Vec::with_capacity(16),
            content_tokens: Vec::with_capacity(16),
            rewrite_hits: Vec::with_capacity(8),
            slot_concepts: Vec::with_capacity(32),
            slot_ranges: Vec::with_capacity(16),
        }
    }

    fn clear(&mut self) {
        self.word_buf.clear();
        self.raw_tokens.clear();
        self.content_tokens.clear();
        self.rewrite_hits.clear();
        self.slot_concepts.clear();
        self.slot_ranges.clear();
    }
}

#[derive(Clone, Debug)]
pub(super) struct CompiledPhrase {
    pub(super) phrase_index: usize,
    pub(super) raw_tokens: Vec<u32>,
    pub(super) content_tokens: Vec<u32>,
}

#[derive(Clone, Debug)]
pub(super) struct CompiledEntry {
    pub(super) target: usize,
    pub(super) boost: f32,
    pub(super) phrases: Vec<CompiledPhrase>,
    pub(super) verbatim_tokens: Vec<u32>,
    /// Concept and the first phrase that contains it (None for keyword-only matches).
    pub(super) expanded_concepts: Vec<(u32, Option<usize>)>,
}

#[derive(Clone, Debug)]
pub(super) struct PhraseRewrite {
    pub(super) from: Vec<u32>,
    pub(super) to_concepts: Vec<u32>,
}

/// Compiled, immutable natural-language intent and synonym matcher.
#[derive(Clone, Debug)]
pub struct IntentMap {
    pub(super) scoring: IntentScoring,
    pub(super) vocab: Vec<String>,
    pub(super) stop_words: Vec<u32>,
    pub(super) word_edges: Vec<(u32, u32)>,
    pub(super) phrase_rewrites: Vec<PhraseRewrite>,
    pub(super) entries: Vec<CompiledEntry>,
}

impl IntentMap {
    /// Starts building a new [`IntentMap`].
    #[must_use]
    pub fn builder() -> IntentMapBuilder {
        IntentMapBuilder::new()
    }

    /// Returns the active [`IntentScoring`] weights.
    #[must_use]
    pub const fn scoring(&self) -> IntentScoring {
        self.scoring
    }

    /// Returns `true` when no intent entries are indexed.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Number of indexed target entries.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Evaluates `query` against all registered intents and returns ranked matches (best first).
    /// Queries over 64 KiB or 256 words return no results.
    #[must_use]
    pub fn query(&self, query: &str) -> Vec<IntentMatch> {
        if self.entries.is_empty() || query.is_empty() || !query_in_budget(query) {
            return Vec::new();
        }
        let mut scratch = IntentScratch::new();
        let mut out = Vec::new();
        self.query_into(query, &mut scratch, &mut out);
        out
    }

    /// Evaluates `query` into caller-owned `out` reusing `scratch` (zero heap allocations in
    /// steady state once `scratch` and `out` have capacity).
    pub fn query_into(&self, query: &str, scratch: &mut IntentScratch, out: &mut Vec<IntentMatch>) {
        out.clear();
        if self.entries.is_empty() || query.is_empty() || !query_in_budget(query) {
            return;
        }
        scratch.clear();
        let vocab = &self.vocab;
        let stop_words = &self.stop_words;
        let mut last_prefix_start: Option<usize> = None;
        let mut last_prefix_end: usize = 0;

        for range in word_ranges(query) {
            let is_last = range.end == query.len();
            fold_into(&query[range], &mut scratch.word_buf);
            let folded = scratch.word_buf.as_str();
            let pos = vocab.partition_point(|v| v.as_str() < folded);
            let exact = vocab.get(pos).is_some_and(|v| v.as_str() == folded);
            let tok = if exact {
                u32::try_from(pos).unwrap_or(UNKNOWN_TOKEN)
            } else {
                UNKNOWN_TOKEN
            };
            scratch.raw_tokens.push(tok);
            let is_sw = tok != UNKNOWN_TOKEN && stop_words.binary_search(&tok).is_ok();
            if !is_sw {
                scratch.content_tokens.push(tok);
            }
            if is_last && !is_sw && folded.len() >= 3 {
                let pos = pos + usize::from(exact);
                let mut end = pos;
                while end < vocab.len() && vocab[end].starts_with(folded) {
                    end += 1;
                }
                if end > pos {
                    last_prefix_start = Some(pos);
                    last_prefix_end = end;
                }
            }
        }

        if scratch.raw_tokens.is_empty() {
            return;
        }

        let content_len = scratch.content_tokens.len();
        for idx in 0..content_len {
            let start = scratch.slot_concepts.len();
            let tok = scratch.content_tokens[idx];
            if tok != UNKNOWN_TOKEN {
                scratch.slot_concepts.push(tok);
                scratch
                    .slot_concepts
                    .extend(expansions(&self.word_edges, tok));
            }
            if idx + 1 == content_len
                && let Some(p_start) = last_prefix_start
            {
                for p_idx in p_start..last_prefix_end {
                    if let Ok(ptok) = u32::try_from(p_idx)
                        && self.stop_words.binary_search(&ptok).is_err()
                    {
                        scratch.slot_concepts.push(ptok);
                        scratch
                            .slot_concepts
                            .extend(expansions(&self.word_edges, ptok));
                    }
                }
            }
            let end = scratch.slot_concepts.len();
            scratch.slot_ranges.push((start, end));
        }

        for rw in &self.phrase_rewrites {
            if contains_subslice(&scratch.raw_tokens, &rw.from) {
                let non_stop_len = rw
                    .from
                    .iter()
                    .filter(|&&t| self.stop_words.binary_search(&t).is_err())
                    .count()
                    .max(1);
                for &concept in &rw.to_concepts {
                    scratch.rewrite_hits.push((concept, non_stop_len));
                }
            }
        }

        for entry in &self.entries {
            if let Some(matched) = self.score_entry(entry, scratch) {
                out.push(matched);
            }
        }
        sort_matches(out);
    }

    fn score_entry(&self, entry: &CompiledEntry, scratch: &IntentScratch) -> Option<IntentMatch> {
        let mut best_score = 0.0_f32;
        let mut best_kind = IntentMatchKind::TokenIntent;
        let mut best_phrase: Option<usize> = None;

        for phrase in &entry.phrases {
            if phrase.raw_tokens == scratch.raw_tokens {
                let s = self.scoring.exact_phrase;
                if s > best_score {
                    best_score = s;
                    best_kind = IntentMatchKind::ExactPhrase;
                    best_phrase = Some(phrase.phrase_index);
                }
                continue;
            }
            if !phrase.content_tokens.is_empty() && phrase.content_tokens == scratch.content_tokens
            {
                let s = self.scoring.exact_phrase * 0.98;
                if s > best_score {
                    best_score = s;
                    best_kind = IntentMatchKind::ExactPhrase;
                    best_phrase = Some(phrase.phrase_index);
                }
                continue;
            }
            if !phrase.content_tokens.is_empty() {
                let q_len = scratch.content_tokens.len();
                let p_len = phrase.content_tokens.len();
                let contained = if q_len > p_len {
                    contains_subslice(&scratch.content_tokens, &phrase.content_tokens)
                } else if p_len > q_len {
                    contains_subslice(&phrase.content_tokens, &scratch.content_tokens)
                } else {
                    false
                };
                if contained {
                    let coverage = (q_len.min(p_len) as f32) / (q_len.max(p_len) as f32);
                    let s = self.scoring.contained_phrase * (0.75 + 0.25 * coverage);
                    if s > best_score {
                        best_score = s;
                        best_kind = IntentMatchKind::ContainedPhrase;
                        best_phrase = Some(phrase.phrase_index);
                    }
                }
            }
        }

        let mut matched_weight = 0.0_f32;
        let mut matched_slots = 0usize;
        let total_slots = scratch.slot_ranges.len();
        for (slot_idx, &(start, end)) in scratch.slot_ranges.iter().enumerate() {
            let candidates = &scratch.slot_concepts[start..end];
            if candidates.is_empty() {
                continue;
            }
            let verbatim_tok = scratch.content_tokens[slot_idx];
            if verbatim_tok != UNKNOWN_TOKEN
                && entry.verbatim_tokens.binary_search(&verbatim_tok).is_ok()
            {
                matched_weight += 1.0;
                matched_slots += 1;
            } else if candidates.iter().any(|c| {
                entry
                    .expanded_concepts
                    .binary_search_by_key(c, |&(id, _)| id)
                    .is_ok()
            }) {
                matched_weight += self.scoring.synonym_factor;
                matched_slots += 1;
            }
        }

        let mut best_rewrite_span = 0usize;
        let mut rewrite_phrase = None;
        for &(concept, span) in &scratch.rewrite_hits {
            if span > best_rewrite_span
                && let Ok(pos) = entry
                    .expanded_concepts
                    .binary_search_by_key(&concept, |&(id, _)| id)
            {
                best_rewrite_span = span;
                rewrite_phrase = entry.expanded_concepts[pos].1;
            }
        }
        if best_rewrite_span > 0 {
            if best_rewrite_span >= total_slots {
                let s = self.scoring.exact_phrase * self.scoring.synonym_factor;
                if s > best_score {
                    best_score = s;
                    best_kind = IntentMatchKind::ContainedPhrase;
                    best_phrase = rewrite_phrase;
                }
            } else {
                let extra = best_rewrite_span.min(total_slots.saturating_sub(matched_slots));
                if extra > 0 {
                    matched_slots += extra;
                    matched_weight += (extra as f32) * self.scoring.synonym_factor;
                }
            }
        }

        if matched_slots > 0 && total_slots > 0 {
            let coverage = matched_weight / (total_slots as f32);
            let multi_word_bonus = if matched_slots == total_slots && total_slots >= 2 {
                1.18
            } else {
                1.0
            };
            let s = (self.scoring.token_overlap * coverage * multi_word_bonus)
                .min(self.scoring.exact_phrase * 0.94);
            if s > best_score {
                best_score = s;
                best_kind = IntentMatchKind::TokenIntent;
                best_phrase = None;
            }
        }

        let best_score = (best_score * entry.boost).min(f32::MAX);
        (best_score > 0.0).then_some(IntentMatch {
            target: entry.target,
            score: best_score,
            kind: best_kind,
            matched_phrase: best_phrase,
        })
    }
}

fn expansions(edges: &[(u32, u32)], token: u32) -> impl Iterator<Item = u32> + '_ {
    let pos = edges.partition_point(|&(src, _)| src < token);
    edges[pos..]
        .iter()
        .take_while(move |&&(src, _)| src == token)
        .map(|&(_, dst)| dst)
}

pub(super) fn contains_subslice(haystack: &[u32], needle: &[u32]) -> bool {
    !needle.is_empty()
        && haystack.len() >= needle.len()
        && haystack.windows(needle.len()).any(|w| w == needle)
}

fn sort_matches(out: &mut [IntentMatch]) {
    out.sort_unstable_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| b.kind.cmp(&a.kind))
            .then_with(|| a.target.cmp(&b.target))
    });
}
