//! Pure, deterministic state machine for [`super::VersionTimeline`].

/// Lifecycle status of a dated revision stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum RevisionStatus {
    /// Superseded revision from an earlier point in time.
    Historical,
    /// Currently active revision.
    #[default]
    Active,
    /// Scheduled future revision not yet in effect.
    Upcoming,
    /// Revision whose effective status or date is unknown.
    Unknown,
}

impl RevisionStatus {
    /// Lowercase canonical identifier suitable for `data-*` attributes.
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Historical => "historical",
            Self::Active => "active",
            Self::Upcoming => "upcoming",
            Self::Unknown => "unknown",
        }
    }

    /// Short human-readable status label.
    #[inline]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Historical => "Historical",
            Self::Active => "Active",
            Self::Upcoming => "Upcoming",
            Self::Unknown => "Unknown",
        }
    }
}

/// One stop along a dated revision timeline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevisionStop {
    /// Stable unique identifier for this revision.
    pub id: String,
    /// Short display label (e.g. `"v2.4"`, `"2026-01-01"`).
    pub label: String,
    /// Inclusive start date in ISO-8601 `YYYY-MM-DD` format (empty when unknown).
    pub date_iso: String,
    /// Optional inclusive end date in ISO-8601 `YYYY-MM-DD` format (`None` for open-ended).
    pub end_date_iso: Option<String>,
    /// Lifecycle status of this revision.
    pub status: RevisionStatus,
    /// Optional short pill badge text (e.g. `"Current"`, `"LTS"`, `"Draft"`).
    pub badge: Option<String>,
    /// Optional one-line summary of changes introduced in this revision.
    pub summary: Option<String>,
    /// Optional navigation URL enabling zero-JS SSR links when the `linking` feature is enabled.
    pub href: Option<String>,
}

impl RevisionStop {
    /// Creates an active [`RevisionStop`] with `id`, `label`, and `date_iso`.
    pub fn new(
        id: impl Into<String>,
        label: impl Into<String>,
        date_iso: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            date_iso: date_iso.into(),
            end_date_iso: None,
            status: RevisionStatus::Active,
            badge: None,
            summary: None,
            href: None,
        }
    }

    /// Sets the inclusive end date (`YYYY-MM-DD`).
    pub fn with_end_date(mut self, end_date_iso: impl Into<String>) -> Self {
        self.end_date_iso = Some(end_date_iso.into());
        self
    }

    /// Sets the [`RevisionStatus`].
    pub const fn with_status(mut self, status: RevisionStatus) -> Self {
        self.status = status;
        self
    }

    /// Sets an optional badge string.
    pub fn with_badge(mut self, badge: impl Into<String>) -> Self {
        self.badge = Some(badge.into());
        self
    }

    /// Sets an optional summary string.
    pub fn with_summary(mut self, summary: impl Into<String>) -> Self {
        self.summary = Some(summary.into());
        self
    }

    /// Sets an optional navigation URL for zero-JS SSR fallback.
    pub fn with_href(mut self, href: impl Into<String>) -> Self {
        self.href = Some(href.into());
        self
    }
}

/// Selection mode of [`VersionTimelineState`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum VersionTimelineMode {
    /// Inspect one revision at a time.
    #[default]
    Single,
    /// Compare a baseline revision against a target revision.
    Compare,
}

/// Discrete navigation or mode command accepted by [`VersionTimelineState::apply`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VersionTimelineAction {
    /// Step backward to the preceding revision.
    Prev,
    /// Step forward to the following revision.
    Next,
    /// Jump to the first revision.
    First,
    /// Jump to the last revision.
    Last,
    /// Toggle between [`VersionTimelineMode::Single`] and [`VersionTimelineMode::Compare`].
    ToggleCompare,
    /// Select the revision at the given zero-based index.
    Select(usize),
    /// Swap the baseline and target revisions while in [`VersionTimelineMode::Compare`].
    SwapCompare,
}

/// Parses a strict ISO-8601 calendar date (`YYYY-MM-DD`) into `(year, month, day)` with zero heap
/// allocations, delegating proleptic Gregorian calendar validation to
/// [`nativeview_i18n::days_in_month`] while enforcing exact 10-byte `YYYY-MM-DD` syntax.
#[inline]
pub fn parse_iso_date(raw: &str) -> Option<(i32, u8, u8)> {
    let b = raw.trim().as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let y = parse_digits_u32(&b[0..4])? as i32;
    let m = parse_digits_u32(&b[5..7])? as u8;
    let d = parse_digits_u32(&b[8..10])? as u8;
    let max_day = nativeview_i18n::days_in_month(y, m);
    if max_day == 0 || d == 0 || d > max_day {
        return None;
    }
    Some((y, m, d))
}

#[inline]
fn parse_digits_u32(slice: &[u8]) -> Option<u32> {
    let mut acc = 0u32;
    for &byte in slice {
        if !byte.is_ascii_digit() {
            return None;
        }
        acc = acc * 10 + u32::from(byte - b'0');
    }
    Some(acc)
}

/// Pure, deterministic state machine managing ordered revision stops, active/comparison selection,
/// keyboard stepping, and zero-allocation validity-range resolution.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VersionTimelineState {
    stops: Vec<RevisionStop>,
    selected_index: Option<usize>,
    compare_index: Option<usize>,
    mode: VersionTimelineMode,
}

impl VersionTimelineState {
    /// Creates a timeline preserving the supplied stop order, selecting the first
    /// [`RevisionStatus::Active`] stop (or the last stop when none is marked active).
    pub fn new(stops: Vec<RevisionStop>) -> Self {
        let selected_index = default_selected_index(&stops);
        Self {
            stops,
            selected_index,
            compare_index: None,
            mode: VersionTimelineMode::Single,
        }
    }

    /// Creates a timeline sorted stably in ascending chronological order by valid ISO start date,
    /// placing stops with unknown/unparseable dates at the end.
    pub fn chronological(mut stops: Vec<RevisionStop>) -> Self {
        stops.sort_by_key(|stop| match parse_iso_date(&stop.date_iso) {
            Some(date) => (0u8, date),
            None => (1u8, (i32::MAX, u8::MAX, u8::MAX)),
        });
        Self::new(stops)
    }

    /// Replaces the stops while preserving active/compare selection by stop `id` when possible.
    pub fn set_stops(&mut self, stops: Vec<RevisionStop>) {
        let prev_sel_id = self.selected_stop().map(|s| s.id.clone());
        let prev_cmp_id = self.compare_stop().map(|s| s.id.clone());
        self.stops = stops;
        self.selected_index = prev_sel_id
            .as_deref()
            .and_then(|id| self.index_of_id(id))
            .or_else(|| default_selected_index(&self.stops));
        if self.stops.len() < 2 {
            self.mode = VersionTimelineMode::Single;
            self.compare_index = None;
            return;
        }
        if self.mode == VersionTimelineMode::Compare {
            let candidate = prev_cmp_id
                .as_deref()
                .and_then(|id| self.index_of_id(id))
                .filter(|&idx| Some(idx) != self.selected_index);
            self.compare_index = candidate.or_else(|| self.fallback_compare_index());
        } else {
            self.compare_index = None;
        }
    }

    /// Returns all revision stops in timeline order.
    #[inline]
    pub fn stops(&self) -> &[RevisionStop] {
        &self.stops
    }

    /// Returns the number of stops.
    #[inline]
    pub fn len(&self) -> usize {
        self.stops.len()
    }

    /// Returns `true` when no revision stops exist.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.stops.is_empty()
    }

    /// Returns the active [`VersionTimelineMode`].
    #[inline]
    pub const fn mode(&self) -> VersionTimelineMode {
        self.mode
    }

    /// Returns the currently selected active stop index.
    #[inline]
    pub const fn selected_index(&self) -> Option<usize> {
        self.selected_index
    }

    /// Returns the comparison baseline stop index when in [`VersionTimelineMode::Compare`].
    #[inline]
    pub const fn compare_index(&self) -> Option<usize> {
        self.compare_index
    }

    /// Borrows the currently selected revision stop (zero allocations).
    #[inline]
    pub fn selected_stop(&self) -> Option<&RevisionStop> {
        self.selected_index.and_then(|i| self.stops.get(i))
    }

    /// Borrows the comparison baseline revision stop (zero allocations).
    #[inline]
    pub fn compare_stop(&self) -> Option<&RevisionStop> {
        self.compare_index.and_then(|i| self.stops.get(i))
    }

    /// Finds a stop index by exact `id` without allocating.
    #[inline]
    pub fn index_of_id(&self, id: &str) -> Option<usize> {
        self.stops.iter().position(|s| s.id == id)
    }

    /// Resolves the active revision stop covering `iso_date` (`YYYY-MM-DD`) with zero heap
    /// allocations.
    ///
    /// A stop covers `iso_date` when its valid `date_iso <= iso_date` and either `end_date_iso`
    /// is `None` (open-ended) or `iso_date <= end_date_iso` (with `end_date_iso >= date_iso`).
    /// When multiple stops match, the latest stop in timeline order wins.
    pub fn stop_at_date(&self, iso_date: &str) -> Option<usize> {
        let query = parse_iso_date(iso_date)?;
        let mut best: Option<usize> = None;
        for (idx, stop) in self.stops.iter().enumerate() {
            let Some(start) = parse_iso_date(&stop.date_iso) else {
                continue;
            };
            if query < start {
                continue;
            }
            if let Some(ref end_raw) = stop.end_date_iso {
                let Some(end) = parse_iso_date(end_raw) else {
                    continue;
                };
                if end < start || query > end {
                    continue;
                }
            }
            best = Some(idx);
        }
        best
    }

    /// Returns the chronologically ordered `(earlier, later)` pair in `Compare` mode (`earlier < later`).
    #[inline]
    pub fn ordered_compare_pair(&self) -> Option<(usize, usize)> {
        if self.mode != VersionTimelineMode::Compare {
            return None;
        }
        let (a, b) = (self.compare_index?, self.selected_index?);
        if a == b || a >= self.stops.len() || b >= self.stops.len() {
            return None;
        }
        Some(if a < b { (a, b) } else { (b, a) })
    }

    /// Returns the directional `(baseline, target)` pair in `Compare` mode (preserving explicit
    /// reversals triggered via [`Self::swap_compare`]).
    #[inline]
    pub fn raw_compare_pair(&self) -> Option<(usize, usize)> {
        if self.mode != VersionTimelineMode::Compare {
            return None;
        }
        let (a, b) = (self.compare_index?, self.selected_index?);
        if a == b || a >= self.stops.len() || b >= self.stops.len() {
            return None;
        }
        Some((a, b))
    }

    /// Returns `true` when `idx` lies strictly between the two endpoints in `Compare` mode.
    #[inline]
    pub fn is_in_compare_span(&self, idx: usize) -> bool {
        self.ordered_compare_pair()
            .is_some_and(|(lo, hi)| idx > lo && idx < hi)
    }

    /// Returns `true` when stepping backward is possible.
    #[inline]
    pub fn can_step_prev(&self) -> bool {
        self.selected_index.is_some_and(|i| i > 0)
    }

    /// Returns `true` when stepping forward is possible.
    #[inline]
    pub fn can_step_next(&self) -> bool {
        self.selected_index
            .is_some_and(|i| i + 1 < self.stops.len())
    }

    /// Returns `true` when the timeline has at least two stops to compare.
    #[inline]
    pub fn can_compare(&self) -> bool {
        self.stops.len() >= 2
    }

    /// Selects stop `index` as the active target stop. In `Compare` mode, picking the current
    /// baseline stop swaps baseline and target so the compared pair always stays distinct.
    pub fn select(&mut self, index: usize) -> bool {
        if index >= self.stops.len() || self.selected_index == Some(index) {
            return false;
        }
        if self.mode == VersionTimelineMode::Compare && self.compare_index == Some(index) {
            self.compare_index = self.selected_index;
        }
        self.selected_index = Some(index);
        true
    }

    /// Sets the comparison baseline stop directly, entering `Compare` mode when at least two
    /// stops exist. Picking the currently selected target swaps baseline and target if already
    /// comparing.
    pub fn select_compare(&mut self, index: usize) -> bool {
        if index >= self.stops.len() || self.stops.len() < 2 {
            return false;
        }
        if self.selected_index == Some(index) {
            return self.swap_compare();
        }
        let changed =
            self.mode != VersionTimelineMode::Compare || self.compare_index != Some(index);
        self.mode = VersionTimelineMode::Compare;
        self.compare_index = Some(index);
        if self.selected_index.is_none() {
            self.selected_index = self.fallback_target_excluding(index);
        }
        changed
    }

    /// Switches between [`VersionTimelineMode::Single`] and [`VersionTimelineMode::Compare`].
    pub fn set_mode(&mut self, mode: VersionTimelineMode) -> bool {
        if self.mode == mode {
            return false;
        }
        match mode {
            VersionTimelineMode::Single => {
                self.mode = VersionTimelineMode::Single;
                self.compare_index = None;
                true
            }
            VersionTimelineMode::Compare => {
                if self.stops.len() < 2 {
                    return false;
                }
                if self.selected_index.is_none() {
                    self.selected_index = default_selected_index(&self.stops);
                }
                self.compare_index = self.fallback_compare_index();
                if self.compare_index.is_some() {
                    self.mode = VersionTimelineMode::Compare;
                    true
                } else {
                    false
                }
            }
        }
    }

    /// Toggles between `Single` and `Compare` modes.
    pub fn toggle_compare(&mut self) -> bool {
        let next = match self.mode {
            VersionTimelineMode::Single => VersionTimelineMode::Compare,
            VersionTimelineMode::Compare => VersionTimelineMode::Single,
        };
        self.set_mode(next)
    }

    /// Swaps baseline (`compare_index`) and target (`selected_index`) in `Compare` mode.
    pub fn swap_compare(&mut self) -> bool {
        if self.mode != VersionTimelineMode::Compare {
            return false;
        }
        if let (Some(cmp), Some(sel)) = (self.compare_index, self.selected_index)
            && cmp != sel
        {
            self.compare_index = Some(sel);
            self.selected_index = Some(cmp);
            return true;
        }
        false
    }

    /// Normalizes a `Compare` pair into ascending chronological order (`compare_index < selected_index`).
    pub fn normalize_compare_order(&mut self) -> bool {
        if self.mode != VersionTimelineMode::Compare {
            return false;
        }
        if let (Some(cmp), Some(sel)) = (self.compare_index, self.selected_index)
            && cmp > sel
        {
            self.compare_index = Some(sel);
            self.selected_index = Some(cmp);
            return true;
        }
        false
    }

    /// Steps active selection backward by one stop.
    pub fn step_prev(&mut self) -> bool {
        self.selected_index
            .filter(|&cur| cur > 0)
            .is_some_and(|cur| self.select(cur - 1))
    }

    /// Steps active selection forward by one stop.
    pub fn step_next(&mut self) -> bool {
        self.selected_index
            .filter(|&cur| cur + 1 < self.stops.len())
            .is_some_and(|cur| self.select(cur + 1))
    }

    /// Jumps active selection to the first stop.
    pub fn jump_first(&mut self) -> bool {
        !self.stops.is_empty() && self.select(0)
    }

    /// Jumps active selection to the last stop.
    pub fn jump_last(&mut self) -> bool {
        !self.stops.is_empty() && self.select(self.stops.len() - 1)
    }

    /// Applies a [`VersionTimelineAction`], returning `true` when state changed.
    pub fn apply(&mut self, action: VersionTimelineAction) -> bool {
        match action {
            VersionTimelineAction::Prev => self.step_prev(),
            VersionTimelineAction::Next => self.step_next(),
            VersionTimelineAction::First => self.jump_first(),
            VersionTimelineAction::Last => self.jump_last(),
            VersionTimelineAction::ToggleCompare => self.toggle_compare(),
            VersionTimelineAction::Select(idx) => self.select(idx),
            VersionTimelineAction::SwapCompare => self.swap_compare(),
        }
    }

    /// Translates standard horizontal tablist navigation keys (`ArrowLeft`, `ArrowRight`, `Home`,
    /// `End`) into a [`VersionTimelineAction`] honoring `rtl` layout direction, and applies it.
    pub fn handle_key(&mut self, key: &str, rtl: bool) -> Option<VersionTimelineAction> {
        let action = match key {
            "ArrowLeft" => {
                if rtl {
                    VersionTimelineAction::Next
                } else {
                    VersionTimelineAction::Prev
                }
            }
            "ArrowRight" => {
                if rtl {
                    VersionTimelineAction::Prev
                } else {
                    VersionTimelineAction::Next
                }
            }
            "Home" => VersionTimelineAction::First,
            "End" => VersionTimelineAction::Last,
            _ => return None,
        };
        self.apply(action).then_some(action)
    }

    fn fallback_compare_index(&self) -> Option<usize> {
        let sel = self.selected_index?;
        if sel > 0 {
            Some(sel - 1)
        } else if sel + 1 < self.stops.len() {
            Some(sel + 1)
        } else {
            None
        }
    }

    fn fallback_target_excluding(&self, excluded: usize) -> Option<usize> {
        if excluded + 1 < self.stops.len() {
            Some(excluded + 1)
        } else if excluded > 0 {
            Some(excluded - 1)
        } else {
            None
        }
    }
}

fn default_selected_index(stops: &[RevisionStop]) -> Option<usize> {
    if stops.is_empty() {
        return None;
    }
    stops
        .iter()
        .position(|s| s.status == RevisionStatus::Active)
        .or_else(|| Some(stops.len() - 1))
}
