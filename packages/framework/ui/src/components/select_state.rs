//! Pure headless [`SelectState`] state machine for non-editable single-select comboboxes
//! supporting closed and open Unicode typeahead via [`crate::typeahead::TypeaheadBuffer`].

use crate::components::listbox::{
    first_enabled_index, last_enabled_index, step_enabled_index, ListOption,
};
use crate::typeahead::TypeaheadBuffer;

/// Outcome produced by [`SelectState::handle_key`] or [`SelectState::select_value`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelectAction {
    None,
    Opened,
    Closed,
    Highlighted(Option<String>),
    Selected(String),
}

/// Pure headless single-select state machine (`role="combobox"` + `aria-haspopup="listbox"` +
/// `aria-activedescendant` + closed/open Unicode typeahead).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectState {
    options: Vec<ListOption>,
    open: bool,
    selected: Option<String>,
    highlighted: Option<usize>,
    typeahead: TypeaheadBuffer,
}

impl SelectState {
    pub fn new(options: Vec<ListOption>, selected: Option<String>) -> Self {
        let highlighted = selected
            .as_deref()
            .and_then(|sel| options.iter().position(|o| !o.disabled && o.value == sel))
            .or_else(|| first_enabled_index(options.len(), |i| options[i].disabled));
        Self {
            options,
            open: false,
            selected,
            highlighted,
            typeahead: TypeaheadBuffer::new(),
        }
    }

    #[inline]
    pub fn options(&self) -> &[ListOption] {
        &self.options
    }

    #[inline]
    pub fn is_open(&self) -> bool {
        self.open
    }

    #[inline]
    pub fn selected(&self) -> Option<&str> {
        self.selected.as_deref()
    }

    pub fn selected_option(&self) -> Option<&ListOption> {
        let sel = self.selected.as_deref()?;
        self.options.iter().find(|o| o.value == sel)
    }

    pub fn highlighted_option(&self) -> Option<&ListOption> {
        let idx = self.highlighted?;
        self.options.get(idx).filter(|o| !o.disabled)
    }

    /// Returns the DOM/node ID for `aria-activedescendant` while open.
    pub fn active_option_id(&self, base_id: &str) -> Option<String> {
        if !self.open {
            return None;
        }
        self.highlighted_option()
            .map(|o| format!("{base_id}-option-{}", o.value))
    }

    pub fn set_options(&mut self, options: Vec<ListOption>) {
        self.options = options;
        if self.highlighted_option().is_none() {
            self.highlighted = self
                .selected_enabled_index()
                .or_else(|| first_enabled_index(self.options.len(), |i| self.options[i].disabled));
        }
    }

    pub fn set_selected(&mut self, selected: Option<String>) {
        self.selected = selected;
        if let Some(idx) = self.selected_enabled_index() {
            self.highlighted = Some(idx);
        }
    }

    fn selected_enabled_index(&self) -> Option<usize> {
        let sel = self.selected.as_deref()?;
        self.options
            .iter()
            .position(|o| !o.disabled && o.value == sel)
    }

    pub fn open(&mut self) -> SelectAction {
        if self.open {
            return SelectAction::None;
        }
        self.open = true;
        self.highlighted = self
            .selected_enabled_index()
            .or_else(|| first_enabled_index(self.options.len(), |i| self.options[i].disabled));
        SelectAction::Opened
    }

    pub fn close(&mut self) -> SelectAction {
        if !self.open {
            return SelectAction::None;
        }
        self.open = false;
        self.typeahead.clear();
        SelectAction::Closed
    }

    pub fn toggle(&mut self) -> SelectAction {
        if self.open {
            self.close()
        } else {
            self.open()
        }
    }

    pub fn select_value(&mut self, value: &str) -> SelectAction {
        let Some(idx) = self
            .options
            .iter()
            .position(|o| !o.disabled && o.value == value)
        else {
            return SelectAction::None;
        };
        let val = self.options[idx].value.clone();
        self.selected = Some(val.clone());
        self.highlighted = Some(idx);
        self.open = false;
        self.typeahead.clear();
        SelectAction::Selected(val)
    }

    pub fn handle_key(&mut self, key: &str, alt: bool, now_ms: u64) -> SelectAction {
        if !self.open {
            match key {
                "Enter" | " " | "Space" | "ArrowDown" | "ArrowUp" => self.open(),
                "Home" => {
                    self.open = true;
                    self.highlighted =
                        first_enabled_index(self.options.len(), |i| self.options[i].disabled);
                    SelectAction::Opened
                }
                "End" => {
                    self.open = true;
                    self.highlighted =
                        last_enabled_index(self.options.len(), |i| self.options[i].disabled);
                    SelectAction::Opened
                }
                _ if !alt && self.typeahead.push_key(key, now_ms) => {
                    let cur = self.selected_enabled_index();
                    if let Some(idx) = self.typeahead.match_option(
                        &self.options,
                        cur,
                        |o| o.label.as_str(),
                        |o| o.disabled,
                    ) {
                        let val = self.options[idx].value.clone();
                        self.selected = Some(val.clone());
                        self.highlighted = Some(idx);
                        SelectAction::Selected(val)
                    } else {
                        SelectAction::None
                    }
                }
                _ => SelectAction::None,
            }
        } else {
            match key {
                "Escape" | "Esc" => self.close(),
                "ArrowUp" if alt => self.close(),
                "ArrowDown" => {
                    self.highlighted = step_enabled_index(
                        self.options.len(),
                        self.highlighted,
                        true,
                        true,
                        |i| self.options[i].disabled,
                    );
                    SelectAction::Highlighted(self.highlighted_option().map(|o| o.value.clone()))
                }
                "ArrowUp" => {
                    self.highlighted = step_enabled_index(
                        self.options.len(),
                        self.highlighted,
                        false,
                        true,
                        |i| self.options[i].disabled,
                    );
                    SelectAction::Highlighted(self.highlighted_option().map(|o| o.value.clone()))
                }
                "Home" => {
                    self.highlighted =
                        first_enabled_index(self.options.len(), |i| self.options[i].disabled);
                    SelectAction::Highlighted(self.highlighted_option().map(|o| o.value.clone()))
                }
                "End" => {
                    self.highlighted =
                        last_enabled_index(self.options.len(), |i| self.options[i].disabled);
                    SelectAction::Highlighted(self.highlighted_option().map(|o| o.value.clone()))
                }
                // APG select-only combobox: Tab commits the highlighted option, then focus moves.
                "Enter" | "Tab" => self.commit_highlighted(),
                " " | "Space" => {
                    self.typeahead.expire_if_stale(now_ms);
                    if !self.typeahead.is_empty() && self.typeahead.push_key(" ", now_ms) {
                        if let Some(idx) = self.typeahead.match_option(
                            &self.options,
                            self.highlighted,
                            |o| o.label.as_str(),
                            |o| o.disabled,
                        ) {
                            self.highlighted = Some(idx);
                            return SelectAction::Highlighted(Some(self.options[idx].value.clone()));
                        }
                        SelectAction::None
                    } else {
                        self.commit_highlighted()
                    }
                }
                _ if !alt && self.typeahead.push_key(key, now_ms) => {
                    if let Some(idx) = self.typeahead.match_option(
                        &self.options,
                        self.highlighted,
                        |o| o.label.as_str(),
                        |o| o.disabled,
                    ) {
                        self.highlighted = Some(idx);
                        SelectAction::Highlighted(Some(self.options[idx].value.clone()))
                    } else {
                        SelectAction::None
                    }
                }
                _ => SelectAction::None,
            }
        }
    }

    fn commit_highlighted(&mut self) -> SelectAction {
        if let Some(opt) = self.highlighted_option().cloned() {
            self.selected = Some(opt.value.clone());
            self.open = false;
            self.typeahead.clear();
            SelectAction::Selected(opt.value)
        } else {
            self.close()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn select_state_handles_closed_and_open_typeahead_disabled_skip_and_escape() {
        let opts = vec![
            ListOption::new("alpha", "Alpha"),
            ListOption::new("ubung", "Übung"),
            ListOption::new("disabled", "Disabled").disabled(true),
            ListOption::new("rust", "Rust"),
            ListOption::new("ruby", "Ruby"),
            ListOption::new("rr", "RR Crossing"),
            ListOption::new("ny", "New York"),
        ];
        let mut s = SelectState::new(opts, Some("alpha".into()));

        // Closed typeahead with Unicode selects immediately without opening.
        assert_eq!(s.handle_key("ü", false, 100), SelectAction::Selected("ubung".into()));
        assert!(!s.is_open());

        // Open, ArrowDown skips disabled item -> lands on "rust".
        assert_eq!(s.handle_key("ArrowDown", false, 200), SelectAction::Opened);
        assert_eq!(s.handle_key("ArrowDown", false, 220), SelectAction::Highlighted(Some("rust".into())));

        // Open multi-char "rr" highlights "RR Crossing" before cycling "Ruby".
        assert_eq!(s.handle_key("r", false, 1000), SelectAction::Highlighted(Some("ruby".into())));
        assert_eq!(s.handle_key("r", false, 1050), SelectAction::Highlighted(Some("rr".into())));
        assert_eq!(s.handle_key("Enter", false, 1100), SelectAction::Selected("rr".into()));
        assert!(!s.is_open());

        // Open, type "new y" with space mid-buffer -> highlights "New York" without prematurely selecting!
        assert_eq!(s.handle_key(" ", false, 2000), SelectAction::Opened);
        for (i, k) in ["n", "e", "w", " ", "y"].iter().enumerate() {
            let _ = s.handle_key(k, false, 2100 + (i as u64) * 40);
        }
        assert!(s.is_open());
        assert_eq!(s.highlighted_option().map(|o| o.value.as_str()), Some("ny"));
        assert_eq!(s.handle_key("Escape", false, 2400), SelectAction::Closed);
        assert!(!s.is_open());
        assert_eq!(s.selected(), Some("rr"));
    }
}
