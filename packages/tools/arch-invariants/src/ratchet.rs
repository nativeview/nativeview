//! Shared checks on the shrink-only baseline tables of the guards: rows stay sorted and unique,
//! and a row whose debt is gone fails until it is deleted.

use std::fmt::Debug;

use crate::Violation;

/// One baseline table: where it lives, its constant and the invariant it belongs to.
#[derive(Clone, Copy, Debug)]
pub struct Baseline {
    pub file: &'static str,
    pub constant: &'static str,
    /// `[INV:…]` tag.
    pub invariant: &'static str,
}

impl Baseline {
    fn violation(&self, row: &impl Debug, reason: &str) -> Violation {
        let Self { file, constant, invariant } = self;
        Violation::new(*file, 0, format!("{row:?}"), format!("{constant} {reason} ({invariant})"))
    }

    /// Rows out of order or listed twice.
    pub fn unsorted_or_duplicate<K: Ord + Debug>(&self, rows: &[K]) -> Vec<Violation> {
        rows.windows(2)
            .filter_map(|pair| match pair[0].cmp(&pair[1]) {
                std::cmp::Ordering::Less => None,
                std::cmp::Ordering::Equal => Some(self.violation(&pair[1], "holds a duplicate row: delete it")),
                std::cmp::Ordering::Greater => Some(self.violation(&pair[1], &format!("must stay sorted: move this row before {:?}", pair[0]))),
            })
            .collect()
    }

    /// Rows for which `is_live` no longer holds.
    pub fn stale<K: Debug>(&self, rows: &[K], is_live: impl Fn(&K) -> bool) -> Vec<Violation> {
        rows.iter()
            .filter(|row| !is_live(row))
            .map(|row| self.violation(row, &format!("holds a stale row {row:?}: the debt is gone, delete it")))
            .collect()
    }

    /// [`Self::unsorted_or_duplicate`] and [`Self::stale`].
    pub fn check<K: Ord + Debug>(&self, rows: &[K], is_live: impl Fn(&K) -> bool) -> Vec<Violation> {
        let mut v = self.unsorted_or_duplicate(rows);
        v.extend(self.stale(rows, is_live));
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_must_be_sorted_unique_and_live() {
        let t = Baseline { file: "t.rs", constant: "T", invariant: "[INV:x]" };
        assert!(t.check(&["a", "b"], |_| true).is_empty());
        let reasons = |v: Vec<Violation>| v.into_iter().map(|v| v.reason).collect::<Vec<_>>().join("\n");
        assert!(reasons(t.check(&["b", "a"], |_| true)).contains("must stay sorted"));
        assert!(reasons(t.check(&["a", "a"], |_| true)).contains("duplicate row"));
        let stale = t.check(&["a", "b"], |r| *r == "a");
        assert_eq!(stale.len(), 1);
        assert_eq!((stale[0].path.as_str(), stale[0].snippet.as_str()), ("t.rs", "\"b\""));
        // Rows longer than a snippet are still told apart (the snippet truncates, the reason does not).
        let long = "x".repeat(200);
        let long_b = format!("{long}b");
        assert!(reasons(t.check(&[long.as_str(), long_b.as_str()], |r| !r.ends_with('b'))).contains(&long_b));
    }
}
