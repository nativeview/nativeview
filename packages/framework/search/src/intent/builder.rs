//! Builder and vocabulary compiler for [`IntentMap`].

use std::collections::{BTreeMap, BTreeSet};

use crate::words::{fold, words};

use super::{
    CompiledEntry, CompiledPhrase, DEFAULT_STOP_WORDS, IntentEntry, IntentMap, IntentScoring,
    PhraseRewrite, contains_subslice,
};

/// Builder for [`IntentMap`].
#[derive(Clone, Debug)]
pub struct IntentMapBuilder {
    scoring: IntentScoring,
    stop_words: BTreeSet<String>,
    directional: Vec<(String, String)>,
    groups: Vec<Vec<String>>,
    entries: BTreeMap<usize, IntentEntry>,
}

impl Default for IntentMapBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl IntentMapBuilder {
    /// Creates a new builder seeded with [`DEFAULT_STOP_WORDS`].
    #[must_use]
    pub fn new() -> Self {
        let stop_words = DEFAULT_STOP_WORDS.iter().map(|s| fold(s)).collect();
        Self {
            scoring: IntentScoring::default(),
            stop_words,
            directional: Vec::new(),
            groups: Vec::new(),
            entries: BTreeMap::new(),
        }
    }

    /// Replaces the scoring configuration.
    #[must_use]
    pub const fn scoring(mut self, scoring: IntentScoring) -> Self {
        self.scoring = scoring;
        self
    }

    /// Clears all default stop words (useful for domain-specific command palettes).
    #[must_use]
    pub fn without_stop_words(mut self) -> Self {
        self.stop_words.clear();
        self
    }

    /// Adds a stop word ignored during intent token matching.
    #[must_use]
    pub fn stop_word(mut self, word: &str) -> Self {
        let folded = fold(word);
        if !folded.is_empty() {
            self.stop_words.insert(folded);
        }
        self
    }

    /// Registers a directional synonym: queries matching `from` also match `to` (single words or
    /// multi-word phrases like `synonym("sign out", "logout")`), without mapping `to` back to `from`.
    #[must_use]
    pub fn synonym(mut self, from: &str, to: &str) -> Self {
        self.add_synonym(from, to);
        self
    }

    /// Mutable variant of [`Self::synonym`].
    pub fn add_synonym(&mut self, from: &str, to: &str) -> &mut Self {
        if !from.trim().is_empty() && !to.trim().is_empty() {
            self.directional.push((from.to_owned(), to.to_owned()));
        }
        self
    }

    /// Registers a bidirectional synonym group where every word or phrase matches every other
    /// member (e.g. `["change", "update", "reset", "modify"]`).
    #[must_use]
    pub fn synonym_group<I, S>(mut self, members: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        self.add_synonym_group(members);
        self
    }

    /// Mutable variant of [`Self::synonym_group`].
    pub fn add_synonym_group<I, S>(&mut self, members: I) -> &mut Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let cleaned: Vec<String> = members
            .into_iter()
            .map(|s| s.as_ref().trim().to_owned())
            .filter(|s| !s.is_empty())
            .collect();
        if cleaned.len() >= 2 {
            self.groups.push(cleaned);
        }
        self
    }

    /// Registers or merges an [`IntentEntry`].
    pub fn add_entry(&mut self, entry: IntentEntry) -> &mut Self {
        let slot = self
            .entries
            .entry(entry.target)
            .or_insert_with(|| IntentEntry::new(entry.target));
        slot.phrases.extend(entry.phrases);
        slot.keywords.extend(entry.keywords);
        if entry.boost.is_finite() && entry.boost > 0.0 && (entry.boost - 1.0).abs() > f32::EPSILON
        {
            slot.boost = entry.boost;
        }
        self
    }

    /// Builder-style helper adding one [`IntentEntry`].
    #[must_use]
    pub fn entry(mut self, entry: IntentEntry) -> Self {
        self.add_entry(entry);
        self
    }

    /// Appends one intent phrase to `target`.
    pub fn add_phrase(&mut self, target: usize, phrase: impl Into<String>) -> &mut Self {
        self.entries
            .entry(target)
            .or_insert_with(|| IntentEntry::new(target))
            .phrases
            .push(phrase.into());
        self
    }

    /// Appends multiple intent phrases to `target`.
    pub fn add_phrases<I, S>(&mut self, target: usize, phrases: I) -> &mut Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let entry = self
            .entries
            .entry(target)
            .or_insert_with(|| IntentEntry::new(target));
        entry.phrases.extend(phrases.into_iter().map(Into::into));
        self
    }

    /// Appends one intent keyword to `target`.
    pub fn add_keyword(&mut self, target: usize, keyword: impl Into<String>) -> &mut Self {
        self.entries
            .entry(target)
            .or_insert_with(|| IntentEntry::new(target))
            .keywords
            .push(keyword.into());
        self
    }

    /// Sets the score boost multiplier for `target`.
    pub fn set_boost(&mut self, target: usize, boost: f32) -> &mut Self {
        if boost.is_finite() && boost > 0.0 {
            self.entries
                .entry(target)
                .or_insert_with(|| IntentEntry::new(target))
                .boost = boost;
        }
        self
    }

    /// Returns `true` when no entries have been added.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Compiles all phrases, stop words, and synonyms into an immutable [`IntentMap`].
    #[must_use]
    pub fn build(self) -> IntentMap {
        let mut vocab_set: BTreeSet<String> = BTreeSet::new();
        for sw in &self.stop_words {
            vocab_set.insert(sw.clone());
        }
        let collect_words = |text: &str, set: &mut BTreeSet<String>| {
            for w in words(text) {
                set.insert(w.folded);
            }
        };
        for (from, to) in &self.directional {
            collect_words(from, &mut vocab_set);
            collect_words(to, &mut vocab_set);
        }
        for group in &self.groups {
            for member in group {
                collect_words(member, &mut vocab_set);
            }
        }
        for entry in self.entries.values() {
            for phrase in &entry.phrases {
                collect_words(phrase, &mut vocab_set);
            }
            for kw in &entry.keywords {
                collect_words(kw, &mut vocab_set);
            }
        }

        let vocab: Vec<String> = vocab_set.into_iter().collect();
        let intern = |w: &str| -> Option<u32> {
            vocab
                .binary_search_by(|v| v.as_str().cmp(w))
                .ok()
                .and_then(|idx| u32::try_from(idx).ok())
        };
        let tokenize = |text: &str| -> Vec<u32> {
            words(text).filter_map(|w| intern(&w.folded)).collect()
        };

        let mut stop_words: Vec<u32> = self
            .stop_words
            .iter()
            .filter_map(|sw| intern(sw))
            .collect();
        stop_words.sort_unstable();
        stop_words.dedup();
        let is_stop = |id: u32| stop_words.binary_search(&id).is_ok();

        let group_concept_start = u32::try_from(vocab.len()).unwrap_or(u32::MAX / 2);
        let mut next_concept = group_concept_start;
        let mut word_edges: Vec<(u32, u32)> = Vec::new();
        let mut phrase_rewrites: Vec<PhraseRewrite> = Vec::new();

        for group in &self.groups {
            let concept = next_concept;
            next_concept = next_concept.saturating_add(1);
            for member in group {
                let toks = tokenize(member);
                if toks.len() == 1 {
                    word_edges.push((toks[0], concept));
                } else if toks.len() > 1 {
                    phrase_rewrites.push(PhraseRewrite {
                        from: toks,
                        to_concepts: vec![concept],
                    });
                }
            }
        }

        for (from, to) in &self.directional {
            let from_toks = tokenize(from);
            let to_toks = tokenize(to);
            if from_toks.is_empty() || to_toks.is_empty() {
                continue;
            }
            let mut targets: Vec<u32> = Vec::new();
            for &t in &to_toks {
                if !is_stop(t) {
                    targets.push(t);
                    for &(src, dst) in &word_edges {
                        if src == t {
                            targets.push(dst);
                        }
                    }
                }
            }
            if targets.is_empty() {
                targets.extend_from_slice(&to_toks);
            }
            targets.sort_unstable();
            targets.dedup();
            if from_toks.len() == 1 {
                for &dst in &targets {
                    word_edges.push((from_toks[0], dst));
                }
            } else {
                phrase_rewrites.push(PhraseRewrite {
                    from: from_toks,
                    to_concepts: targets,
                });
            }
        }

        word_edges.sort_unstable();
        word_edges.dedup();

        let mut entries = Vec::with_capacity(self.entries.len());
        for (_, entry) in self.entries {
            let mut compiled_phrases = Vec::with_capacity(entry.phrases.len());
            let mut verbatim_tokens = Vec::new();
            let mut expanded_concepts = Vec::new();

            let mut record_tokens = |raw: &[u32]| {
                for &tok in raw {
                    if !is_stop(tok) {
                        verbatim_tokens.push(tok);
                        expanded_concepts.push(tok);
                        expand_bidirectional(tok, &word_edges, group_concept_start, &mut expanded_concepts);
                    }
                }
                for rw in &phrase_rewrites {
                    if rw.to_concepts.iter().all(|&c| c >= group_concept_start)
                        && contains_subslice(raw, &rw.from)
                    {
                        expanded_concepts.extend_from_slice(&rw.to_concepts);
                    }
                }
            };

            for (phrase_index, phrase) in entry.phrases.iter().enumerate() {
                let raw_tokens = tokenize(phrase);
                if raw_tokens.is_empty() {
                    continue;
                }
                let content_tokens: Vec<u32> = raw_tokens
                    .iter()
                    .copied()
                    .filter(|&t| !is_stop(t))
                    .collect();
                record_tokens(&raw_tokens);
                compiled_phrases.push(CompiledPhrase {
                    phrase_index,
                    raw_tokens,
                    content_tokens,
                });
            }
            for kw in &entry.keywords {
                let raw_tokens = tokenize(kw);
                if !raw_tokens.is_empty() {
                    record_tokens(&raw_tokens);
                }
            }

            verbatim_tokens.sort_unstable();
            verbatim_tokens.dedup();
            expanded_concepts.sort_unstable();
            expanded_concepts.dedup();

            if !compiled_phrases.is_empty() || !verbatim_tokens.is_empty() {
                entries.push(CompiledEntry {
                    target: entry.target,
                    boost: entry.boost,
                    phrases: compiled_phrases,
                    verbatim_tokens,
                    expanded_concepts,
                });
            }
        }

        IntentMap {
            scoring: self.scoring,
            vocab,
            stop_words,
            word_edges,
            phrase_rewrites,
            entries,
        }
    }
}

fn expand_bidirectional(
    tok: u32,
    word_edges: &[(u32, u32)],
    group_concept_start: u32,
    dst: &mut Vec<u32>,
) {
    let mut pos = word_edges.partition_point(|&(src, _)| src < tok);
    while let Some(&(src, concept)) = word_edges.get(pos) {
        if src != tok {
            break;
        }
        if concept >= group_concept_start {
            dst.push(concept);
        }
        pos += 1;
    }
}
