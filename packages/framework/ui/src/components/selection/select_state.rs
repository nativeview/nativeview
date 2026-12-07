//! Pure headless [`SelectState`] for the APG select-only combobox: it owns ONLY the transient
//! popup state (open flag, highlighted index, typeahead buffer). Options and the committed value
//! stay props passed into every call, so the displayed value always comes from the parent.

use crate::components::listbox::{
    first_enabled_index, last_enabled_index, step_enabled_index, ListOption,
};
use crate::typeahead::TypeaheadBuffer;

/// Options `PageUp` / `PageDown` jump over (APG: "10 options or to the first/last").
pub const SELECT_PAGE_STEP: usize = 10;

/// Outcome of a [`SelectState`] transition (`Copy`, no payload allocation).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectAction {
    /// The key was not consumed.
    None,
    /// The listbox popup opened.
    Opened,
    /// The listbox popup closed.
    Closed,
    /// The highlight moved or was refreshed while open.
    Highlighted,
    /// Commit the option at this index (the popup is closed); the parent decides whether the
    /// value actually changes.
    Commit(usize),
}

impl SelectAction {
    /// Whether the key press was consumed (callers stop its propagation).
    #[inline]
    pub fn consumed(self) -> bool {
        self != Self::None
    }
}

/// Index of the enabled option whose value is `value`.
#[inline]
pub fn enabled_index_of(options: &[ListOption], value: Option<&str>) -> Option<usize> {
    let v = value?;
    options.iter().position(|o| !o.disabled && o.value == v)
}

/// Transient select popup state (`role="combobox"` + `aria-activedescendant` + typeahead).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SelectState {
    open: bool,
    highlighted: Option<usize>,
    typeahead: TypeaheadBuffer,
}

impl SelectState {
    /// Creates a closed transient select state.
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns `true` while the listbox popup is open.
    #[inline]
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Highlighted enabled option index while open.
    #[inline]
    pub fn highlighted(&self, options: &[ListOption]) -> Option<usize> {
        let idx = self.highlighted.filter(|_| self.open)?;
        options.get(idx).filter(|o| !o.disabled).map(|_| idx)
    }

    /// Opens highlighting `selected` (or the first enabled option).
    pub fn open(&mut self, options: &[ListOption], selected: Option<usize>) -> SelectAction {
        if self.open {
            return SelectAction::None;
        }
        self.open = true;
        self.highlighted = selected
            .filter(|&i| options.get(i).is_some_and(|o| !o.disabled))
            .or_else(|| first_enabled_index(options.len(), |i| options[i].disabled));
        SelectAction::Opened
    }

    /// Closes the listbox popup and clears any buffered typeahead query.
    pub fn close(&mut self) -> SelectAction {
        if !self.open {
            return SelectAction::None;
        }
        self.open = false;
        self.typeahead.clear();
        SelectAction::Closed
    }

    /// Toggles the listbox popup open or closed.
    pub fn toggle(&mut self, options: &[ListOption], selected: Option<usize>) -> SelectAction {
        if self.open {
            self.close()
        } else {
            self.open(options, selected)
        }
    }

    /// Pointer hover over an option moves the highlight (disabled options are ignored).
    pub fn hover(&mut self, options: &[ListOption], idx: usize) -> SelectAction {
        if !self.open || options.get(idx).is_none_or(|o| o.disabled) || self.highlighted == Some(idx) {
            return SelectAction::None;
        }
        self.highlighted = Some(idx);
        SelectAction::Highlighted
    }

    /// Commits the enabled option at `idx` (pointer press) and closes.
    pub fn commit(&mut self, options: &[ListOption], idx: usize) -> SelectAction {
        if options.get(idx).is_none_or(|o| o.disabled) {
            return SelectAction::None;
        }
        self.open = false;
        self.highlighted = Some(idx);
        self.typeahead.clear();
        SelectAction::Commit(idx)
    }

    fn commit_highlighted(&mut self, options: &[ListOption]) -> SelectAction {
        match self.highlighted(options) {
            Some(idx) => self.commit(options, idx),
            None => self.close(),
        }
    }

    fn highlight(&mut self, idx: Option<usize>) -> SelectAction {
        if idx.is_some() {
            self.highlighted = idx;
        }
        SelectAction::Highlighted
    }

    fn page(&self, options: &[ListOption], forward: bool) -> Option<usize> {
        let mut cur = self.highlighted;
        for _ in 0..SELECT_PAGE_STEP {
            match step_enabled_index(options.len(), cur, forward, false, |i| options[i].disabled) {
                Some(next) => cur = Some(next),
                None => break,
            }
        }
        cur
    }

    fn typeahead_match(&self, options: &[ListOption], from: Option<usize>) -> Option<usize> {
        self.typeahead
            .match_option(options, from, |o| o.label.as_str(), |o| o.disabled)
    }

    /// APG select-only combobox keyboard map. `selected` is the committed (prop) value's index.
    pub fn handle_key(
        &mut self,
        options: &[ListOption],
        selected: Option<usize>,
        key: &str,
        alt: bool,
        now_ms: u64,
    ) -> SelectAction {
        let first = || first_enabled_index(options.len(), |i| options[i].disabled);
        let last = || last_enabled_index(options.len(), |i| options[i].disabled);
        if !self.open {
            return match key {
                "Enter" | " " | "Space" | "ArrowDown" | "ArrowUp" => self.open(options, selected),
                "Home" | "End" => {
                    self.open = true;
                    self.highlighted = if key == "Home" { first() } else { last() };
                    SelectAction::Opened
                }
                _ if !alt && self.typeahead.push_key(key, now_ms) => {
                    // Closed typeahead commits like a native `<select>` without opening.
                    match self.typeahead_match(options, selected) {
                        Some(idx) => SelectAction::Commit(idx),
                        None => SelectAction::Highlighted,
                    }
                }
                _ => SelectAction::None,
            };
        }
        let step = |s: &Self, forward: bool| {
            step_enabled_index(options.len(), s.highlighted, forward, false, |i| options[i].disabled)
        };
        match key {
            "Escape" | "Esc" => self.close(),
            // APG: Alt+ArrowUp selects the focused option and closes.
            "ArrowUp" if alt => self.commit_highlighted(options),
            "ArrowDown" => {
                let next = step(self, true);
                self.highlight(next)
            }
            "ArrowUp" => {
                let next = step(self, false);
                self.highlight(next)
            }
            "Home" => self.highlight(first()),
            "End" => self.highlight(last()),
            "PageDown" => {
                let next = self.page(options, true);
                self.highlight(next)
            }
            "PageUp" => {
                let next = self.page(options, false);
                self.highlight(next)
            }
            // APG: Tab commits the highlighted option, then focus moves on.
            "Enter" | "Tab" => self.commit_highlighted(options),
            " " | "Space" if self.typeahead.is_empty() || self.typeahead_expired(now_ms) => {
                self.commit_highlighted(options)
            }
            _ if !alt && self.typeahead.push_key(key, now_ms) => {
                let next = self.typeahead_match(options, self.highlighted);
                self.highlight(next)
            }
            _ => SelectAction::None,
        }
    }

    fn typeahead_expired(&mut self, now_ms: u64) -> bool {
        self.typeahead.expire_if_stale(now_ms);
        self.typeahead.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts() -> Vec<ListOption> {
        vec![
            ListOption::new("alpha", "Alpha"),
            ListOption::new("ubung", "Übung"),
            ListOption::new("disabled", "Disabled").disabled(true),
            ListOption::new("rust", "Rust"),
            ListOption::new("ruby", "Ruby"),
            ListOption::new("rr", "RR Crossing"),
            ListOption::new("ny", "New York"),
        ]
    }

    #[test]
    fn closed_typeahead_commits_and_open_navigation_skips_disabled_without_wrapping() {
        let o = opts();
        let mut s = SelectState::new();
        assert_eq!(s.handle_key(&o, Some(0), "ü", false, 100), SelectAction::Commit(1));
        assert!(!s.is_open());

        assert_eq!(s.handle_key(&o, Some(1), "ArrowDown", false, 200), SelectAction::Opened);
        assert_eq!(s.highlighted(&o), Some(1));
        assert_eq!(s.handle_key(&o, Some(1), "ArrowDown", false, 220), SelectAction::Highlighted);
        assert_eq!(s.highlighted(&o), Some(3), "disabled option skipped");
        let _ = s.handle_key(&o, Some(1), "End", false, 240);
        assert_eq!(s.highlighted(&o), Some(6));
        let _ = s.handle_key(&o, Some(1), "ArrowDown", false, 260);
        assert_eq!(s.highlighted(&o), Some(6), "APG: no wrap at the last option");
        let _ = s.handle_key(&o, Some(1), "PageUp", false, 280);
        assert_eq!(s.highlighted(&o), Some(0));
        let _ = s.handle_key(&o, Some(1), "PageDown", false, 300);
        assert_eq!(s.highlighted(&o), Some(6));
    }

    #[test]
    fn multi_char_typeahead_space_continuation_and_commit_keys() {
        let o = opts();
        let mut s = SelectState::new();
        let _ = s.open(&o, Some(0));
        let _ = s.handle_key(&o, Some(0), "r", false, 1000);
        assert_eq!(s.highlighted(&o), Some(3));
        let _ = s.handle_key(&o, Some(0), "r", false, 1050);
        assert_eq!(s.highlighted(&o), Some(5), "\"rr\" prefers RR Crossing over cycling");
        assert_eq!(s.handle_key(&o, Some(0), "Enter", false, 1100), SelectAction::Commit(5));

        let _ = s.handle_key(&o, Some(5), " ", false, 2000);
        assert!(s.is_open());
        for (i, k) in ["n", "e", "w", " ", "y"].iter().enumerate() {
            let _ = s.handle_key(&o, Some(5), k, false, 2100 + i as u64 * 40);
        }
        assert!(s.is_open(), "space inside a typeahead run continues the query");
        assert_eq!(s.highlighted(&o), Some(6));
        assert_eq!(s.handle_key(&o, Some(5), "ArrowUp", true, 2400), SelectAction::Commit(6));

        let _ = s.open(&o, Some(6));
        assert_eq!(s.handle_key(&o, Some(6), " ", false, 9000), SelectAction::Commit(6));
        let _ = s.open(&o, Some(6));
        assert_eq!(s.handle_key(&o, Some(6), "Escape", false, 9100), SelectAction::Closed);
        assert_eq!(s.handle_key(&o, Some(6), "Escape", false, 9200), SelectAction::None);
    }

    #[test]
    fn hover_and_pointer_commit_ignore_disabled_options() {
        let o = opts();
        let mut s = SelectState::new();
        assert_eq!(s.hover(&o, 3), SelectAction::None, "closed popup ignores hover");
        let _ = s.open(&o, None);
        assert_eq!(s.highlighted(&o), Some(0));
        assert_eq!(s.hover(&o, 2), SelectAction::None);
        assert_eq!(s.hover(&o, 4), SelectAction::Highlighted);
        assert_eq!(s.commit(&o, 2), SelectAction::None);
        assert_eq!(s.commit(&o, 4), SelectAction::Commit(4));
        assert!(!s.is_open());
        assert_eq!(enabled_index_of(&o, Some("disabled")), None);
        assert_eq!(enabled_index_of(&o, Some("ruby")), Some(4));
    }
}
