//! Scroll offsets of every history entry.

use std::cell::RefCell;
use std::fmt::Write as _;
use std::rc::Rc;

use nativeview_view::{ScrollMemory, ScrollPosition};

/// History entries whose offsets are kept.
const MAX_ENTRIES: usize = 100;

#[derive(Default)]
struct Inner {
    /// Newest last.
    entries: Vec<(u64, Vec<ScrollPosition>)>,
    shown: Option<(u64, ScrollMemory)>,
}

/// Remembers where each history entry was scrolled to when it was left.
#[derive(Clone, Default)]
pub(crate) struct ScrollHistory(Rc<RefCell<Inner>>);

impl ScrollHistory {
    /// Keeps the offsets of the entry shown until now. Runs before its view changes.
    pub(crate) fn leave(&self) {
        let mut inner = self.0.borrow_mut();
        let Some((entry, memory)) = inner.shown.take() else { return };
        inner.entries.retain(|(id, _)| *id != entry);
        inner.entries.push((entry, memory.capture()));
        if inner.entries.len() > MAX_ENTRIES {
            inner.entries.remove(0);
        }
    }

    pub(crate) fn enter(&self, entry: u64, memory: &ScrollMemory) {
        self.0.borrow_mut().shown = Some((entry, memory.clone()));
    }

    pub(crate) fn is_shown(&self, entry: u64) -> bool {
        self.0.borrow().shown.as_ref().is_some_and(|(id, _)| *id == entry)
    }

    /// The offsets `entry` was left with.
    pub(crate) fn of(&self, entry: u64) -> Option<Vec<ScrollPosition>> {
        self.0.borrow().entries.iter().find(|(id, _)| *id == entry).map(|(_, p)| p.clone())
    }

    /// Text form for `sessionStorage`: `entry:container,x,y;…` per line.
    #[cfg_attr(not(all(target_arch = "wasm32", feature = "web-dom")), allow(dead_code))]
    pub(crate) fn encode(&self) -> String {
        self.leave_a_copy();
        let mut out = String::new();
        for (entry, positions) in &self.0.borrow().entries {
            let _ = write!(out, "{entry}:");
            for p in positions.iter().filter(|p| p.x != 0.0 || p.y != 0.0) {
                let _ = write!(out, "{:x},{},{};", p.container, p.x, p.y);
            }
            out.push('\n');
        }
        out
    }

    /// Reads [`Self::encode`]'s form, leaving out what does not parse.
    #[cfg_attr(not(all(target_arch = "wasm32", feature = "web-dom")), allow(dead_code))]
    pub(crate) fn decode(&self, raw: &str) {
        fn position(raw: &str) -> Option<ScrollPosition> {
            let mut parts = raw.split(',');
            let container = u64::from_str_radix(parts.next()?, 16).ok()?;
            let x = parts.next()?.parse().ok().filter(|v: &f32| v.is_finite())?;
            let y = parts.next()?.parse().ok().filter(|v: &f32| v.is_finite())?;
            Some(ScrollPosition { container, x, y })
        }
        self.0.borrow_mut().entries = raw
            .lines()
            .filter_map(|line| {
                let (entry, positions) = line.split_once(':')?;
                Some((entry.parse().ok()?, positions.split(';').filter_map(position).collect()))
            })
            .collect();
    }

    /// Like [`Self::leave`], for an entry that stays shown.
    fn leave_a_copy(&self) {
        let shown = self.0.borrow().shown.clone();
        self.leave();
        self.0.borrow_mut().shown = shown;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offsets_survive_their_text_form() {
        let history = ScrollHistory::default();
        let offsets = vec![
            ScrollPosition { container: u64::MAX, x: 0.0, y: 1234.5 },
            ScrollPosition { container: 7, x: 3.25, y: 0.0 },
        ];
        history.0.borrow_mut().entries = vec![(1_766_000_000_123_004, offsets.clone()), (2, vec![])];
        let copy = ScrollHistory::default();
        copy.decode(&history.encode());
        assert_eq!(copy.of(1_766_000_000_123_004), Some(offsets));
        assert_eq!(copy.of(2), Some(vec![]));
        assert_eq!(copy.of(3), None);
        copy.decode("garbage\n5:zz,1,2;9,NaN,1;a,1,2;\n:");
        assert_eq!(copy.of(5), Some(vec![ScrollPosition { container: 10, x: 1.0, y: 2.0 }]));
    }

    #[test]
    fn only_the_newest_entries_are_kept() {
        let history = ScrollHistory::default();
        let memory = ScrollMemory::new();
        for entry in 0..=MAX_ENTRIES as u64 {
            history.enter(entry, &memory);
            assert!(history.is_shown(entry));
            history.leave();
        }
        assert_eq!(history.of(0), None);
        assert!(history.of(1).is_some() && history.of(MAX_ENTRIES as u64).is_some());
    }
}
