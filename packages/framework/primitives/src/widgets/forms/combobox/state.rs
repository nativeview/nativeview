//! Pure headless [`ComboboxState`] state machine and [`ListOption`] / [`ComboboxOption`] model
//! for searchable single-select & multi-select comboboxes with custom filtering, IME composition
//! protection, `aria-activedescendant` tracking, and `Backspace` last-tag deletion.

/// Selectable option entry shared across listbox, select, radio, and combobox controls.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListOption {
    /// Machine-readable value submitted or reported on selection.
    pub value: String,
    /// Human-readable option label displayed in the listbox.
    pub label: String,
    /// When `true`, keyboard navigation and selection skip this option.
    pub disabled: bool,
}

impl ListOption {
    /// Creates an enabled option with `value` and display `label`.
    pub fn new(value: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            disabled: false,
        }
    }

    /// Sets whether this option is disabled.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

/// Selectable option entry inside a combobox or [`ComboboxState`] (alias of [`ListOption`]).
pub type ComboboxOption = ListOption;

/// Outcome produced by [`ComboboxState::handle_key`] or [`ComboboxState::select_value`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ComboboxAction {
    /// No state transition occurred.
    None,
    /// Listbox popup opened.
    Opened,
    /// Listbox popup closed.
    Closed,
    /// Highlighted option value changed (or cleared).
    Highlighted(Option<String>),
    /// Option with the given value was selected.
    Selected(String),
    /// Option with the given value was deselected (multi-select mode).
    Deselected(String),
    /// Last selected tag was removed via `Backspace` on an empty query.
    RemovedLastTag(String),
}

#[inline]
fn contains_ignore_ascii_case(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    haystack
        .as_bytes()
        .windows(needle.len())
        .any(|w| w.eq_ignore_ascii_case(needle.as_bytes()))
}

/// Default case-insensitive substring matcher over option label and value.
pub fn default_combobox_filter(option: &ComboboxOption, query: &str) -> bool {
    let q = query.trim();
    if q.is_empty() {
        return true;
    }
    contains_ignore_ascii_case(&option.label, q) || contains_ignore_ascii_case(&option.value, q)
}

/// Headless searchable single-select & multi-select combobox state machine.
///
/// Focus remains in the text input while `ArrowUp`/`ArrowDown`/`Home`/`End`/`Enter`/
/// `Escape`/`Backspace` control selection and `aria-activedescendant`. When `composing` is
/// `true` (active IME composition), keyboard commit/dismiss/delete actions are suppressed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComboboxState {
    options: Vec<ComboboxOption>,
    filtered_indices: Vec<usize>,
    query: String,
    open: bool,
    multi: bool,
    selected: Vec<String>,
    highlighted: Option<usize>,
    composing: bool,
    loading: bool,
    filtering_active: bool,
}

impl ComboboxState {
    /// Creates a closed combobox state over `options` in single-select or `multi`-select mode.
    pub fn new(options: Vec<ComboboxOption>, multi: bool) -> Self {
        let filtered_indices: Vec<usize> = (0..options.len()).collect();
        let highlighted = filtered_indices
            .iter()
            .position(|&idx| !options[idx].disabled);
        Self {
            options,
            filtered_indices,
            query: String::new(),
            open: false,
            multi,
            selected: Vec::new(),
            highlighted,
            composing: false,
            loading: false,
            filtering_active: true,
        }
    }

    /// Initializes the query text without opening the popup.
    pub fn with_initial_query(mut self, query: impl Into<String>) -> Self {
        self.query = query.into();
        self.apply_filter(default_combobox_filter);
        self
    }

    /// Initializes the selected values (deduped in multi-select, at most one in single-select).
    pub fn with_selected(mut self, selected: Vec<String>) -> Self {
        self.set_selected(selected);
        self
    }

    /// Replaces the selected values (deduped in multi-select, at most one in single-select).
    pub fn set_selected(&mut self, selected: Vec<String>) {
        self.selected = if self.multi {
            let mut deduped = Vec::new();
            for val in selected {
                if !deduped.contains(&val) {
                    deduped.push(val);
                }
            }
            deduped
        } else {
            selected.into_iter().take(1).collect()
        };
    }

    /// Returns the full unfiltered list of options.
    #[inline]
    pub fn options(&self) -> &[ComboboxOption] {
        &self.options
    }

    /// Registers or updates a compound option entry and refreshes filtering.
    pub fn register_option(&mut self, option: ComboboxOption) {
        if let Some(existing) = self.options.iter_mut().find(|o| o.value == option.value) {
            *existing = option;
        } else {
            self.options.push(option);
        }
        self.apply_filter(default_combobox_filter);
    }

    /// Removes a compound option entry by `value` and refreshes filtering.
    pub fn unregister_option(&mut self, value: &str) {
        let before = self.options.len();
        self.options.retain(|o| o.value != value);
        if self.options.len() != before {
            self.apply_filter(default_combobox_filter);
        }
    }

    /// Returns indices into [`Self::options`] matching the current query filter.
    #[inline]
    pub fn filtered_indices(&self) -> &[usize] {
        &self.filtered_indices
    }

    /// Collects references to all options matching the current query filter.
    pub fn filtered_options(&self) -> Vec<&ComboboxOption> {
        self.filtered_indices
            .iter()
            .filter_map(|&idx| self.options.get(idx))
            .collect()
    }

    /// Returns `true` if `value` is currently present in the filtered option set.
    #[inline]
    pub fn is_value_visible(&self, value: &str) -> bool {
        self.filtered_indices
            .iter()
            .any(|&idx| self.options.get(idx).is_some_and(|o| o.value == value))
    }

    /// Returns the current search input text.
    #[inline]
    pub fn query(&self) -> &str {
        &self.query
    }

    /// Updates the query text without changing `open`, and re-runs [`default_combobox_filter`].
    pub fn set_query_only(&mut self, query: impl Into<String>) {
        self.query = query.into();
        self.apply_filter(default_combobox_filter);
    }

    /// Returns `true` when option filtering against [`Self::query`] is active.
    #[inline]
    pub fn is_filtering_active(&self) -> bool {
        self.filtering_active
    }

    /// Enables or disables query filtering and refreshes [`Self::filtered_indices`].
    ///
    /// Disabling filtering after a single-select choice lets reopening the popup show all options
    /// while displaying the selected item's label until the user types a new query.
    pub fn set_filtering_active(&mut self, active: bool) {
        self.filtering_active = active;
        self.apply_filter(default_combobox_filter);
    }

    /// Returns `true` while the listbox popup is open.
    #[inline]
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Returns `true` when multi-select tag mode is enabled.
    #[inline]
    pub fn is_multi(&self) -> bool {
        self.multi
    }

    /// Returns the currently selected option values.
    #[inline]
    pub fn selected(&self) -> &[String] {
        &self.selected
    }

    /// Returns `true` if `value` is currently selected.
    #[inline]
    pub fn is_selected(&self, value: &str) -> bool {
        self.selected.iter().any(|v| v == value)
    }

    /// Returns `true` while an IME composition session is active.
    #[inline]
    pub fn is_composing(&self) -> bool {
        self.composing
    }

    /// Sets whether an IME composition session is active (suppressing Enter/Escape/Backspace).
    #[inline]
    pub fn set_composing(&mut self, composing: bool) {
        self.composing = composing;
    }

    /// Returns `true` while asynchronous options are loading.
    #[inline]
    pub fn is_loading(&self) -> bool {
        self.loading
    }

    /// Updates the asynchronous loading state.
    #[inline]
    pub fn set_loading(&mut self, loading: bool) {
        self.loading = loading;
    }

    /// Returns `true` when not loading and zero options match the current query.
    #[inline]
    pub fn is_empty(&self) -> bool {
        !self.loading && self.filtered_indices.is_empty()
    }

    /// Returns the index within [`Self::filtered_indices`] of the currently highlighted option.
    #[inline]
    pub fn highlighted_filtered_index(&self) -> Option<usize> {
        self.highlighted
    }

    /// Returns the currently highlighted enabled option, if any.
    pub fn highlighted_option(&self) -> Option<&ComboboxOption> {
        let fidx = self.highlighted?;
        let opt_idx = *self.filtered_indices.get(fidx)?;
        self.options.get(opt_idx).filter(|o| !o.disabled)
    }

    /// Canonical DOM/node ID for an option value under `id_prefix`.
    #[inline]
    pub fn option_id(id_prefix: &str, value: &str) -> String {
        format!("{id_prefix}-option-{value}")
    }

    /// Returns the DOM/node ID for `aria-activedescendant` when the listbox is open and an
    /// enabled option is highlighted.
    pub fn active_option_id(&self, id_prefix: &str) -> Option<String> {
        if !self.open {
            return None;
        }
        self.highlighted_option()
            .map(|opt| Self::option_id(id_prefix, &opt.value))
    }

    /// Opens the listbox popup and highlights the first enabled match if none is highlighted.
    pub fn open(&mut self) {
        self.open = true;
        if self.highlighted_option().is_none() {
            self.highlighted = self.first_enabled_filtered();
        }
    }

    /// Highlights the last enabled filtered option (used when opening via `ArrowUp`).
    pub fn highlight_last(&mut self) {
        self.highlighted = self.last_enabled_filtered();
    }

    /// Closes the listbox popup.
    pub fn close(&mut self) {
        self.open = false;
    }

    /// Replaces the option list and re-runs [`default_combobox_filter`].
    pub fn set_options(&mut self, options: Vec<ComboboxOption>) {
        self.set_options_with_filter(options, default_combobox_filter);
    }

    /// Replaces the option list and filters it using `filter`.
    pub fn set_options_with_filter<F>(&mut self, options: Vec<ComboboxOption>, filter: F)
    where
        F: Fn(&ComboboxOption, &str) -> bool,
    {
        self.options = options;
        self.apply_filter(filter);
    }

    /// Updates the query text, opens the popup, and filters with [`default_combobox_filter`].
    pub fn set_query(&mut self, query: impl Into<String>) {
        self.set_query_with_filter(query, default_combobox_filter);
    }

    /// Updates the query text, opens the popup, and filters with a custom predicate `filter`.
    pub fn set_query_with_filter<F>(&mut self, query: impl Into<String>, filter: F)
    where
        F: Fn(&ComboboxOption, &str) -> bool,
    {
        self.query = query.into();
        self.open = true;
        self.filtering_active = true;
        self.apply_filter(filter);
    }

    /// Re-runs filtering over current options using a custom predicate.
    pub fn filter_with<F>(&mut self, filter: F)
    where
        F: Fn(&ComboboxOption, &str) -> bool,
    {
        self.filtering_active = true;
        self.apply_filter(filter);
    }

    fn apply_filter<F>(&mut self, filter: F)
    where
        F: Fn(&ComboboxOption, &str) -> bool,
    {
        let prev_value = self.highlighted_option().map(|o| o.value.clone());
        self.filtered_indices = if self.filtering_active {
            self.options
                .iter()
                .enumerate()
                .filter(|(_, opt)| filter(opt, &self.query))
                .map(|(idx, _)| idx)
                .collect()
        } else {
            (0..self.options.len()).collect()
        };
        self.highlighted = prev_value
            .as_deref()
            .and_then(|val| {
                self.filtered_indices.iter().position(|&idx| {
                    !self.options[idx].disabled && self.options[idx].value == val
                })
            })
            .or_else(|| self.first_enabled_filtered());
    }

    fn first_enabled_filtered(&self) -> Option<usize> {
        self.filtered_indices
            .iter()
            .position(|&idx| !self.options[idx].disabled)
    }

    fn last_enabled_filtered(&self) -> Option<usize> {
        self.filtered_indices
            .iter()
            .rposition(|&idx| !self.options[idx].disabled)
    }

    fn step_enabled(&self, forward: bool) -> Option<usize> {
        let len = self.filtered_indices.len();
        if len == 0 {
            return None;
        }
        let Some(cur) = self.highlighted else {
            return if forward {
                self.first_enabled_filtered()
            } else {
                self.last_enabled_filtered()
            };
        };
        for delta in 1..=len {
            let cand = if forward {
                (cur + delta) % len
            } else {
                (cur + len - (delta % len)) % len
            };
            if !self.options[self.filtered_indices[cand]].disabled {
                return Some(cand);
            }
        }
        None
    }

    /// Selects or toggles `value` (ignoring missing or disabled options).
    pub fn select_value(&mut self, value: &str) -> ComboboxAction {
        let Some(opt) = self
            .options
            .iter()
            .find(|o| !o.disabled && o.value == value)
            .cloned()
        else {
            return ComboboxAction::None;
        };

        if self.multi {
            if let Some(pos) = self.selected.iter().position(|v| v == &opt.value) {
                self.selected.remove(pos);
                ComboboxAction::Deselected(opt.value)
            } else {
                self.selected.push(opt.value.clone());
                self.query.clear();
                self.apply_filter(default_combobox_filter);
                ComboboxAction::Selected(opt.value)
            }
        } else {
            self.selected.clear();
            self.selected.push(opt.value.clone());
            self.query = opt.label;
            self.open = false;
            self.filtering_active = false;
            self.apply_filter(default_combobox_filter);
            ComboboxAction::Selected(opt.value)
        }
    }

    /// Removes `value` from the selected set, returning `true` if it was present.
    pub fn remove_selected(&mut self, value: &str) -> bool {
        if let Some(pos) = self.selected.iter().position(|v| v == value) {
            self.selected.remove(pos);
            true
        } else {
            false
        }
    }

    /// Handles keyboard input while focus stays on the combobox text input.
    /// Returns [`ComboboxAction::None`] whenever `composing == true` (IME composition active).
    pub fn handle_key(&mut self, key: &str) -> ComboboxAction {
        if self.composing {
            return ComboboxAction::None;
        }
        match key {
            "ArrowDown" => {
                if !self.open {
                    self.open = true;
                    self.highlighted = self.first_enabled_filtered();
                    ComboboxAction::Opened
                } else {
                    self.highlighted = self.step_enabled(true);
                    ComboboxAction::Highlighted(
                        self.highlighted_option().map(|o| o.value.clone()),
                    )
                }
            }
            "ArrowUp" => {
                if !self.open {
                    self.open = true;
                    self.highlighted = self.last_enabled_filtered();
                    ComboboxAction::Opened
                } else {
                    self.highlighted = self.step_enabled(false);
                    ComboboxAction::Highlighted(
                        self.highlighted_option().map(|o| o.value.clone()),
                    )
                }
            }
            "Home" if self.open => {
                self.highlighted = self.first_enabled_filtered();
                ComboboxAction::Highlighted(self.highlighted_option().map(|o| o.value.clone()))
            }
            "End" if self.open => {
                self.highlighted = self.last_enabled_filtered();
                ComboboxAction::Highlighted(self.highlighted_option().map(|o| o.value.clone()))
            }
            "Enter" => {
                if !self.open {
                    self.open = true;
                    self.highlighted = self.first_enabled_filtered();
                    ComboboxAction::Opened
                } else if let Some(val) = self.highlighted_option().map(|o| o.value.clone()) {
                    self.select_value(&val)
                } else {
                    ComboboxAction::None
                }
            }
            "Escape" | "Esc" if self.open => {
                self.open = false;
                ComboboxAction::Closed
            }
            "Backspace" if self.multi && self.query.is_empty() => {
                if let Some(removed) = self.selected.pop() {
                    ComboboxAction::RemovedLastTag(removed)
                } else {
                    ComboboxAction::None
                }
            }
            _ => ComboboxAction::None,
        }
    }
}
