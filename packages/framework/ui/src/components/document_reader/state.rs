//! Pure, deterministic state machine and copyable reactive handle for [`super::DocumentReader`].

use nativeview_reactive::{Signal, StoredValue};

use crate::components::actions::BadgeVariant;

/// Inline or margin annotation badge attached to a [`ReaderBlock`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReaderBadge {
    /// Short display label for the badge (e.g. `"Updated"`, `"Note"`, `"RFC"`).
    pub label: String,
    /// Semantic color variant mapped to [`BadgeVariant`].
    pub variant: BadgeVariant,
    /// Optional navigation URL for zero-JS SSR links when the `linking` feature is enabled.
    pub href: Option<String>,
}

impl ReaderBadge {
    /// Creates a subtle hairline badge with `label`.
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            variant: BadgeVariant::Hairline,
            href: None,
        }
    }

    /// Sets the semantic [`BadgeVariant`].
    pub const fn with_variant(mut self, variant: BadgeVariant) -> Self {
        self.variant = variant;
        self
    }

    /// Sets an optional hyperlink URL for this badge.
    pub fn with_href(mut self, href: impl Into<String>) -> Self {
        self.href = Some(href.into());
        self
    }
}

/// One anchorable section or paragraph block inside [`super::DocumentReader`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReaderBlock {
    /// Stable anchor identifier (emitted as HTML `id="..."`).
    pub id: String,
    /// Optional margin-rail number or short reference label displayed beside the block.
    pub margin_label: Option<String>,
    /// Optional heading displayed at the top of the block.
    pub heading: Option<String>,
    /// Plain body copy displayed when no custom `render_block` callback is provided.
    pub body: String,
    /// Optional explicit shareable anchor link (defaults to `#{id}` when omitted).
    pub anchor_href: Option<String>,
    /// Structural heading level (`1..=6`).
    pub level: u8,
    /// Annotation or metadata badges displayed in the block's badge slot.
    pub badges: Vec<ReaderBadge>,
    /// Whether this block carries a highlight marker (e.g. active search match or reference).
    pub highlighted: bool,
}

impl ReaderBlock {
    /// Creates a level-2 [`ReaderBlock`] with stable `id`.
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            margin_label: None,
            heading: None,
            body: String::new(),
            anchor_href: None,
            level: 2,
            badges: Vec::new(),
            highlighted: false,
        }
    }

    /// Sets the margin-number or gutter label.
    pub fn with_margin_label(mut self, label: impl Into<String>) -> Self {
        self.margin_label = Some(label.into());
        self
    }

    /// Sets the optional section heading.
    pub fn with_heading(mut self, heading: impl Into<String>) -> Self {
        self.heading = Some(heading.into());
        self
    }

    /// Sets the plain prose body text.
    pub fn with_body(mut self, body: impl Into<String>) -> Self {
        self.body = body.into();
        self
    }

    /// Sets an explicit permalink/anchor href.
    pub fn with_anchor_href(mut self, href: impl Into<String>) -> Self {
        self.anchor_href = Some(href.into());
        self
    }

    /// Sets the structural heading level (clamped to `1..=6`).
    pub const fn with_level(mut self, level: u8) -> Self {
        self.level = if level < 1 {
            1
        } else if level > 6 {
            6
        } else {
            level
        };
        self
    }

    /// Appends one [`ReaderBadge`].
    pub fn with_badge(mut self, badge: ReaderBadge) -> Self {
        self.badges.push(badge);
        self
    }

    /// Replaces the block's badge list.
    pub fn with_badges(mut self, badges: Vec<ReaderBadge>) -> Self {
        self.badges = badges;
        self
    }

    /// Marks whether this block is highlighted.
    pub const fn with_highlighted(mut self, highlighted: bool) -> Self {
        self.highlighted = highlighted;
        self
    }
}

/// One entry in the [`super::DocumentReader`] sticky/collapsible outline rail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutlineItem {
    /// Target block or section identifier matching [`ReaderBlock::id`].
    pub id: String,
    /// Visible navigation label in the outline.
    pub label: String,
    /// Nesting level (`1..=6`) controlling inline-start indentation.
    pub level: u8,
    /// Optional SSR hyperlink target (e.g. `"#overview"`).
    pub href: Option<String>,
}

impl OutlineItem {
    /// Creates an outline entry targeting `id` with display `label`.
    pub fn new(id: impl Into<String>, label: impl Into<String>, level: u8) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            level: level.clamp(1, 6),
            href: None,
        }
    }

    /// Sets an explicit SSR hyperlink target.
    pub fn with_href(mut self, href: impl Into<String>) -> Self {
        self.href = Some(href.into());
        self
    }

    /// Derives outline items from all [`ReaderBlock`]s that carry a non-empty `heading`.
    pub fn from_blocks(blocks: &[ReaderBlock]) -> Vec<Self> {
        blocks
            .iter()
            .filter_map(|b| {
                let heading = b.heading.as_deref().filter(|h| !h.is_empty())?;
                Some(Self {
                    id: b.id.clone(),
                    label: heading.to_owned(),
                    level: b.level.clamp(1, 6),
                    href: b
                        .anchor_href
                        .clone()
                        .or_else(|| Some(format!("#{}", b.id))),
                })
            })
            .collect()
    }
}

/// Discrete navigation or chrome toggle command accepted by [`DocumentReaderState::apply`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DocumentReaderAction {
    /// Jump active focus/selection to the next section or block.
    NextSection,
    /// Jump active focus/selection to the previous section or block.
    PrevSection,
    /// Jump active focus/selection to the first section or block.
    FirstSection,
    /// Jump active focus/selection to the last section or block.
    LastSection,
    /// Toggle visibility of the margin-number gutter rail.
    ToggleMarginRail,
    /// Toggle expansion of the collapsible outline drawer/header.
    ToggleOutline,
}

/// Headless state machine tracking active document section/block, margin-rail visibility,
/// collapsible outline state, and keyboard section jumping.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentReaderState {
    blocks: Vec<ReaderBlock>,
    outline: Vec<OutlineItem>,
    active_id: Option<String>,
    show_margin_rail: bool,
    outline_expanded: bool,
}

impl Default for DocumentReaderState {
    fn default() -> Self {
        Self {
            blocks: Vec::new(),
            outline: Vec::new(),
            active_id: None,
            show_margin_rail: true,
            outline_expanded: false,
        }
    }
}

impl DocumentReaderState {
    /// Creates a reader state from explicit `blocks` and `outline` items.
    pub fn new(blocks: Vec<ReaderBlock>, outline: Vec<OutlineItem>) -> Self {
        let active_id = outline
            .first()
            .map(|o| o.id.clone())
            .or_else(|| blocks.first().map(|b| b.id.clone()));
        Self {
            blocks,
            outline,
            active_id,
            show_margin_rail: true,
            outline_expanded: false,
        }
    }

    /// Creates a reader state from `blocks` and derives the outline automatically from block headings.
    pub fn from_blocks(blocks: Vec<ReaderBlock>) -> Self {
        let outline = OutlineItem::from_blocks(&blocks);
        Self::new(blocks, outline)
    }

    /// Returns all document blocks.
    #[inline]
    pub fn blocks(&self) -> &[ReaderBlock] {
        &self.blocks
    }

    /// Returns all outline entries.
    #[inline]
    pub fn outline(&self) -> &[OutlineItem] {
        &self.outline
    }

    /// Returns the currently active block/section ID, if any (zero allocations).
    #[inline]
    pub fn active_id(&self) -> Option<&str> {
        self.active_id.as_deref()
    }

    /// Returns `true` when `id` is the currently active block/section (zero allocations).
    #[inline]
    pub fn is_active(&self, id: &str) -> bool {
        self.active_id.as_deref() == Some(id)
    }

    /// Looks up a block by exact `id` with zero heap allocations.
    #[inline]
    pub fn block_by_id(&self, id: &str) -> Option<&ReaderBlock> {
        self.blocks.iter().find(|b| b.id == id)
    }

    /// Looks up the zero-based block index for `id` with zero heap allocations.
    #[inline]
    pub fn block_index(&self, id: &str) -> Option<usize> {
        self.blocks.iter().position(|b| b.id == id)
    }

    /// Looks up the zero-based outline index for `id` with zero heap allocations.
    #[inline]
    pub fn outline_index(&self, id: &str) -> Option<usize> {
        self.outline.iter().position(|o| o.id == id)
    }

    /// Borrows the currently active [`ReaderBlock`], if `active_id` matches a block.
    #[inline]
    pub fn active_block(&self) -> Option<&ReaderBlock> {
        let id = self.active_id.as_deref()?;
        self.block_by_id(id)
    }

    /// Returns whether the margin-number gutter rail is visible.
    #[inline]
    pub const fn show_margin_rail(&self) -> bool {
        self.show_margin_rail
    }

    /// Sets visibility of the margin-number gutter rail.
    pub fn set_show_margin_rail(&mut self, show: bool) {
        self.show_margin_rail = show;
    }

    /// Toggles visibility of the margin-number gutter rail, returning the new state.
    pub fn toggle_margin_rail(&mut self) -> bool {
        self.show_margin_rail = !self.show_margin_rail;
        self.show_margin_rail
    }

    /// Returns whether the collapsible mobile outline disclosure is expanded.
    #[inline]
    pub const fn outline_expanded(&self) -> bool {
        self.outline_expanded
    }

    /// Sets expansion state of the collapsible mobile outline disclosure.
    pub fn set_outline_expanded(&mut self, expanded: bool) {
        self.outline_expanded = expanded;
    }

    /// Toggles expansion of the collapsible mobile outline disclosure, returning the new state.
    pub fn toggle_outline(&mut self) -> bool {
        self.outline_expanded = !self.outline_expanded;
        self.outline_expanded
    }

    /// Returns `true` when `id` exists in either `blocks` or `outline`.
    #[inline]
    pub fn contains_id(&self, id: &str) -> bool {
        self.block_index(id).is_some() || self.outline_index(id).is_some()
    }

    /// Sets the active block/section ID when `id` exists in `blocks` or `outline`.
    pub fn set_active(&mut self, id: &str) -> bool {
        if !self.contains_id(id) || self.active_id.as_deref() == Some(id) {
            return false;
        }
        self.active_id = Some(id.to_owned());
        true
    }

    /// Sets or clears the `highlighted` flag on a single block by `id`.
    pub fn set_highlighted(&mut self, id: &str, highlighted: bool) -> bool {
        let Some(block) = self.blocks.iter_mut().find(|b| b.id == id) else {
            return false;
        };
        if block.highlighted == highlighted {
            return false;
        }
        block.highlighted = highlighted;
        true
    }

    /// Clears `highlighted` on every block.
    pub fn clear_highlights(&mut self) {
        for block in &mut self.blocks {
            block.highlighted = false;
        }
    }

    /// Replaces `blocks` while keeping `active_id` intact if it still exists.
    pub fn set_blocks(&mut self, blocks: Vec<ReaderBlock>) {
        self.blocks = blocks;
        self.reconcile_active_id();
    }

    /// Replaces `outline` while keeping `active_id` intact if it still exists.
    pub fn set_outline(&mut self, outline: Vec<OutlineItem>) {
        self.outline = outline;
        self.reconcile_active_id();
    }

    /// Returns `true` if stepping to the next section/block is possible.
    pub fn can_jump_next(&self) -> bool {
        let len = self.nav_len();
        if len == 0 {
            return false;
        }
        match self.current_nav_index() {
            Some(idx) => idx + 1 < len,
            None => true,
        }
    }

    /// Returns `true` if stepping to the previous section/block is possible.
    pub fn can_jump_prev(&self) -> bool {
        let len = self.nav_len();
        if len == 0 {
            return false;
        }
        match self.current_nav_index() {
            Some(idx) => idx > 0,
            None => true,
        }
    }

    /// Advances active selection to the next section (in `outline` if non-empty, otherwise `blocks`).
    pub fn next_section(&mut self) -> Option<&str> {
        let len = self.nav_len();
        if len == 0 {
            return None;
        }
        let next_idx = match self.current_nav_index() {
            Some(idx) if idx + 1 < len => idx + 1,
            Some(_) => return None,
            None => 0,
        };
        self.select_nav_index(next_idx)
    }

    /// Moves active selection to the previous section (in `outline` if non-empty, otherwise `blocks`).
    pub fn prev_section(&mut self) -> Option<&str> {
        let len = self.nav_len();
        if len == 0 {
            return None;
        }
        let prev_idx = match self.current_nav_index() {
            Some(idx) if idx > 0 => idx - 1,
            Some(_) => return None,
            None => len - 1,
        };
        self.select_nav_index(prev_idx)
    }

    /// Jumps active selection to the first section or block.
    pub fn first_section(&mut self) -> Option<&str> {
        if self.nav_len() == 0 {
            return None;
        }
        self.select_nav_index(0)
    }

    /// Jumps active selection to the last section or block.
    pub fn last_section(&mut self) -> Option<&str> {
        let len = self.nav_len();
        if len == 0 {
            return None;
        }
        self.select_nav_index(len - 1)
    }

    /// Applies a [`DocumentReaderAction`], returning `true` when state changed.
    pub fn apply(&mut self, action: DocumentReaderAction) -> bool {
        match action {
            DocumentReaderAction::NextSection => self.next_section().is_some(),
            DocumentReaderAction::PrevSection => self.prev_section().is_some(),
            DocumentReaderAction::FirstSection => self.first_section().is_some(),
            DocumentReaderAction::LastSection => self.last_section().is_some(),
            DocumentReaderAction::ToggleMarginRail => {
                self.toggle_margin_rail();
                true
            }
            DocumentReaderAction::ToggleOutline => {
                self.toggle_outline();
                true
            }
        }
    }

    fn nav_len(&self) -> usize {
        if !self.outline.is_empty() {
            self.outline.len()
        } else {
            self.blocks.len()
        }
    }

    fn current_nav_index(&self) -> Option<usize> {
        let active = self.active_id.as_deref()?;
        if !self.outline.is_empty() {
            self.outline_index(active)
        } else {
            self.block_index(active)
        }
    }

    fn select_nav_index(&mut self, index: usize) -> Option<&str> {
        let target_id = if !self.outline.is_empty() {
            self.outline.get(index)?.id.clone()
        } else {
            self.blocks.get(index)?.id.clone()
        };
        if self.active_id.as_deref() == Some(target_id.as_str()) {
            return None;
        }
        self.active_id = Some(target_id);
        self.active_id.as_deref()
    }

    fn reconcile_active_id(&mut self) {
        let valid = self
            .active_id
            .as_deref()
            .is_some_and(|id| self.contains_id(id));
        if !valid {
            self.active_id = self
                .outline
                .first()
                .map(|o| o.id.clone())
                .or_else(|| self.blocks.first().map(|b| b.id.clone()));
        }
    }
}

/// Copyable reactive handle owning a [`DocumentReaderState`].
#[derive(Clone, Copy)]
pub struct DocumentReaderHandle {
    state: StoredValue<DocumentReaderState>,
    rev: Signal<u64>,
}

/// Allocates a scope-owned [`DocumentReaderHandle`] initialized with `blocks` and `outline`.
pub fn use_document_reader(
    blocks: Vec<ReaderBlock>,
    outline: Vec<OutlineItem>,
) -> DocumentReaderHandle {
    let resolved_outline = if outline.is_empty() {
        OutlineItem::from_blocks(&blocks)
    } else {
        outline
    };
    DocumentReaderHandle {
        state: StoredValue::new(DocumentReaderState::new(blocks, resolved_outline)),
        rev: Signal::new(0),
    }
}

impl DocumentReaderHandle {
    fn bump(&self) {
        self.rev.set(self.rev.peek().wrapping_add(1));
    }

    /// Subscribes to revisions and borrows the underlying [`DocumentReaderState`].
    pub fn with_state<R>(&self, f: impl FnOnce(&DocumentReaderState) -> R) -> R {
        let _ = self.rev.get();
        self.state.with(f)
    }

    /// Mutates the underlying [`DocumentReaderState`] and notifies subscribers.
    pub fn with_state_mut<R>(&self, f: impl FnOnce(&mut DocumentReaderState) -> R) -> R {
        let out = self.state.with_mut(f);
        self.bump();
        out
    }

    /// Returns a cloned snapshot of all blocks.
    pub fn blocks(&self) -> Vec<ReaderBlock> {
        self.with_state(|s| s.blocks().to_vec())
    }

    /// Returns a cloned snapshot of all outline items.
    pub fn outline(&self) -> Vec<OutlineItem> {
        self.with_state(|s| s.outline().to_vec())
    }

    /// Returns the currently active block/section ID.
    pub fn active_id(&self) -> Option<String> {
        self.with_state(|s| s.active_id().map(str::to_owned))
    }

    /// Sets the active block/section ID, returning `true` when changed.
    pub fn set_active(&self, id: &str) -> bool {
        let changed = self.state.with_mut(|s| s.set_active(id));
        if changed {
            self.bump();
        }
        changed
    }

    /// Returns whether the margin rail is visible.
    pub fn show_margin_rail(&self) -> bool {
        self.with_state(DocumentReaderState::show_margin_rail)
    }

    /// Sets margin rail visibility.
    pub fn set_show_margin_rail(&self, show: bool) {
        self.with_state_mut(|s| s.set_show_margin_rail(show));
    }

    /// Returns whether the mobile outline drawer is expanded.
    pub fn outline_expanded(&self) -> bool {
        self.with_state(DocumentReaderState::outline_expanded)
    }

    /// Sets mobile outline drawer expansion state.
    pub fn set_outline_expanded(&self, expanded: bool) {
        self.with_state_mut(|s| s.set_outline_expanded(expanded));
    }

    /// Replaces the blocks list.
    pub fn set_blocks(&self, blocks: Vec<ReaderBlock>) {
        self.with_state_mut(|s| s.set_blocks(blocks));
    }

    /// Replaces the outline list.
    pub fn set_outline(&self, outline: Vec<OutlineItem>) {
        self.with_state_mut(|s| s.set_outline(outline));
    }

    /// Applies a [`DocumentReaderAction`], returning `true` when state changed.
    pub fn apply(&self, action: DocumentReaderAction) -> bool {
        let changed = self.state.with_mut(|s| s.apply(action));
        if changed {
            self.bump();
        }
        changed
    }
}
