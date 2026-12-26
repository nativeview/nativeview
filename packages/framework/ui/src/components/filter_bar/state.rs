//! Headless [`FilterBarState`] and copyable reactive [`FilterBarHandle`] / [`use_filter_bar`].

use nativeview_reactive::{Signal, StoredValue};

use crate::components::filter_bar::query::{
    parse_filter_query, serialize_filter_query, FilterPreset, FilterToken,
};

/// Headless state machine for [`super::FilterBar`] managing committed tokens, active draft input,
/// and selected preset tracking.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FilterBarState {
    tokens: Vec<FilterToken>,
    draft: String,
    active_preset: Option<String>,
}

impl FilterBarState {
    /// Creates an empty [`FilterBarState`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Initializes state by parsing `query` into committed tokens.
    pub fn from_query(query: &str) -> Self {
        Self {
            tokens: parse_filter_query(query),
            draft: String::new(),
            active_preset: None,
        }
    }

    /// Returns the committed filter tokens.
    #[inline]
    pub fn tokens(&self) -> &[FilterToken] {
        &self.tokens
    }

    /// Returns the uncommitted text draft.
    #[inline]
    pub fn draft(&self) -> &str {
        &self.draft
    }

    /// Replaces the uncommitted draft text.
    pub fn set_draft(&mut self, draft: impl Into<String>) {
        self.draft = draft.into();
    }

    /// Returns the currently active preset ID, if any.
    #[inline]
    pub fn active_preset(&self) -> Option<&str> {
        self.active_preset.as_deref()
    }

    /// Returns `true` when there are no tokens and no draft text.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.tokens.is_empty() && self.draft.is_empty()
    }

    /// Appends a single [`FilterToken`] directly.
    pub fn add_token(&mut self, token: FilterToken) {
        self.tokens.push(token);
        self.active_preset = None;
    }

    /// Parses the current `draft` into one or more tokens, appends them, and clears `draft`.
    /// Returns `true` if at least one token was added.
    pub fn commit_draft(&mut self) -> bool {
        let parsed = parse_filter_query(&self.draft);
        self.draft.clear();
        if parsed.is_empty() {
            return false;
        }
        self.tokens.extend(parsed);
        self.active_preset = None;
        true
    }

    /// Removes the token at `index` if present.
    pub fn remove_token(&mut self, index: usize) -> Option<FilterToken> {
        if index < self.tokens.len() {
            self.active_preset = None;
            Some(self.tokens.remove(index))
        } else {
            None
        }
    }

    /// Removes the last committed token, if any.
    pub fn remove_last_token(&mut self) -> Option<FilterToken> {
        let removed = self.tokens.pop();
        if removed.is_some() {
            self.active_preset = None;
        }
        removed
    }

    /// Handles a `Backspace` key: when `draft` is empty, removes the last token and returns `true`.
    pub fn handle_backspace(&mut self) -> bool {
        if self.draft.is_empty() {
            self.remove_last_token().is_some()
        } else {
            false
        }
    }

    /// Applies `preset`, replacing committed tokens with `parse_filter_query(&preset.query)`.
    pub fn apply_preset(&mut self, preset: &FilterPreset) {
        self.tokens = parse_filter_query(&preset.query);
        self.draft.clear();
        self.active_preset = Some(preset.id.clone());
    }

    /// Clears all committed tokens, draft text, and active preset.
    pub fn clear(&mut self) {
        self.tokens.clear();
        self.draft.clear();
        self.active_preset = None;
    }

    /// Serializes all committed tokens into a query string.
    pub fn query(&self) -> String {
        serialize_filter_query(&self.tokens)
    }
}

/// Copyable reactive handle owning a [`FilterBarState`].
#[derive(Clone, Copy)]
pub struct FilterBarHandle {
    state: StoredValue<FilterBarState>,
    rev: Signal<u64>,
}

/// Allocates a scope-owned [`FilterBarHandle`] parsed from `initial_query`.
pub fn use_filter_bar(initial_query: &str) -> FilterBarHandle {
    FilterBarHandle {
        state: StoredValue::new(FilterBarState::from_query(initial_query)),
        rev: Signal::new(0),
    }
}

impl FilterBarHandle {
    fn bump(&self) {
        self.rev.set(self.rev.peek().wrapping_add(1));
    }

    /// Subscribes to revisions and borrows the underlying [`FilterBarState`].
    pub fn with_state<R>(&self, f: impl FnOnce(&FilterBarState) -> R) -> R {
        let _ = self.rev.get();
        self.state.with(f)
    }

    /// Mutates the underlying [`FilterBarState`] and notifies subscribers.
    pub fn with_state_mut<R>(&self, f: impl FnOnce(&mut FilterBarState) -> R) -> R {
        let out = self.state.with_mut(f);
        self.bump();
        out
    }

    /// Returns a cloned snapshot of all committed tokens.
    pub fn tokens(&self) -> Vec<FilterToken> {
        self.with_state(|s| s.tokens().to_vec())
    }

    /// Returns the current draft string.
    pub fn draft(&self) -> String {
        self.with_state(|s| s.draft().to_owned())
    }

    /// Sets the draft string.
    pub fn set_draft(&self, draft: impl Into<String>) {
        self.with_state_mut(|s| s.set_draft(draft));
    }

    /// Commits the current draft into tokens.
    pub fn commit_draft(&self) -> bool {
        self.with_state_mut(FilterBarState::commit_draft)
    }

    /// Removes the token at `index`.
    pub fn remove_token(&self, index: usize) -> Option<FilterToken> {
        self.with_state_mut(|s| s.remove_token(index))
    }

    /// Handles `Backspace` on empty draft, removing the last token.
    pub fn handle_backspace(&self) -> bool {
        self.with_state_mut(FilterBarState::handle_backspace)
    }

    /// Applies a [`FilterPreset`].
    pub fn apply_preset(&self, preset: &FilterPreset) {
        self.with_state_mut(|s| s.apply_preset(preset));
    }

    /// Clears all tokens, draft, and active preset.
    pub fn clear(&self) {
        self.with_state_mut(FilterBarState::clear);
    }

    /// Returns the currently active preset ID, if any.
    pub fn active_preset(&self) -> Option<String> {
        self.with_state(|s| s.active_preset().map(str::to_owned))
    }

    /// Returns `true` when both tokens and draft are empty.
    pub fn is_empty(&self) -> bool {
        self.with_state(FilterBarState::is_empty)
    }

    /// Returns the canonical serialized query string.
    pub fn query(&self) -> String {
        self.with_state(FilterBarState::query)
    }
}
