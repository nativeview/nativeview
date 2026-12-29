//! Scripted UI walkthrough & spotlight driver built over [`nativeview_engine::semantics::query::SemanticTree`]
//! locators, with step progression, target-rect spotlight cutouts, keyboard navigation,
//! reduced-motion awareness, route handoff, and missing-target resilience.

mod overlay;

pub use overlay::WalkthroughOverlay;

use std::collections::BTreeMap;

use nativeview_abi::NodeId;
use nativeview_engine::semantics::SemanticStyleOracle;
use nativeview_engine::semantics::query::{RoleQuery, SemanticTree, TextMatch};
use nativeview_reactive::{LocalSignal, untrack};
use nativeview_store::NodeStore;
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::AriaRole;

use crate::route::DocsRoute;

/// Declarative semantic locator resolving a walkthrough target node inside a live [`SemanticTree`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WalkthroughLocator {
    /// Matches the first accessible node with `role` and optional accessible `name`.
    Role {
        /// Target WAI-ARIA role.
        role: AriaRole,
        /// Optional case-insensitive accessible name filter.
        name: Option<String>,
    },
    /// Matches the first accessible control whose computed accessible name matches `label`.
    Label(String),
    /// Matches the first visible text/paragraph node containing `text`.
    Text(String),
    /// Matches a node carrying `test_id` (`TestIdExt::find_by_test_id`).
    TestId(String),
    /// Ordered fallback list: returns the first locator that resolves to a live node.
    AnyOf(Vec<WalkthroughLocator>),
}

impl WalkthroughLocator {
    /// Matches an accessible node by WAI-ARIA role and accessible name.
    #[must_use]
    pub fn role(role: AriaRole, name: impl Into<String>) -> Self {
        Self::Role {
            role,
            name: Some(name.into()),
        }
    }

    /// Matches an accessible node by WAI-ARIA role regardless of name.
    #[must_use]
    pub const fn role_any(role: AriaRole) -> Self {
        Self::Role { role, name: None }
    }

    /// Matches an accessible control by its computed label.
    #[must_use]
    pub fn label(label: impl Into<String>) -> Self {
        Self::Label(label.into())
    }

    /// Matches visible text content.
    #[must_use]
    pub fn text(text: impl Into<String>) -> Self {
        Self::Text(text.into())
    }

    /// Matches a node by explicit `test_id`.
    #[must_use]
    pub fn test_id(id: impl Into<String>) -> Self {
        Self::TestId(id.into())
    }

    /// Resolves this locator against a live [`SemanticTree`].
    #[must_use]
    pub fn resolve_in_tree<O: SemanticStyleOracle>(
        &self,
        tree: &SemanticTree<'_, O>,
    ) -> Option<NodeId> {
        match self {
            Self::Role { role, name } => {
                let mut query = RoleQuery::new(*role);
                if let Some(n) = name.as_deref() {
                    query = query.name(TextMatch::ContainsIgnoreCase(n));
                }
                tree.find_all_by_role(query).into_iter().next()
            }
            Self::Label(label) => tree.find_by_label(TextMatch::ContainsIgnoreCase(label.as_str())),
            Self::Text(text) => tree.find_by_text(TextMatch::ContainsIgnoreCase(text.as_str())),
            Self::TestId(id) => tree.store().find_by_test_id(id),
            Self::AnyOf(candidates) => candidates.iter().find_map(|c| c.resolve_in_tree(tree)),
        }
    }

    /// Convenience helper resolving against a static [`NodeStore`] snapshot via [`SemanticTree::new`].
    #[must_use]
    pub fn resolve_in_store(&self, store: &NodeStore) -> Option<NodeId> {
        self.resolve_in_tree(&SemanticTree::new(store))
    }
}

/// Logical viewport-space rectangle highlighted by the spotlight cutout.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpotlightRect {
    /// Left edge in logical points.
    pub x: f32,
    /// Top edge in logical points.
    pub y: f32,
    /// Width in logical points.
    pub width: f32,
    /// Height in logical points.
    pub height: f32,
}

impl SpotlightRect {
    /// Constructs a spotlight rect in logical viewport points.
    #[must_use]
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self { x, y, width, height }
    }

    /// Returns `true` when all coordinates are finite and dimensions are positive.
    #[must_use]
    pub fn is_valid(self) -> bool {
        self.x.is_finite()
            && self.y.is_finite()
            && self.width.is_finite()
            && self.height.is_finite()
            && self.width > 0.0
            && self.height > 0.0
    }

    /// Expands this rect outward by `padding` on all four edges, clamped to viewport bounds.
    #[must_use]
    pub fn padded_clamped(self, padding: f32, viewport_w: f32, viewport_h: f32) -> Self {
        let pad = padding.max(0.0);
        let x0 = (self.x - pad).clamp(0.0, viewport_w.max(0.0));
        let y0 = (self.y - pad).clamp(0.0, viewport_h.max(0.0));
        let x1 = (self.x + self.width + pad).clamp(x0, viewport_w.max(x0));
        let y1 = (self.y + self.height + pad).clamp(y0, viewport_h.max(y0));
        Self {
            x: x0,
            y: y0,
            width: x1 - x0,
            height: y1 - y0,
        }
    }
}

/// Preferred callout card placement relative to the highlighted target rect.
pub use nativeview_interop::FlyoutEdge as SpotlightPlacement;

/// One scripted step in a [`WalkthroughDriver`] tour.
#[derive(Debug, Clone, PartialEq)]
pub struct WalkthroughStep {
    /// Stable step identifier.
    pub id: String,
    /// Step title displayed in the spotlight callout card.
    pub title: String,
    /// Concise guidance copy for this step.
    pub body: String,
    /// Semantic locator finding the highlighted UI element.
    pub locator: WalkthroughLocator,
    /// Optional docs route to navigate to when entering this step.
    pub route: Option<DocsRoute>,
    /// Preferred popover placement relative to the target rect.
    pub placement: SpotlightPlacement,
    /// Spotlight cutout padding around the target bounds (default `8.0` pt).
    pub padding: f32,
    /// Corner radius of the spotlight highlight ring (default `8.0` pt).
    pub radius: f32,
    /// When `true`, advancing automatically skips this step if its target node is confirmed missing.
    pub skip_if_missing: bool,
    /// When `true`, pointer events inside the spotlight hole pass through to the target control.
    pub allow_target_interaction: bool,
}

impl WalkthroughStep {
    /// Creates a new walkthrough step targeting `locator`.
    #[must_use]
    pub fn new(
        id: impl Into<String>,
        title: impl Into<String>,
        body: impl Into<String>,
        locator: WalkthroughLocator,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            body: body.into(),
            locator,
            route: None,
            placement: SpotlightPlacement::Auto,
            padding: 8.0,
            radius: 8.0,
            skip_if_missing: false,
            allow_target_interaction: false,
        }
    }

    /// Associates a route to navigate to when this step becomes active.
    #[must_use]
    pub fn with_route(mut self, route: impl Into<DocsRoute>) -> Self {
        self.route = Some(route.into());
        self
    }

    /// Sets the preferred callout placement.
    #[must_use]
    pub const fn with_placement(mut self, placement: SpotlightPlacement) -> Self {
        self.placement = placement;
        self
    }

    /// Sets spotlight cutout padding in logical points.
    #[must_use]
    pub const fn with_padding(mut self, padding: f32) -> Self {
        self.padding = padding;
        self
    }

    /// Configures whether this step should be skipped automatically when its target is missing.
    #[must_use]
    pub const fn skip_if_missing(mut self, skip: bool) -> Self {
        self.skip_if_missing = skip;
        self
    }

    /// Allows clicks inside the spotlight cutout to reach the highlighted control.
    #[must_use]
    pub const fn allow_target_interaction(mut self, allow: bool) -> Self {
        self.allow_target_interaction = allow;
        self
    }
}

/// Resolution state of one walkthrough step's semantic target.
#[derive(Debug, Clone, Copy, PartialEq)]
enum TargetResolution {
    /// Target was found (`node` and/or measured `rect`).
    Found {
        node: Option<NodeId>,
        rect: Option<SpotlightRect>,
    },
    /// Target was explicitly checked against the live tree and confirmed absent.
    ConfirmedMissing,
}

/// Pure, deterministic state machine driving a scripted walkthrough & spotlight tour.
#[derive(Debug, Clone, PartialEq)]
pub struct WalkthroughDriver {
    steps: Vec<WalkthroughStep>,
    active: bool,
    step_index: usize,
    active_route: Option<DocsRoute>,
    resolved_targets: BTreeMap<String, TargetResolution>,
}

impl WalkthroughDriver {
    /// Creates a stopped walkthrough driver with `steps`.
    #[must_use]
    pub fn new(steps: Vec<WalkthroughStep>) -> Self {
        Self {
            steps,
            active: false,
            step_index: 0,
            active_route: None,
            resolved_targets: BTreeMap::new(),
        }
    }

    /// Updates the current route observed by the walkthrough, invalidating stale target
    /// measurements whenever the route changes so steps on other routes are never prematurely
    /// marked missing.
    pub fn set_active_route(&mut self, route: Option<DocsRoute>) {
        if self.active_route != route {
            self.active_route = route;
            self.resolved_targets.clear();
        }
    }

    /// Returns all configured walkthrough steps.
    #[must_use]
    pub fn steps(&self) -> &[WalkthroughStep] {
        &self.steps
    }

    /// Returns `true` while the walkthrough overlay is active.
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.active
    }

    /// Zero-based index of the current step.
    #[must_use]
    pub const fn step_index(&self) -> usize {
        self.step_index
    }

    /// Total number of steps in the walkthrough.
    #[must_use]
    pub fn step_count(&self) -> usize {
        self.steps.len()
    }

    /// Currently active step (`None` when stopped or empty).
    #[must_use]
    pub fn current_step(&self) -> Option<&WalkthroughStep> {
        self.active.then(|| self.steps.get(self.step_index)).flatten()
    }

    /// Starts the walkthrough at step `0` (no-op if `steps` is empty).
    ///
    /// Unresolved steps are NOT skipped until a semantic-tree measurement confirms them missing.
    pub fn start(&mut self) -> bool {
        if self.steps.is_empty() {
            self.active = false;
            return false;
        }
        self.active = true;
        self.step_index = 0;
        self.advance_past_missing_forward();
        self.active
    }

    /// Dismisses the walkthrough cleanly.
    pub fn stop(&mut self) {
        self.active = false;
    }

    /// Jumps directly to `index` (clamped to valid step range) and activates the tour.
    pub fn go_to(&mut self, index: usize) -> bool {
        if self.steps.is_empty() {
            return false;
        }
        self.active = true;
        self.step_index = index.min(self.steps.len() - 1);
        true
    }

    /// Advances to the next step; stops cleanly when already on the final step.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> bool {
        if !self.active || self.steps.is_empty() {
            return false;
        }
        if self.step_index + 1 >= self.steps.len() {
            self.active = false;
            return false;
        }
        self.step_index += 1;
        true
    }

    /// Steps backward to the previous step (clamps at step `0`).
    pub fn prev(&mut self) -> bool {
        if !self.active || self.step_index == 0 {
            return false;
        }
        self.step_index -= 1;
        true
    }

    /// Reports a measured viewport-space rect for `step_id` (or marks it confirmed-missing when
    /// `rect` is `None` and no semantic node is present).
    pub fn set_target_rect(&mut self, step_id: impl Into<String>, rect: Option<SpotlightRect>) {
        let valid = rect.filter(|r| r.is_valid());
        let id = step_id.into();
        let existing_node = match self.resolved_targets.get(&id) {
            Some(TargetResolution::Found { node, .. }) => *node,
            _ => None,
        };
        if valid.is_some() || existing_node.is_some() {
            self.resolved_targets.insert(
                id,
                TargetResolution::Found {
                    node: existing_node,
                    rect: valid,
                },
            );
        } else {
            self.resolved_targets.insert(id, TargetResolution::ConfirmedMissing);
        }
    }

    /// Marks `step_id` as confirmed missing from the rendered tree.
    pub fn mark_target_missing(&mut self, step_id: impl Into<String>) {
        self.resolved_targets
            .insert(step_id.into(), TargetResolution::ConfirmedMissing);
        if self.active {
            self.advance_past_missing_forward();
        }
    }

    /// Resolves every step eligible on the current route against `tree` and measures its viewport
    /// rect via `rect_for_node`. Steps scoped to a different route remain unresolved until that
    /// route becomes active.
    pub fn sync_from_semantic_tree<O: SemanticStyleOracle>(
        &mut self,
        tree: &SemanticTree<'_, O>,
        rect_for_node: impl FnMut(NodeId) -> Option<SpotlightRect>,
    ) {
        let route = self.active_route.clone();
        self.sync_from_semantic_tree_for_route(route.as_ref(), tree, rect_for_node);
    }

    /// Route-scoped semantic-tree sync: updates `active_route` and only resolves or marks missing
    /// steps whose `step.route` is either `None` or matches `current_route`.
    pub fn sync_from_semantic_tree_for_route<O: SemanticStyleOracle>(
        &mut self,
        current_route: Option<&DocsRoute>,
        tree: &SemanticTree<'_, O>,
        mut rect_for_node: impl FnMut(NodeId) -> Option<SpotlightRect>,
    ) {
        if self.active_route.as_ref() != current_route {
            self.active_route = current_route.cloned();
            self.resolved_targets.clear();
        }
        for step in &self.steps {
            let route_matches = match (&step.route, current_route) {
                (None, _) => true,
                (Some(sr), Some(cr)) => sr == cr,
                (Some(_), None) => false,
            };
            if !route_matches {
                self.resolved_targets.remove(&step.id);
                continue;
            }
            let node = step.locator.resolve_in_tree(tree);
            let rect = node.and_then(&mut rect_for_node).filter(|r| r.is_valid());
            let status = if node.is_some() || rect.is_some() {
                TargetResolution::Found { node, rect }
            } else {
                TargetResolution::ConfirmedMissing
            };
            self.resolved_targets.insert(step.id.clone(), status);
        }
        if self.active {
            self.advance_past_missing_forward();
        }
    }

    fn is_confirmed_missing(&self, step_id: &str) -> bool {
        matches!(
            self.resolved_targets.get(step_id),
            Some(TargetResolution::ConfirmedMissing)
        )
    }

    /// Advances forward skipping steps marked `skip_if_missing` that are *confirmed missing*.
    /// Steps that have not yet been measured stay eligible until synced.
    pub fn advance_past_missing_forward(&mut self) {
        while self.active && self.step_index < self.steps.len() {
            let step = &self.steps[self.step_index];
            if !step.skip_if_missing || !self.is_confirmed_missing(&step.id) {
                return;
            }
            if self.step_index + 1 >= self.steps.len() {
                self.active = false;
                return;
            }
            self.step_index += 1;
        }
    }

    /// Advances to the next non-skipped step (honoring `skip_if_missing` on confirmed-missing targets).
    pub fn next_resilient(&mut self) -> bool {
        if !self.next() {
            return false;
        }
        self.advance_past_missing_forward();
        self.active
    }

    /// Moves backward to the previous non-skipped step (honoring `skip_if_missing`).
    pub fn prev_resilient(&mut self) -> bool {
        if !self.active || self.step_index == 0 {
            return false;
        }
        let mut idx = self.step_index;
        while idx > 0 {
            idx -= 1;
            let step = &self.steps[idx];
            if !step.skip_if_missing || !self.is_confirmed_missing(&step.id) {
                self.step_index = idx;
                return true;
            }
        }
        false
    }

    /// Resolved target [`NodeId`] of the currently active step, if found.
    #[must_use]
    pub fn active_target_node(&self) -> Option<NodeId> {
        let step = self.current_step()?;
        match self.resolved_targets.get(&step.id)? {
            TargetResolution::Found { node, .. } => *node,
            TargetResolution::ConfirmedMissing => None,
        }
    }

    /// Resolved viewport [`SpotlightRect`] of the currently active step, if available and valid.
    #[must_use]
    pub fn active_target_rect(&self) -> Option<SpotlightRect> {
        let step = self.current_step()?;
        match self.resolved_targets.get(&step.id)? {
            TargetResolution::Found { rect, .. } => *rect,
            TargetResolution::ConfirmedMissing => None,
        }
    }
}

/// `Copy` reactive handle wrapping a [`WalkthroughDriver`] in the current reactive scope.
#[derive(Clone, Copy)]
pub struct WalkthroughHandle {
    driver: LocalSignal<WalkthroughDriver>,
}

impl PartialEq for WalkthroughHandle {
    fn eq(&self, other: &Self) -> bool {
        self.driver == other.driver
    }
}

impl Eq for WalkthroughHandle {}

/// Allocates a [`WalkthroughHandle`] in the current reactive scope initialized with `steps`.
#[must_use]
pub fn use_walkthrough(steps: Vec<WalkthroughStep>) -> WalkthroughHandle {
    WalkthroughHandle {
        driver: LocalSignal::new(WalkthroughDriver::new(steps)),
    }
}

impl WalkthroughHandle {
    /// Returns `true` when the walkthrough is active.
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.driver.with(WalkthroughDriver::is_active)
    }

    /// Reads a snapshot of the driver reactively.
    #[must_use]
    pub fn snapshot(&self) -> WalkthroughDriver {
        self.driver.get()
    }

    /// Starts the walkthrough at step `0`.
    pub fn start(&self) {
        self.driver.with_mut(|d| {
            let _ = d.start();
        });
    }

    /// Stops/dismisses the walkthrough.
    pub fn stop(&self) {
        self.driver.with_mut(WalkthroughDriver::stop);
    }

    /// Advances to the next available step (finishing after the last step).
    pub fn next(&self) {
        self.driver.with_mut(|d| {
            let _ = d.next_resilient();
        });
    }

    /// Moves back to the previous available step.
    pub fn prev(&self) {
        self.driver.with_mut(|d| {
            let _ = d.prev_resilient();
        });
    }

    /// Jumps to step `index`.
    pub fn go_to(&self, index: usize) {
        self.driver.with_mut(|d| {
            let _ = d.go_to(index);
        });
    }

    /// Reports a target rect for `step_id`.
    pub fn set_target_rect(&self, step_id: impl Into<String>, rect: Option<SpotlightRect>) {
        let id = step_id.into();
        self.driver.with_mut(|d| d.set_target_rect(id, rect));
    }

    /// Marks `step_id` as confirmed missing.
    pub fn mark_target_missing(&self, step_id: impl Into<String>) {
        let id = step_id.into();
        self.driver.with_mut(|d| d.mark_target_missing(id));
    }

    /// Updates the active route observed by the walkthrough, invalidating stale measurements.
    ///
    /// Skips mutation when `route` already matches to prevent reactive self-invalidation loops.
    pub fn set_active_route(&self, route: Option<DocsRoute>) {
        let unchanged = untrack(|| self.driver.with(|d| d.active_route == route));
        if unchanged {
            return;
        }
        self.driver.with_mut(|d| d.set_active_route(route));
    }

    /// Synchronizes all step locators against `tree` and `rect_for_node`.
    pub fn sync_from_semantic_tree<O: SemanticStyleOracle>(
        &self,
        tree: &SemanticTree<'_, O>,
        rect_for_node: impl FnMut(NodeId) -> Option<SpotlightRect>,
    ) {
        self.driver
            .with_mut(|d| d.sync_from_semantic_tree(tree, rect_for_node));
    }

    /// Route-scoped semantic-tree sync for multi-route walkthroughs.
    pub fn sync_from_semantic_tree_for_route<O: SemanticStyleOracle>(
        &self,
        current_route: Option<&DocsRoute>,
        tree: &SemanticTree<'_, O>,
        rect_for_node: impl FnMut(NodeId) -> Option<SpotlightRect>,
    ) {
        self.driver
            .with_mut(|d| d.sync_from_semantic_tree_for_route(current_route, tree, rect_for_node));
    }
}
