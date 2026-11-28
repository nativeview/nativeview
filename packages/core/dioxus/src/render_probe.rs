//! Per-component render counters for re-render regression tests.
//!
//! Components call [`record_render`] with their name at the top of their body. Nothing is counted
//! unless a [`RenderProbe`] is live on the rendering thread, so production renders pay one
//! thread-local flag check.
//!
//! ```ignore
//! let probe = RenderProbe::start();
//! harness.type_text("composer", "hi");
//! assert_eq!(probe.take().get("Sidebar"), None); // the sidebar never re-rendered
//! ```

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

thread_local! {
    static PROBE_ACTIVE: Cell<bool> = const { Cell::new(false) };
    static COUNTS: RefCell<Option<BTreeMap<&'static str, u32>>> = const { RefCell::new(None) };
}

/// Returns `true` when a [`RenderProbe`] is active on the current thread.
#[inline]
pub fn is_probe_active() -> bool {
    PROBE_ACTIVE.with(Cell::get)
}

/// Counts one render of component `name` while a [`RenderProbe`] is live on this thread.
///
/// Fast-path checks a single thread-local `Cell<bool>` so inactive production frames never borrow
/// or touch the component `BTreeMap`.
#[inline]
pub fn record_render(name: &'static str) {
    if !PROBE_ACTIVE.with(Cell::get) {
        return;
    }
    COUNTS.with(|counts| {
        if let Some(counts) = counts.borrow_mut().as_mut() {
            *counts.entry(name).or_default() += 1;
        }
    });
}

/// Copies the top `max_entries` hottest component render counts on the current thread into `out`
/// (reusing caller capacity) without clearing the active [`RenderProbe`]. Returns `0` when
/// inactive.
pub fn snapshot_top_renders_into(max_entries: usize, out: &mut Vec<(&'static str, u32)>) -> usize {
    out.clear();
    if max_entries == 0 || !PROBE_ACTIVE.with(Cell::get) {
        return 0;
    }
    COUNTS.with(|counts| {
        let guard = counts.borrow();
        let Some(map) = guard.as_ref() else {
            return;
        };
        for (&name, &count) in map {
            if count > 0 {
                out.push((name, count));
            }
        }
    });
    out.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    out.truncate(max_entries);
    out.len()
}

/// Records renders on the current thread from [`Self::start`] until dropped.
#[must_use = "renders are only counted while the probe is alive"]
pub struct RenderProbe(());

impl RenderProbe {
    /// Starts counting (from zero) on the current thread.
    pub fn start() -> Self {
        COUNTS.with(|counts| *counts.borrow_mut() = Some(BTreeMap::new()));
        PROBE_ACTIVE.with(|active| active.set(true));
        Self(())
    }

    /// Renders per component since the start or the previous `take`, then restarts from zero.
    pub fn take(&self) -> BTreeMap<&'static str, u32> {
        COUNTS.with(|counts| counts.borrow_mut().replace(BTreeMap::new()).unwrap_or_default())
    }
}

impl Drop for RenderProbe {
    fn drop(&mut self) {
        PROBE_ACTIVE.with(|active| active.set(false));
        COUNTS.with(|counts| *counts.borrow_mut() = None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_fast_path_toggles_and_snapshots_top_components() {
        assert!(!is_probe_active());
        record_render("IgnoredWhenOff");
        let mut top = Vec::new();
        assert_eq!(snapshot_top_renders_into(5, &mut top), 0);

        {
            let probe = RenderProbe::start();
            assert!(is_probe_active());
            record_render("Card");
            record_render("Button");
            record_render("Card");
            record_render("Card");
            record_render("Toolbar");
            assert_eq!(snapshot_top_renders_into(2, &mut top), 2);
            assert_eq!(top, vec![("Card", 3), ("Button", 1)]);
            let counts = probe.take();
            assert_eq!(counts.get("Card"), Some(&3));
            assert_eq!(counts.get("Toolbar"), Some(&1));
        }
        assert!(!is_probe_active());
    }
}
