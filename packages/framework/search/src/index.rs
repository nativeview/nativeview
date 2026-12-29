//! The index: which word stands in which field of which document, and what a query finds in it.

use std::collections::HashMap;
use std::ops::Range;

use crate::distance::errors;
use crate::intent::{IntentEntry, IntentMap, IntentMapBuilder, IntentMatch, IntentScoring};
use crate::set::DocumentSet;
use crate::words::{Word, fold, words};

/// Where a word stands. Ordered by document, field and position.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Place {
    document: u32,
    field: u32,
    position: u32,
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
    aliases: HashMap<String, String>,
    documents: usize,
    /// All words, ordered, with where the places of each begin in `places`.
    vocabulary: Vec<(String, u32)>,
    places: Vec<Place>,
    intents: Vec<IntentMap>,
}

#[derive(Debug)]
pub struct IndexBuilder {
    weights: Vec<f32>,
    aliases: HashMap<String, String>,
    documents: usize,
    words: HashMap<String, Vec<Place>>,
    intents: Option<IntentMapBuilder>,
    prebuilt_intents: Option<IntentMap>,
}

impl IndexBuilder {
    /// Treats `word` as `same` in documents and queries alike: `alias("number", "no")`.
    #[must_use]
    pub fn alias(mut self, word: &str, same: &str) -> Self {
        self.aliases.insert(fold(word), fold(same));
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
        for (field, text) in (0..).zip(fields) {
            for (position, word) in (0..).zip(words(text)) {
                let place = Place {
                    document: u32::try_from(document).expect("fewer than 2³² documents"),
                    field,
                    position,
                };
                let word = self
                    .aliases
                    .get(&word.folded)
                    .cloned()
                    .unwrap_or(word.folded);
                self.words.entry(word).or_default().push(place);
            }
        }
        document
    }

    #[must_use]
    pub fn build(self) -> Index {
        let mut all: Vec<_> = self.words.into_iter().collect();
        all.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        let mut places = Vec::with_capacity(all.iter().map(|(_, own)| own.len()).sum());
        let vocabulary = all
            .into_iter()
            .map(|(word, own)| {
                let from = u32::try_from(places.len()).expect("fewer than 2³² words");
                places.extend(own);
                (word, from)
            })
            .collect();
        let mut intents = Vec::new();
        if let Some(prebuilt) = self.prebuilt_intents {
            intents.push(prebuilt);
        }
        if let Some(builder) = self.intents.filter(|b| !b.is_empty()) {
            intents.push(builder.build());
        }
        Index {
            weights: self.weights,
            aliases: self.aliases,
            documents: self.documents,
            vocabulary,
            places,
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
    aliases: HashMap<String, String>,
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
        words(text)
            .filter_map(|word| {
                let same = self.aliases.get(&word.folded).unwrap_or(&word.folded);
                let at = self
                    .found
                    .binary_search_by(|found| found.0.cmp(same))
                    .ok()?;
                Some(match &self.found[at].1 {
                    Marked::Part(part) if *same == word.folded => part_of(text, &word, part),
                    _ => word.range,
                })
            })
            .collect()
    }
}

/// The letters of `word` whose folded form covers `part`.
fn part_of(text: &str, word: &Word, part: &Range<usize>) -> Range<usize> {
    let mut folded = 0;
    let (mut start, mut end) = (word.range.start, word.range.end);
    for (at, c) in text[word.range.clone()].char_indices() {
        let at = word.range.start + at;
        if folded <= part.start {
            start = at;
        }
        if folded >= part.end {
            end = at;
            break;
        }
        folded += fold(c.encode_utf8(&mut [0; 4])).len();
    }
    start..end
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
            weights: weights.to_vec(),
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
        self.documents
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.documents == 0
    }

    /// The documents that have all words of `query`, in any order and any field.
    ///
    /// The last word may be unfinished unless a space or a sign follows it. Words with a figure (`98`, `5a`) are taken
    /// as they are. A query without a word finds nothing; what to show then is up to the caller.
    #[must_use]
    pub fn search(&self, query: &str) -> Results {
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
                    let marked = if quality == BEGINS || quality == INSIDE {
                        text.find(word.as_str())
                            .map(|from| Marked::Part(from..from + word.len()))
                    } else {
                        None
                    };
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
        let mut hits = self.rank(&asked);
        if !self.intents.is_empty() {
            let query_rare = self.query_lexical_rare(&asked, !hits.is_empty());
            for intents in &self.intents {
                let intent_hits = intents.query(query);
                if !intent_hits.is_empty() {
                    self.merge_intent_hits(
                        &mut hits,
                        &intent_hits,
                        intents.scoring().index_scale,
                        query_rare,
                    );
                }
            }
        }
        Results {
            hits,
            matcher: Matcher {
                found,
                aliases: self.aliases.clone(),
            },
        }
    }

    fn query_lexical_rare(&self, asked: &[Asked], has_lexical_hits: bool) -> f32 {
        #[expect(
            clippy::cast_precision_loss,
            reason = "document count scale for intent score calibration"
        )]
        let fallback_rare = (1.0 + self.documents.max(1) as f32).ln().max(1.0);
        if !has_lexical_hits {
            return fallback_rare;
        }
        let mut min_rare = f32::INFINITY;
        for word in asked {
            for &(term, _) in &word.words {
                let places_len = self.places_of(term).len().max(1);
                #[expect(
                    clippy::cast_precision_loss,
                    reason = "a rough measure of how rare a word is"
                )]
                let rare = (1.0 + self.documents as f32 / places_len as f32).ln();
                min_rare = min_rare.min(rare);
            }
        }
        if min_rare.is_finite() {
            min_rare
        } else {
            fallback_rare
        }
    }

    fn merge_intent_hits(
        &self,
        hits: &mut Vec<Hit>,
        intent_hits: &[IntentMatch],
        index_scale: f32,
        ref_rare: f32,
    ) {
        let primary_weight = self
            .weights
            .iter()
            .copied()
            .fold(0.0_f32, f32::max)
            .max(1.0);
        let scale = primary_weight * index_scale * ref_rare;
        for matched in intent_hits {
            if matched.target >= self.documents {
                continue;
            }
            let score = matched.score * scale;
            if let Some(existing) = hits.iter_mut().find(|h| h.document == matched.target) {
                existing.score = existing.score.max(score);
            } else {
                hits.push(Hit {
                    document: matched.target,
                    score,
                });
            }
        }
        hits.sort_by(|a, b| {
            b.score
                .total_cmp(&a.score)
                .then_with(|| a.document.cmp(&b.document))
        });
    }

    fn places_of(&self, term: usize) -> &[Place] {
        let end = self
            .vocabulary
            .get(term + 1)
            .map_or(self.places.len(), |next| next.1 as usize);
        &self.places[self.vocabulary[term].1 as usize..end]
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
        let figures = word.contains(|c: char| c.is_ascii_digit());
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
        if inside {
            for (term, (other, _)) in self.vocabulary.iter().enumerate() {
                match other.find(word) {
                    Some(0) => out.push((
                        term,
                        if other.len() == word.len() {
                            EXACT
                        } else {
                            BEGINS
                        },
                    )),
                    Some(_) => out.push((term, INSIDE)),
                    None => {}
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
        if !out.is_empty() || !inside {
            return out;
        }
        let typed: Vec<char> = word.chars().collect();
        let most = if letters < 7 { 1 } else { 2 };
        let mut fewest = most;
        for (term, (other, _)) in self.vocabulary.iter().enumerate() {
            // Letters may be missing, but hardly the first one and a whole syllable.
            if other.len() + most < word.len() || (!open && other.len() > word.len() + 2 * most) {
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

    fn rank(&self, asked: &[Asked]) -> Vec<Hit> {
        if asked.is_empty() || asked.iter().any(|a| a.words.is_empty()) {
            return Vec::new();
        }
        let mut total = vec![0.0_f32; self.documents];
        let mut answered = vec![0_usize; self.documents];
        let mut best = vec![0.0_f32; self.documents];
        let mut previous: Vec<Place> = Vec::new();
        for (at, word) in asked.iter().enumerate() {
            best.fill(0.0);
            let mut here: Vec<Place> = Vec::new();
            for &(term, quality) in &word.words {
                let places = self.places_of(term);
                #[expect(
                    clippy::cast_precision_loss,
                    reason = "a rough measure of how rare a word is"
                )]
                let rare = (1.0 + self.documents as f32 / places.len() as f32).ln();
                for place in places {
                    let mut score = self.weights[place.field as usize] * quality * rare;
                    if at > 0
                        && place.position > 0
                        && previous
                            .binary_search(&Place {
                                position: place.position - 1,
                                ..*place
                            })
                            .is_ok()
                    {
                        score += score * TOGETHER;
                    }
                    let best = &mut best[place.document as usize];
                    *best = best.max(score);
                }
                here.extend_from_slice(places);
            }
            here.sort_unstable();
            previous = here;
            for ((total, answered), &best) in total.iter_mut().zip(&mut answered).zip(&best) {
                if best > 0.0 && *answered == at {
                    *answered += 1;
                    *total += best;
                }
            }
        }
        let mut hits: Vec<Hit> = answered
            .iter()
            .enumerate()
            .filter(|(_, n)| **n == asked.len())
            .map(|(document, _)| Hit {
                document,
                score: total[document],
            })
            .collect();
        hits.sort_by(|a, b| b.score.total_cmp(&a.score));
        hits
    }
}
