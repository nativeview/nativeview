//! Headless [`StageBoardState`], [`StageColumn`], [`StageCard`], and reactive
//! [`StageBoardHandle`] / [`use_stage_board`].

use nativeview_abi::ColorRgba;
use nativeview_reactive::{Signal, StoredValue};

use crate::components::actions::BadgeVariant;
use crate::theme::Theme;

/// Semantic accent tone for a [`StageColumn`] indicator dot or [`StageCard`] badge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StageTone {
    /// Neutral muted indicator.
    #[default]
    Neutral,
    /// Accent / active stage indicator.
    Accent,
    /// Positive / completed stage indicator.
    Success,
    /// Caution / waiting stage indicator.
    Warning,
    /// Blocked / error stage indicator.
    Danger,
    /// Informational stage indicator.
    Info,
}

impl StageTone {
    /// Resolves the solid indicator fill color strictly from [`Theme`] tokens.
    #[inline]
    pub const fn fill_color(self, theme: &Theme) -> ColorRgba {
        match self {
            Self::Neutral => theme.border.strong,
            Self::Accent => theme.status.accent.solid,
            Self::Success => theme.status.success.solid,
            Self::Warning => theme.status.warning.solid,
            Self::Danger => theme.status.danger.solid,
            Self::Info => theme.status.info.solid,
        }
    }

    /// Maps this tone to its matching [`BadgeVariant`].
    #[inline]
    pub const fn badge_variant(self) -> BadgeVariant {
        match self {
            Self::Neutral => BadgeVariant::Hairline,
            Self::Accent | Self::Info => BadgeVariant::Accent,
            Self::Success => BadgeVariant::Success,
            Self::Warning => BadgeVariant::Warning,
            Self::Danger => BadgeVariant::Danger,
        }
    }
}

/// One item card inside a [`StageColumn`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StageCard {
    /// Stable unique card identifier.
    pub id: String,
    /// Primary card title.
    pub title: String,
    /// Optional supporting subtitle or metadata line.
    pub subtitle: Option<String>,
    /// Optional compact status/category badge label.
    pub badge: Option<String>,
    /// Semantic tone applied to the card's optional badge.
    pub tone: StageTone,
}

impl StageCard {
    /// Creates a [`StageCard`] with an `id` and `title`.
    #[must_use]
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            subtitle: None,
            badge: None,
            tone: StageTone::Neutral,
        }
    }

    /// Attaches a secondary subtitle line.
    #[must_use]
    pub fn with_subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    /// Attaches a short badge label with a [`StageTone`].
    #[must_use]
    pub fn with_badge(mut self, badge: impl Into<String>, tone: StageTone) -> Self {
        self.badge = Some(badge.into());
        self.tone = tone;
        self
    }
}

/// One column in a [`super::StageBoard`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StageColumn {
    /// Stable unique column identifier.
    pub id: String,
    /// Column header title.
    pub title: String,
    /// Optional tone dot rendered beside the title.
    pub tone: Option<StageTone>,
    /// Optional custom message shown when `cards` is empty.
    pub empty_label: Option<String>,
    /// Ordered cards belonging to this column.
    pub cards: Vec<StageCard>,
}

impl StageColumn {
    /// Creates a [`StageColumn`] with an `id`, `title`, and `cards`.
    #[must_use]
    pub fn new(
        id: impl Into<String>,
        title: impl Into<String>,
        cards: Vec<StageCard>,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            tone: None,
            empty_label: None,
            cards,
        }
    }

    /// Sets the column header tone indicator.
    #[must_use]
    pub const fn with_tone(mut self, tone: StageTone) -> Self {
        self.tone = Some(tone);
        self
    }

    /// Sets a custom empty-state message when the column contains zero cards.
    #[must_use]
    pub fn with_empty_label(mut self, label: impl Into<String>) -> Self {
        self.empty_label = Some(label.into());
        self
    }
}

/// Zero-based `(col, row)` coordinate inside a [`super::StageBoard`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StageCoord {
    /// Column index.
    pub col: usize,
    /// Card index within `col`.
    pub row: usize,
}

/// Outcome of dispatching a keyboard event to [`StageBoardState::handle_key`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StageBoardAction {
    /// Key was ignored or could not move further.
    None,
    /// Active selection moved to a new [`StageCoord`].
    Moved(StageCoord),
    /// Active card was activated via `Enter` or `Space`.
    Activated {
        /// Active coordinate.
        coord: StageCoord,
        /// Identifier of the activated card.
        card_id: String,
    },
}

/// Headless 2D state machine for multi-column stage boards supporting card selection, stage
/// transitions, and 2D keyboard navigation (`ArrowLeft`/`ArrowRight`/`ArrowUp`/`ArrowDown`/
/// `Home`/`End`/`Enter`/`Space`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StageBoardState {
    columns: Vec<StageColumn>,
    active: Option<StageCoord>,
}

impl StageBoardState {
    /// Initializes a [`StageBoardState`] with `columns`, setting the active coordinate to the
    /// first available card (if any).
    pub fn new(columns: Vec<StageColumn>) -> Self {
        let active = first_non_empty_coord(&columns);
        Self { columns, active }
    }

    /// Returns all stage columns.
    #[inline]
    pub fn columns(&self) -> &[StageColumn] {
        &self.columns
    }

    /// Replaces the columns while preserving selection on the same card ID when still present.
    pub fn set_columns(&mut self, columns: Vec<StageColumn>) {
        let prev_id = self.active_card().map(|c| c.id.clone());
        self.columns = columns;
        if let Some(id) = prev_id
            && let Some(coord) = self.find_card(&id)
        {
            self.active = Some(coord);
            return;
        }
        self.active = self
            .active
            .and_then(|c| self.clamp_coord(c))
            .or_else(|| first_non_empty_coord(&self.columns));
    }

    /// Returns the currently focused/selected coordinate.
    #[inline]
    pub const fn active(&self) -> Option<StageCoord> {
        self.active
    }

    /// Returns the currently active [`StageCard`], if any.
    pub fn active_card(&self) -> Option<&StageCard> {
        let coord = self.active?;
        self.columns.get(coord.col)?.cards.get(coord.row)
    }

    /// Returns the ID of the currently active card, if any.
    pub fn selected_card_id(&self) -> Option<&str> {
        self.active_card().map(|c| c.id.as_str())
    }

    /// Finds the coordinate of a card by its unique `card_id`.
    pub fn find_card(&self, card_id: &str) -> Option<StageCoord> {
        for (col, column) in self.columns.iter().enumerate() {
            for (row, card) in column.cards.iter().enumerate() {
                if card.id == card_id {
                    return Some(StageCoord { col, row });
                }
            }
        }
        None
    }

    /// Selects the card at `(col, row)` if valid, returning a reference to it.
    pub fn select(&mut self, col: usize, row: usize) -> Option<&StageCard> {
        if col < self.columns.len() && row < self.columns[col].cards.len() {
            self.active = Some(StageCoord { col, row });
            self.columns[col].cards.get(row)
        } else {
            None
        }
    }

    /// Selects a card by `card_id`, returning its [`StageCoord`] if found.
    pub fn select_card_by_id(&mut self, card_id: &str) -> Option<StageCoord> {
        let coord = self.find_card(card_id)?;
        self.active = Some(coord);
        Some(coord)
    }

    /// Moves a card by `card_id` into `target_col` (appending at the end), updating active
    /// selection if the moved card was active. Returns `true` on success.
    pub fn move_card(&mut self, card_id: &str, target_col: usize) -> bool {
        if target_col >= self.columns.len() {
            return false;
        }
        let Some(from) = self.find_card(card_id) else {
            return false;
        };
        if from.col == target_col {
            return false;
        }
        let was_active = self.active == Some(from);
        let card = self.columns[from.col].cards.remove(from.row);
        self.columns[target_col].cards.push(card);
        let new_row = self.columns[target_col].cards.len().saturating_sub(1);
        if was_active {
            self.active = Some(StageCoord {
                col: target_col,
                row: new_row,
            });
        } else {
            self.active = self
                .active
                .and_then(|c| self.clamp_coord(c))
                .or_else(|| first_non_empty_coord(&self.columns));
        }
        true
    }

    /// Moves selection one non-empty column to the left, clamping the row index.
    pub fn move_left(&mut self) -> Option<StageCoord> {
        let cur = match self.active {
            Some(c) => c,
            None => {
                self.active = first_non_empty_coord(&self.columns);
                return self.active;
            }
        };
        for col in (0..cur.col).rev() {
            let len = self.columns[col].cards.len();
            if len > 0 {
                let next = StageCoord {
                    col,
                    row: cur.row.min(len - 1),
                };
                self.active = Some(next);
                return Some(next);
            }
        }
        None
    }

    /// Moves selection one non-empty column to the right, clamping the row index.
    pub fn move_right(&mut self) -> Option<StageCoord> {
        let cur = match self.active {
            Some(c) => c,
            None => {
                self.active = first_non_empty_coord(&self.columns);
                return self.active;
            }
        };
        for col in (cur.col + 1)..self.columns.len() {
            let len = self.columns[col].cards.len();
            if len > 0 {
                let next = StageCoord {
                    col,
                    row: cur.row.min(len - 1),
                };
                self.active = Some(next);
                return Some(next);
            }
        }
        None
    }

    /// Moves selection one card up within the active column.
    pub fn move_up(&mut self) -> Option<StageCoord> {
        let cur = self.active?;
        if cur.row == 0 {
            return None;
        }
        let next = StageCoord {
            col: cur.col,
            row: cur.row - 1,
        };
        self.active = Some(next);
        Some(next)
    }

    /// Moves selection one card down within the active column.
    pub fn move_down(&mut self) -> Option<StageCoord> {
        let cur = match self.active {
            Some(c) => c,
            None => {
                self.active = first_non_empty_coord(&self.columns);
                return self.active;
            }
        };
        let len = self.columns.get(cur.col)?.cards.len();
        if cur.row + 1 < len {
            let next = StageCoord {
                col: cur.col,
                row: cur.row + 1,
            };
            self.active = Some(next);
            Some(next)
        } else {
            None
        }
    }

    /// Dispatches 2D keyboard navigation (`ArrowLeft`, `ArrowRight`, `ArrowUp`, `ArrowDown`,
    /// `Home`, `End`, `Enter`, `" "`).
    pub fn handle_key(&mut self, key: &str) -> StageBoardAction {
        match key {
            "ArrowLeft" => self
                .move_left()
                .map_or(StageBoardAction::None, StageBoardAction::Moved),
            "ArrowRight" => self
                .move_right()
                .map_or(StageBoardAction::None, StageBoardAction::Moved),
            "ArrowUp" => self
                .move_up()
                .map_or(StageBoardAction::None, StageBoardAction::Moved),
            "ArrowDown" => self
                .move_down()
                .map_or(StageBoardAction::None, StageBoardAction::Moved),
            "Home" => {
                if let Some(cur) = self.active
                    && cur.row > 0
                {
                    let next = StageCoord {
                        col: cur.col,
                        row: 0,
                    };
                    self.active = Some(next);
                    StageBoardAction::Moved(next)
                } else {
                    StageBoardAction::None
                }
            }
            "End" => {
                if let Some(cur) = self.active
                    && let Some(col) = self.columns.get(cur.col)
                    && !col.cards.is_empty()
                {
                    let last = col.cards.len() - 1;
                    if cur.row != last {
                        let next = StageCoord {
                            col: cur.col,
                            row: last,
                        };
                        self.active = Some(next);
                        return StageBoardAction::Moved(next);
                    }
                }
                StageBoardAction::None
            }
            "Enter" | " " | "Spacebar" => {
                if let Some(coord) = self.active
                    && let Some(card) = self.active_card()
                {
                    StageBoardAction::Activated {
                        coord,
                        card_id: card.id.clone(),
                    }
                } else {
                    StageBoardAction::None
                }
            }
            _ => StageBoardAction::None,
        }
    }

    fn clamp_coord(&self, coord: StageCoord) -> Option<StageCoord> {
        let col = self.columns.get(coord.col)?;
        if col.cards.is_empty() {
            return None;
        }
        Some(StageCoord {
            col: coord.col,
            row: coord.row.min(col.cards.len() - 1),
        })
    }
}

fn first_non_empty_coord(columns: &[StageColumn]) -> Option<StageCoord> {
    columns
        .iter()
        .enumerate()
        .find_map(|(col, c)| (!c.cards.is_empty()).then_some(StageCoord { col, row: 0 }))
}

/// Copyable reactive handle owning a [`StageBoardState`].
#[derive(Clone, Copy)]
pub struct StageBoardHandle {
    state: StoredValue<StageBoardState>,
    rev: Signal<u64>,
}

/// Allocates a scope-owned [`StageBoardHandle`] initialized with `columns`.
pub fn use_stage_board(columns: Vec<StageColumn>) -> StageBoardHandle {
    StageBoardHandle {
        state: StoredValue::new(StageBoardState::new(columns)),
        rev: Signal::new(0),
    }
}

impl StageBoardHandle {
    fn bump(&self) {
        self.rev.set(self.rev.peek().wrapping_add(1));
    }

    /// Subscribes to revisions and borrows the underlying [`StageBoardState`].
    pub fn with_state<R>(&self, f: impl FnOnce(&StageBoardState) -> R) -> R {
        let _ = self.rev.get();
        self.state.with(f)
    }

    /// Mutates the underlying [`StageBoardState`] and notifies subscribers.
    pub fn with_state_mut<R>(&self, f: impl FnOnce(&mut StageBoardState) -> R) -> R {
        let out = self.state.with_mut(f);
        self.bump();
        out
    }

    /// Returns a cloned snapshot of all columns.
    pub fn columns(&self) -> Vec<StageColumn> {
        self.with_state(|s| s.columns().to_vec())
    }

    /// Replaces the column list.
    pub fn set_columns(&self, columns: Vec<StageColumn>) {
        self.with_state_mut(|s| s.set_columns(columns));
    }

    /// Returns the active [`StageCoord`].
    pub fn active(&self) -> Option<StageCoord> {
        self.with_state(StageBoardState::active)
    }

    /// Returns the active card's ID.
    pub fn selected_card_id(&self) -> Option<String> {
        self.with_state(|s| s.selected_card_id().map(str::to_owned))
    }

    /// Selects `(col, row)`, returning a clone of the selected card if valid.
    pub fn select(&self, col: usize, row: usize) -> Option<StageCard> {
        self.with_state_mut(|s| s.select(col, row).cloned())
    }

    /// Moves a card by ID to `target_col`.
    pub fn move_card(&self, card_id: &str, target_col: usize) -> bool {
        self.with_state_mut(|s| s.move_card(card_id, target_col))
    }

    /// Dispatches a keyboard key to [`StageBoardState::handle_key`].
    pub fn handle_key(&self, key: &str) -> StageBoardAction {
        self.with_state_mut(|s| s.handle_key(key))
    }
}
