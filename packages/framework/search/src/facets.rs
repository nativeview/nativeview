//! Filters in groups („colour“, „size“), with the number of documents behind every value.

use crate::DocumentSet;

/// Which documents have which value, for every group of filters.
#[derive(Clone, Debug, Default)]
pub struct Facets {
    documents: usize,
    live: DocumentSet,
    groups: Vec<Vec<DocumentSet>>,
}

#[derive(Debug)]
pub struct FacetsBuilder(Facets);

impl FacetsBuilder {
    /// A group with `values` values; `of` names those of a document, none or several.
    #[must_use]
    pub fn group<V: IntoIterator<Item = usize>>(
        mut self,
        values: usize,
        of: impl Fn(usize) -> V,
    ) -> Self {
        let mut sets = vec![DocumentSet::none(self.0.documents); values];
        for document in 0..self.0.documents {
            for value in of(document) {
                if let Some(set) = sets.get_mut(value) {
                    set.insert(document);
                }
            }
        }
        self.0.groups.push(sets);
        self
    }

    #[must_use]
    pub fn build(self) -> Facets {
        self.0
    }
}

/// The chosen values. Within a group a document needs one of them, and it has to pass every group in which
/// something is chosen.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    /// Group and value, in order.
    chosen: Vec<(usize, usize)>,
}

impl Selection {
    /// Chooses a value, or takes it back.
    pub fn toggle(&mut self, group: usize, value: usize) {
        match self.chosen.binary_search(&(group, value)) {
            Ok(at) => {
                self.chosen.remove(at);
            }
            Err(at) => self.chosen.insert(at, (group, value)),
        }
    }

    #[must_use]
    pub fn contains(&self, group: usize, value: usize) -> bool {
        self.chosen.binary_search(&(group, value)).is_ok()
    }

    /// Takes back everything chosen in `group`.
    pub fn clear(&mut self, group: usize) {
        self.chosen.retain(|chosen| chosen.0 != group);
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.chosen.is_empty()
    }

    /// Every chosen value with its group, ordered.
    pub fn iter(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        self.chosen.iter().copied()
    }
}

impl FromIterator<(usize, usize)> for Selection {
    fn from_iter<T: IntoIterator<Item = (usize, usize)>>(chosen: T) -> Self {
        let mut chosen: Vec<_> = chosen.into_iter().collect();
        chosen.sort_unstable();
        chosen.dedup();
        Self { chosen }
    }
}

/// What a selection leaves.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Counts {
    pub matching: DocumentSet,
    groups: Vec<Vec<usize>>,
}

impl Counts {
    /// For every value of `group` how many documents it stands for: those that pass all other groups. So a second
    /// value of the same group shows what choosing it would add.
    #[must_use]
    pub fn of(&self, group: usize) -> &[usize] {
        self.groups.get(group).map_or(&[], Vec::as_slice)
    }
}

impl Facets {
    #[must_use]
    pub fn builder(documents: usize) -> FacetsBuilder {
        FacetsBuilder(Self {
            documents,
            live: DocumentSet::all(documents),
            groups: Vec::new(),
        })
    }

    /// Replaces all facet memberships for one live document, one slice per group.
    /// Missing documents, wrong group counts or invalid values leave the facets unchanged.
    pub fn replace(&mut self, document: usize, values: &[&[usize]]) -> bool {
        if !self.live.contains(document)
            || values.len() != self.groups.len()
            || self
                .groups
                .iter()
                .zip(values)
                .any(|(group, ids)| ids.iter().any(|&id| id >= group.len()))
        {
            return false;
        }
        self.clear_memberships(document);
        for (group, ids) in self.groups.iter_mut().zip(values) {
            for &id in *ids {
                group[id].insert(document);
            }
        }
        true
    }

    /// Removes a document even from unfiltered counts. Returns whether it was live.
    pub fn remove(&mut self, document: usize) -> bool {
        if !self.live.remove(document) {
            return false;
        }
        self.clear_memberships(document);
        true
    }

    fn clear_memberships(&mut self, document: usize) {
        for set in self.groups.iter_mut().flatten() {
            set.remove(document);
        }
    }

    /// The documents of `among` that pass `selection`, and the counts. Chosen values that do not exist are ignored.
    #[must_use]
    pub fn count(&self, among: &DocumentSet, selection: &Selection) -> Counts {
        let passing: Vec<Option<DocumentSet>> = self
            .groups
            .iter()
            .enumerate()
            .map(|(group, values)| {
                let mut chosen = selection
                    .iter()
                    .filter(|c| c.0 == group)
                    .filter_map(|c| values.get(c.1))
                    .peekable();
                chosen.peek()?;
                let mut any = DocumentSet::none(self.documents);
                chosen.for_each(|set| any.add_all(set));
                Some(any)
            })
            .collect();
        let without = |left_out: Option<usize>| {
            passing
                .iter()
                .enumerate()
                .filter(|(group, _)| Some(*group) != left_out)
                .filter_map(|(_, set)| set.as_ref())
                .fold(among.and(&self.live), |all, set| all.and(set))
        };
        let matching = without(None);
        let groups = self
            .groups
            .iter()
            .enumerate()
            .map(|(group, values)| {
                let others = passing[group].is_some().then(|| without(Some(group)));
                let base = others.as_ref().unwrap_or(&matching);
                values.iter().map(|set| base.common(set)).collect()
            })
            .collect();
        Counts { matching, groups }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ten documents: parity, and the remainders by 3 and 4 as one group of several values.
    fn facets() -> Facets {
        Facets::builder(10)
            .group(2, |d| [d % 2])
            .group(7, |d| [d % 3, 3 + d % 4])
            .build()
    }

    #[test]
    fn nothing_chosen_leaves_everything() {
        let counts = facets().count(&DocumentSet::all(10), &Selection::default());
        assert_eq!((counts.matching.len(), counts.of(0)), (10, &[5, 5][..]));
        assert_eq!(counts.of(1), [4, 3, 3, 3, 3, 2, 2]);
    }

    #[test]
    fn a_selection_is_kept_in_order_and_taken_back() {
        let mut selection: Selection = [(1, 2), (0, 1), (1, 2)].into_iter().collect();
        assert_eq!(selection.iter().collect::<Vec<_>>(), [(0, 1), (1, 2)]);
        selection.toggle(1, 0);
        assert!(selection.contains(1, 0));
        selection.toggle(1, 0);
        selection.clear(1);
        assert_eq!(selection.iter().collect::<Vec<_>>(), [(0, 1)]);
        selection.toggle(0, 1);
        assert!(selection.is_empty());
    }

    #[test]
    fn every_selection_counts_what_going_through_all_documents_counts() {
        let facets = facets();
        let among: DocumentSet = [0, 1, 2, 3, 5, 6, 8, 9].into_iter().collect();
        let has = |document: usize, group: usize, value: usize| {
            if group == 0 {
                document % 2 == value
            } else {
                document % 3 == value || 3 + document % 4 == value
            }
        };
        let values = [
            (0, 0),
            (0, 1),
            (1, 0),
            (1, 1),
            (1, 2),
            (1, 3),
            (1, 4),
            (1, 5),
            (1, 6),
        ];
        for mask in 0..1_u32 << values.len() {
            let selection: Selection = values
                .iter()
                .enumerate()
                .filter(|(at, _)| mask >> at & 1 == 1)
                .map(|(_, v)| *v)
                .collect();
            let passes = |document: usize, group: usize| {
                let mut chosen = selection.iter().filter(|c| c.0 == group).peekable();
                chosen.peek().is_none() || chosen.any(|(g, v)| has(document, g, v))
            };
            let counts = facets.count(&among, &selection);
            assert_eq!(
                counts.matching.iter().collect::<Vec<_>>(),
                among
                    .iter()
                    .filter(|&d| passes(d, 0) && passes(d, 1))
                    .collect::<Vec<_>>()
            );
            for (group, value) in values {
                assert_eq!(
                    counts.of(group)[value],
                    among
                        .iter()
                        .filter(|&d| passes(d, 1 - group) && has(d, group, value))
                        .count(),
                    "{mask:b} {group} {value}"
                );
            }
        }
    }

    #[test]
    fn a_value_that_does_not_exist_changes_nothing() {
        let selection: Selection = [(0, 9), (7, 0)].into_iter().collect();
        assert_eq!(
            facets()
                .count(&DocumentSet::all(10), &selection)
                .matching
                .len(),
            10
        );
        assert_eq!(
            Facets::builder(0)
                .group(1, |_| [0])
                .build()
                .count(&DocumentSet::none(0), &Selection::default())
                .of(0),
            [0]
        );
    }
}
