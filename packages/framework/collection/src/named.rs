//! Things that people know by name: [`Named`].

use std::cell::OnceCell;
use std::collections::HashMap;

use nativeview_search::{Index, fold};

/// The options of a choice, or the records of another table, to be found by what they are called.
///
/// ```rust
/// use nativeview_collection::Named;
///
/// let people = Named::new([(1, "Ann Bell".to_owned()), (2, "Bob".to_owned()), (3, "bob".to_owned())]);
/// assert_eq!(people.find("bob"), Some(&3));
/// assert_eq!(people.find("BOB"), Some(&2));
/// assert_eq!(people.search("be", 10), [(&1, "Ann Bell")]);
/// assert_eq!(people.search("", 2).len(), 2);
/// ```
#[derive(Debug)]
pub struct Named<T> {
    things: Vec<(T, String)>,
    /// Where the things with a name are, without regard to case and accents.
    places: HashMap<String, Vec<usize>>,
    /// Made for the first search. Most are only asked what something is called.
    index: OnceCell<Index>,
}

impl<T> Named<T> {
    /// Remembers what things are called. Where names are the same, the first one counts.
    pub fn new(things: impl IntoIterator<Item = (T, String)>) -> Self {
        let things: Vec<(T, String)> = things.into_iter().collect();
        let mut places: HashMap<String, Vec<usize>> = HashMap::with_capacity(things.len());
        for (at, (_, name)) in things.iter().enumerate() {
            places.entry(fold(name)).or_default().push(at);
        }
        Self { things, places, index: OnceCell::new() }
    }

    /// What has this name, or else one that differs only in case and accents.
    #[must_use]
    pub fn find(&self, name: &str) -> Option<&T> {
        let places = self.places.get(&fold(name))?;
        let exact = places.iter().find(|at| self.things[**at].1 == name);
        exact.or(places.first()).map(|at| &self.things[*at].0)
    }

    /// Up to `limit` things whose names have the words that people typed so far, the best first. Without any, the first
    /// ones there are.
    #[must_use]
    pub fn search(&self, text: &str, limit: usize) -> Vec<(&T, &str)> {
        let thing = |at: usize| (&self.things[at].0, self.things[at].1.as_str());
        if text.trim().is_empty() {
            return (0..self.things.len()).take(limit).map(thing).collect();
        }
        let index = self.index.get_or_init(|| {
            let mut index = Index::builder(&[1.0]);
            for (_, name) in &self.things {
                index.add(&[name]);
            }
            index.build()
        });
        index.search(text).hits.iter().take(limit).map(|hit| thing(hit.document)).collect()
    }
}
