//! The index: which word stands in which field of which document, and what a query finds in it.

mod edit;
mod ranking;

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use crate::distance::errors;
use crate::intent::{IntentEntry, IntentMap, IntentMapBuilder, IntentScoring};
use crate::set::DocumentSet;
use crate::words::{Word, fold_into, original_part, query_in_budget, unspaced, word_ranges, words};

/// Where a word stands. Ordered by document, field and position.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Place {
    document: usize,
    field: usize,
    position: usize,
}

#[derive(Clone, Debug)]
struct Postings {
    places: Vec<Place>,
    /// Count documents once, even across fields and multiple occurrences.
    frequency: usize,
}

impl Postings {
    fn new(places: Vec<Place>) -> Self {
        let frequency = places.chunk_by(|a, b| a.document == b.document).count();
        Self { places, frequency }
    }
}

type Aliases = HashMap<String, String>;

fn collect_fields(document: usize, fields: &[&str], out: &mut HashMap<String, Vec<Place>>) {
    for (field, text) in fields.iter().enumerate() {
        for (position, word) in words(text).enumerate() {
            out.entry(word.folded).or_default().push(Place {
                document,
                field,
                position,
            });
        }
    }
}

// Apply the final alias table once, including to documents added before an alias was registered.
fn canonicalize(
    mut terms: HashMap<String, Vec<Place>>,
    aliases: &Aliases,
) -> HashMap<String, Vec<Place>> {
    let moves: Vec<_> = aliases
        .iter()
        .filter_map(|(word, same)| terms.remove(word).map(|places| (same, places)))
        .collect();
    for (same, places) in moves {
        let list = terms.entry(same.clone()).or_default();
        let merge = !list.is_empty();
        list.extend(places);
        if merge {
            list.sort_unstable();
        }
    }
    terms
}

/// How well a word of the index answers one of the query.
const EXACT: f32 = 1.0;
const BEGINS: f32 = 0.6;
const INSIDE: f32 = 0.3;
const MISTYPED: f32 = 0.25;
const BEGINS_MISTYPED: f32 = 0.1;
/// What two words of the query add if they follow each other in the document as well.
const TOGETHER: f32 = 0.5;

/// Words shorter than this are not looked for inside others, and are taken as they are typed.
const SHORTEST_INSIDE: usize = 4;

/// Documents to be searched; [`Index::builder`] makes one.
#[derive(Clone, Debug)]
pub struct Index {
    weights: Vec<f32>,
    aliases: Arc<Aliases>,
    /// Sorted stable IDs. Only live documents occupy ranking slots.
    documents: Vec<usize>,
    vocabulary: Vec<(String, Postings)>,
    intents: Vec<IntentMap>,
}

#[derive(Debug)]
pub struct IndexBuilder {
    weights: Vec<f32>,
    aliases: Aliases,
    documents: usize,
    words: HashMap<String, Vec<Place>>,
    intents: Option<IntentMapBuilder>,
    prebuilt_intents: Option<IntentMap>,
}

impl IndexBuilder {
    /// Treats `word` as `same` in documents and queries alike: `alias("number", "no")`.
    #[must_use]
    pub fn alias(mut self, word: &str, same: &str) -> Self {
        let single = |text: &str| {
            let mut terms = words(text);
            let one = terms.next()?;
            terms.next().is_none().then_some(one.folded)
        };
        if let (Some(word), Some(same)) = (single(word), single(same)) {
            self.aliases.insert(word, same);
        }
        self
    }

    fn intents_mut(&mut self) -> &mut IntentMapBuilder {
        self.intents.get_or_insert_with(IntentMapBuilder::new)
    }

    /// Registers a natural-language intent phrase for `document` (e.g. `"change my password"`).
    pub fn intent_phrase(&mut self, document: usize, phrase: impl Into<String>) -> &mut Self {
        self.intents_mut().add_phrase(document, phrase);
        self
    }

    /// Registers multiple natural-language intent phrases for `document`.
    pub fn intent_phrases<I, S>(&mut self, document: usize, phrases: I) -> &mut Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.intents_mut().add_phrases(document, phrases);
        self
    }

    /// Registers a full [`IntentEntry`] for a document.
    pub fn intent_entry(&mut self, entry: IntentEntry) -> &mut Self {
        self.intents_mut().add_entry(entry);
        self
    }

    /// Registers a directional intent synonym (`from` expands to `to`, single word or phrase).
    #[must_use]
    pub fn synonym(mut self, from: &str, to: &str) -> Self {
        self.intents_mut().add_synonym(from, to);
        self
    }

    /// Registers a bidirectional intent synonym group.
    #[must_use]
    pub fn synonym_group<I, S>(mut self, members: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        self.intents_mut().add_synonym_group(members);
        self
    }

    /// Overrides the [`IntentScoring`] weights used for intent matching.
    #[must_use]
    pub fn intent_scoring(mut self, scoring: IntentScoring) -> Self {
        let builder = self.intents.take().unwrap_or_default().scoring(scoring);
        self.intents = Some(builder);
        self
    }

    /// Attaches a pre-built [`IntentMap`] to this index.
    #[must_use]
    pub fn with_intent_map(mut self, intents: IntentMap) -> Self {
        self.prebuilt_intents = Some(intents);
        self
    }

    /// Adds a document with a text for each field, in the order of the weights, and returns its number. The first is 0.
    ///
    /// # Panics
    /// If there are more texts than fields.
    pub fn add(&mut self, fields: &[&str]) -> usize {
        assert!(
            fields.len() <= self.weights.len(),
            "{} texts for {} fields",
            fields.len(),
            self.weights.len()
        );
        let document = self.documents;
        self.documents += 1;
        collect_fields(document, fields, &mut self.words);
        document
    }

    #[must_use]
    pub fn build(self) -> Index {
        let mut vocabulary: Vec<_> = canonicalize(self.words, &self.aliases)
            .into_iter()
            .map(|(word, places)| (word, Postings::new(places)))
            .collect();
        vocabulary.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        let mut intents = Vec::new();
        if let Some(prebuilt) = self.prebuilt_intents {
            intents.push(prebuilt);
        }
        if let Some(builder) = self.intents.filter(|b| !b.is_empty()) {
            intents.push(builder.build());
        }
        for intents in &mut intents {
            intents
                .entries
                .retain(|entry| entry.target < self.documents);
        }
        intents.retain(|map| !map.is_empty());
        Index {
            weights: self.weights,
            aliases: Arc::new(self.aliases),
            documents: (0..self.documents).collect(),
            vocabulary,
            intents,
        }
    }
}

/// A document that answers the query.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub document: usize,
    /// Only for comparing with the other hits of the same query.
    pub score: f32,
}

/// What a query found: the best first, equally good ones in the order they were added.
#[derive(Clone, Debug, Default)]
pub struct Results {
    pub hits: Vec<Hit>,
    pub matcher: Matcher,
}

impl Results {
    #[must_use]
    pub fn documents(&self) -> DocumentSet {
        self.hits.iter().map(|hit| hit.document).collect()
    }
}

/// Finds in any text the words that a query stands for, among them the ones it only meant.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Matcher {
    /// Words of the index, ordered, with what they were found for.
    found: Vec<(String, Marked)>,
    aliases: Arc<Aliases>,
}

/// What of a found word is marked.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Marked {
    Whole,
    /// These letters of the folded word.
    Part(Range<usize>),
}

impl Matcher {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.found.is_empty()
    }

    /// The bytes of `text` to highlight, in order and never overlapping.
    #[must_use]
    pub fn ranges(&self, text: &str) -> Vec<Range<usize>> {
        if self.is_empty() {
            return Vec::new();
        }
        let mut buf = String::new();
        word_ranges(text)
            .filter_map(|range| {
                let source = &text[range.clone()];
                fold_into(source, &mut buf);
                let same = self.aliases.get(&buf).unwrap_or(&buf);
                let at = self
                    .found
                    .binary_search_by(|found| found.0.cmp(same))
                    .ok()?;
                Some(match &self.found[at].1 {
                    Marked::Part(part) if *same == buf => {
                        let bytes = original_part(source, part, &mut buf);
                        range.start + bytes.start..range.start + bytes.end
                    }
                    _ => range,
                })
            })
            .collect()
    }
}

/// Skip only the first scalar so a closed prefix can still match a later,
/// possibly overlapping occurrence. Ranking and highlighting use the same offset.
fn inside_offset(text: &str, word: &str) -> Option<usize> {
    let first = text.chars().next()?.len_utf8();
    text[first..].find(word).map(|offset| first + offset)
}

/// A word of the query with the words of the index it stands for.
struct Asked {
    /// Index into the vocabulary, and quality.
    words: Vec<(usize, f32)>,
}

impl Index {
    /// An index whose documents have as many fields as there are `weights`; a word in a field of weight 4 counts four
    /// times as much as in one of weight 1.
    #[must_use]
    pub fn builder(weights: &[f32]) -> IndexBuilder {
        IndexBuilder {
            weights: weights
                .iter()
                .map(|&w| if w.is_finite() && w > 0.0 { w } else { 0.0 })
                .collect(),
            aliases: HashMap::new(),
            documents: 0,
            words: HashMap::new(),
            intents: None,
            prebuilt_intents: None,
        }
    }

    /// Returns the primary attached [`IntentMap`], if any intents were registered on this index.
    #[must_use]
    pub fn intents(&self) -> Option<&IntentMap> {
        self.intents.first()
    }

    /// How many documents there are.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.documents.len()
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.documents.is_empty()
    }

    /// The documents that have all words of `query`, in any order and any field.
    ///
    /// The last word may be unfinished unless a space or a sign follows it. Words with a figure (`98`, `5a`) are taken
    /// as they are. A query without a word finds nothing; what to show then is up to the caller.
    /// Queries over 64 KiB or 256 words return no results.
    #[must_use]
    pub fn search(&self, query: &str) -> Results {
        if self.is_empty() || !query_in_budget(query) {
            return Results::default();
        }
        let typed: Vec<Word> = words(query).collect();
        let open = typed
            .last()
            .is_some_and(|last| last.range.end == query.len());
        let mut found: Vec<(String, Marked)> = Vec::new();
        let asked: Vec<Asked> = typed
            .iter()
            .enumerate()
            .map(|(at, word)| {
                let word = self.aliases.get(&word.folded).unwrap_or(&word.folded);
                let asked = Asked {
                    words: self.standing_for(word, open && at + 1 == typed.len()),
                };
                found.extend(asked.words.iter().map(|&(term, quality)| {
                    let text = &self.vocabulary[term].0;
                    let offset = if quality == INSIDE {
                        inside_offset(text, word)
                    } else if quality == BEGINS {
                        text.find(word.as_str())
                    } else {
                        None
                    };
                    let marked = offset.map(|from| Marked::Part(from..from + word.len()));
                    (text.clone(), marked.unwrap_or(Marked::Whole))
                }));
                asked
            })
            .collect();
        found.sort_by(|a, b| a.0.cmp(&b.0));
        found.dedup_by(|next, kept| {
            let same = next.0 == kept.0;
            if same && next.1 != kept.1 {
                kept.1 = Marked::Whole;
            }
            same
        });
        let hits = self.rank(&asked, query);
        Results {
            hits,
            matcher: Matcher {
                found,
                aliases: self.aliases.clone(),
            },
        }
    }

    /// The words of the index that `word` stands for. Typing errors are looked for only if nothing else fits, so that
    /// a word that exists never drags its neighbours along.
    fn standing_for(&self, word: &str, open: bool) -> Vec<(usize, f32)> {
        let from = self
            .vocabulary
            .partition_point(|(other, _)| other.as_str() < word);
        let exact = self
            .vocabulary
            .get(from)
            .is_some_and(|(other, _)| other == word);
        let figures = word.contains(char::is_numeric);
        if figures && !open {
            return if exact {
                vec![(from, EXACT)]
            } else {
                Vec::new()
            };
        }
        let mut out: Vec<(usize, f32)> = Vec::new();
        if open {
            // `numb` is on its way to `number`, which stands in the index as `no`.
            let meant = self
                .aliases
                .iter()
                .filter(|(other, _)| other.starts_with(word));
            out.extend(
                meant
                    .filter_map(|(_, same)| {
                        self.vocabulary
                            .binary_search_by(|(other, _)| other.cmp(same))
                            .ok()
                    })
                    .map(|term| (term, BEGINS)),
            );
        }
        let letters = word.chars().count();
        let inside = !figures && letters >= SHORTEST_INSIDE;
        let cjk = !figures && word.contains(unspaced);
        if inside || cjk {
            for (term, (other, _)) in self.vocabulary.iter().enumerate() {
                if other == word {
                    out.push((term, EXACT));
                } else if (open || cjk) && other.starts_with(word) {
                    out.push((term, BEGINS));
                } else if inside_offset(other, word).is_some() {
                    out.push((term, INSIDE));
                }
            }
        } else if open {
            let begins = self.vocabulary[from..]
                .iter()
                .take_while(|(other, _)| other.starts_with(word))
                .count();
            out.extend(
                (from..from + begins)
                    .map(|term| (term, if term == from && exact { EXACT } else { BEGINS })),
            );
        } else if exact {
            out.push((from, EXACT));
        }
        if !out.is_empty() || !inside || letters > crate::distance::LONGEST {
            return out;
        }
        let typed: Vec<char> = word.chars().collect();
        let most = if letters < 7 { 1 } else { 2 };
        let mut fewest = most;
        for (term, (other, _)) in self.vocabulary.iter().enumerate() {
            // Byte length cannot bound edit distance across different UTF-8 widths.
            // Count at most enough scalars to rule out a closed match.
            if !open
                && other
                    .chars()
                    .take(letters + most + 1)
                    .count()
                    .abs_diff(letters)
                    > most
            {
                continue;
            }
            if let Some(count) = errors(&typed, other, fewest, open) {
                if count < fewest {
                    out.clear();
                    fewest = count;
                }
                let whole = !open || errors(&typed, other, count, false).is_some();
                out.push((term, if whole { MISTYPED } else { BEGINS_MISTYPED }));
            }
        }
        out
    }
}
