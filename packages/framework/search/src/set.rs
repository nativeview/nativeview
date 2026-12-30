//! Sets of documents by their numbers.

/// A set of documents, one bit for each.
#[derive(Clone, Debug, Default)]
pub struct DocumentSet {
    bits: Vec<u64>,
}

impl PartialEq for DocumentSet {
    fn eq(&self, other: &Self) -> bool {
        // Capacity and trailing empty blocks do not affect set membership.
        self.bits
            .iter()
            .rev()
            .skip_while(|&&word| word == 0)
            .eq(other.bits.iter().rev().skip_while(|&&word| word == 0))
    }
}

impl Eq for DocumentSet {}

impl DocumentSet {
    #[must_use]
    pub fn none(documents: usize) -> Self {
        Self {
            bits: vec![0; documents.div_ceil(64)],
        }
    }

    #[must_use]
    pub fn all(documents: usize) -> Self {
        let mut set = Self {
            bits: vec![u64::MAX; documents.div_ceil(64)],
        };
        if let (Some(last), rest @ 1..) = (set.bits.last_mut(), documents % 64) {
            *last = (1 << rest) - 1;
        }
        set
    }

    /// Adds a document; one the set has no room for makes it larger.
    pub fn insert(&mut self, document: usize) {
        let word = document / 64;
        if word >= self.bits.len() {
            self.bits.resize(word + 1, 0);
        }
        self.bits[word] |= 1 << (document % 64);
    }

    /// Removes a document and returns whether it was present.
    pub fn remove(&mut self, document: usize) -> bool {
        let Some(word) = self.bits.get_mut(document / 64) else {
            return false;
        };
        let mask = 1 << (document % 64);
        let present = *word & mask != 0;
        *word &= !mask;
        present
    }

    #[must_use]
    pub fn contains(&self, document: usize) -> bool {
        self.bits
            .get(document / 64)
            .is_some_and(|word| word >> (document % 64) & 1 == 1)
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.bits
            .iter()
            .map(|word| word.count_ones() as usize)
            .sum()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.bits.iter().all(|&word| word == 0)
    }

    /// The documents in both sets.
    #[must_use]
    pub fn and(&self, other: &Self) -> Self {
        Self {
            bits: self
                .bits
                .iter()
                .zip(&other.bits)
                .map(|(a, b)| a & b)
                .collect(),
        }
    }

    /// How many documents are in both sets.
    #[must_use]
    pub fn common(&self, other: &Self) -> usize {
        self.bits
            .iter()
            .zip(&other.bits)
            .map(|(a, b)| (a & b).count_ones() as usize)
            .sum()
    }

    pub(crate) fn add_all(&mut self, other: &Self) {
        if self.bits.len() < other.bits.len() {
            self.bits.resize(other.bits.len(), 0);
        }
        for (own, more) in self.bits.iter_mut().zip(&other.bits) {
            *own |= more;
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = usize> + '_ {
        self.bits.iter().enumerate().flat_map(|(at, &word)| {
            std::iter::successors(Some(word), |&rest| (rest != 0).then(|| rest & (rest - 1)))
                .take_while(|&rest| rest != 0)
                .map(move |rest| at * 64 + rest.trailing_zeros() as usize)
        })
    }
}

impl FromIterator<usize> for DocumentSet {
    fn from_iter<T: IntoIterator<Item = usize>>(documents: T) -> Self {
        let mut set = Self::default();
        documents
            .into_iter()
            .for_each(|document| set.insert(document));
        set
    }
}

#[cfg(test)]
mod tests {
    use super::DocumentSet;

    #[test]
    fn union_preserves_members_of_the_larger_set_in_either_order() {
        let small = DocumentSet::all(2);
        let large: DocumentSet = [63, 64, 130].into_iter().collect();
        let mut joined = small.clone();
        joined.add_all(&large);
        assert_eq!(joined.iter().collect::<Vec<_>>(), [0, 1, 63, 64, 130]);
        let mut reverse = large;
        reverse.add_all(&small);
        assert_eq!(joined, reverse);
    }

    #[test]
    fn a_set_has_what_was_put_in() {
        let set: DocumentSet = [3, 64, 200, 3].into_iter().collect();
        assert_eq!(set.iter().collect::<Vec<_>>(), [3, 64, 200]);
        assert_eq!(
            (
                set.len(),
                set.contains(64),
                set.contains(65),
                set.contains(9999)
            ),
            (3, true, false, false)
        );
        for n in [0, 1, 63, 64, 65, 128] {
            assert_eq!(
                DocumentSet::all(n).iter().collect::<Vec<_>>(),
                (0..n).collect::<Vec<_>>()
            );
            assert!(DocumentSet::none(n).is_empty());
        }
        let small = DocumentSet::all(10);
        assert_eq!(
            (
                set.and(&small).iter().collect::<Vec<_>>(),
                small.common(&set)
            ),
            (vec![3], 1)
        );
    }
}
