//! Edits keep document IDs stable and posting lists ordered.
use super::{HashMap, Index, IntentMap, Postings, canonicalize, collect_fields};

impl Index {
    /// Replace all fields of a live document and discard its previous intent entries.
    /// Returns false without changing the index for a missing ID or too many fields.
    /// Use `replace_intents` to supply a new set of intent mappings.
    pub fn replace(&mut self, document: usize, fields: &[&str]) -> bool {
        if fields.len() > self.weights.len() || self.documents.binary_search(&document).is_err() {
            return false;
        }
        let mut terms = HashMap::new();
        collect_fields(document, fields, &mut terms);
        self.retract(document);
        let old_len = self.vocabulary.len();
        for (term, places) in canonicalize(terms, &self.aliases) {
            if let Ok(pos) =
                self.vocabulary[..old_len].binary_search_by(|(word, _)| word.cmp(&term))
            {
                let postings = &mut self.vocabulary[pos].1;
                let start = postings.places.partition_point(|p| p.document < document);
                postings.places.splice(start..start, places);
                postings.frequency += 1;
            } else {
                self.vocabulary.push((term, Postings::new(places)));
            }
        }
        if old_len != self.vocabulary.len() {
            self.vocabulary.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        }
        true
    }

    /// Remove a document and its intents. IDs of other documents never change.
    /// Returns false for an unknown or previously removed document.
    pub fn remove(&mut self, document: usize) -> bool {
        let Ok(pos) = self.documents.binary_search(&document) else {
            return false;
        };
        self.retract(document);
        self.documents.remove(pos);
        true
    }

    /// Replace all attached intent maps. Entries for missing documents are discarded.
    pub fn replace_intents(&mut self, mut intents: IntentMap) {
        intents
            .entries
            .retain(|entry| self.documents.binary_search(&entry.target).is_ok());
        self.intents.clear();
        if !intents.is_empty() {
            self.intents.push(intents);
        }
    }

    fn retract(&mut self, document: usize) {
        self.vocabulary.retain_mut(|(_, postings)| {
            let places = &mut postings.places;
            let start = places.partition_point(|p| p.document < document);
            let count = places[start..].partition_point(|p| p.document == document);
            if count > 0 {
                places.drain(start..start + count);
                postings.frequency -= 1;
            }
            !places.is_empty()
        });
        self.intents.retain_mut(|map| {
            if let Ok(at) = map.entries.binary_search_by_key(&document, |e| e.target) {
                map.entries.remove(at);
            }
            !map.is_empty()
        });
    }
}
