//! Weighted lexical and intent matches share one score per live document.
use super::{Asked, BEGINS, EXACT, Hit, Index, Place, TOGETHER};

impl Index {
    fn rarity(&self, term: usize) -> f64 {
        (self.len() as f64 / self.vocabulary[term].1.frequency as f64).ln_1p()
    }

    fn slot(&self, document: usize) -> Option<usize> {
        if self.documents.get(document) == Some(&document) {
            Some(document)
        } else {
            self.documents.binary_search(&document).ok()
        }
    }

    pub(super) fn rank(&self, asked: &[Asked], query: &str) -> Vec<Hit> {
        let lexical = !asked.is_empty() && asked.iter().all(|word| !word.words.is_empty());
        if asked.is_empty() || (!lexical && self.intents.is_empty()) {
            return Vec::new();
        }
        let mut scores = vec![0.0_f64; self.len()];
        let reference = if lexical {
            self.score_words(asked, &mut scores)
        } else {
            (self.len() as f64).ln_1p().max(1.0)
        };
        if !self.intents.is_empty() {
            let primary = self
                .weights
                .iter()
                .copied()
                .filter(|w| *w > 0.0)
                .reduce(f32::max)
                .unwrap_or(1.0);
            for intents in &self.intents {
                let scale =
                    f64::from(primary) * f64::from(intents.scoring().index_scale) * reference;
                if scale > 0.0 {
                    for matched in intents.query(query) {
                        if let Some(slot) = self.slot(matched.target) {
                            scores[slot] = scores[slot].max(f64::from(matched.score) * scale);
                        }
                    }
                }
            }
        }
        // Narrow only after ordering. Distinct scores can clamp or round to
        // the same public f32 at either extreme of the field-weight range.
        let mut ranked: Vec<_> = self
            .documents
            .iter()
            .copied()
            .zip(scores)
            .filter(|&(_, score)| score > 0.0)
            .collect();
        ranked.sort_unstable_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        ranked
            .into_iter()
            .map(|(document, score)| Hit {
                document,
                score: score.clamp(f64::from(f32::from_bits(1)), f64::from(f32::MAX)) as f32,
            })
            .collect()
    }

    fn score_words(&self, asked: &[Asked], scores: &mut [f64]) -> f64 {
        let mut best = vec![0.0_f64; self.len()];
        let mut previous: Vec<Place> = Vec::new();
        let mut here = Vec::new();
        let mut reference = f64::INFINITY;
        let mut strongest_fuzzy = 0.0_f64;
        for (at, word) in asked.iter().enumerate() {
            best.fill(0.0);
            here.clear();
            // A rare completion cannot outscore the exact term in an equally weighted field.
            let exact = word
                .words
                .iter()
                .find(|pair| pair.1 == EXACT)
                .map_or(f64::INFINITY, |&(term, _)| self.rarity(term));
            for &(term, quality) in &word.words {
                let rarity = self.rarity(term).min(exact);
                if quality >= BEGINS {
                    reference = reference.min(rarity);
                } else {
                    strongest_fuzzy = strongest_fuzzy.max(rarity);
                }
                let places = &self.vocabulary[term].1.places;
                for place in places {
                    let Some(slot) = self.slot(place.document) else {
                        continue;
                    };
                    let mut score =
                        f64::from(self.weights[place.field]) * f64::from(quality) * rarity;
                    if at > 0
                        && place.position > 0
                        && previous
                            .binary_search(&Place {
                                position: place.position - 1,
                                ..*place
                            })
                            .is_ok()
                    {
                        score *= 1.0 + f64::from(TOGETHER);
                    }
                    best[slot] = best[slot].max(score);
                }
                if at + 1 < asked.len() {
                    here.extend_from_slice(places);
                }
            }
            if word.words.len() > 1 {
                here.sort_unstable();
            }
            std::mem::swap(&mut previous, &mut here);
            for (score, &current) in scores.iter_mut().zip(&best) {
                if current == 0.0 || (at > 0 && *score == 0.0) {
                    *score = 0.0;
                } else {
                    *score += current;
                }
            }
        }
        if reference.is_finite() {
            reference
        } else {
            strongest_fuzzy
        }
    }
}
