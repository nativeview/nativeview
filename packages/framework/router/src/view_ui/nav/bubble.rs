//! Cycle-safe hierarchical navigator action bubbling (`Child Stack -> Parent Tab -> Drawer ->
//! Root Modal Stack`) across arbitrarily nested navigators of heterogeneous route types.

use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use nativeview_reactive::{provide_context_in_scope, try_use_context, ScopeId};

/// Hard cap on nested navigator bubbling hops to guarantee bounded O(1) work and prevent loops.
pub const MAX_NAVIGATOR_BUBBLE_DEPTH: usize = 16;

static NEXT_NAVIGATOR_NODE_ID: AtomicU64 = AtomicU64::new(1);

/// Role of a navigator participating in hierarchical action bubbling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NavigatorKind {
    /// Stack router ([`crate::RouterProvider`]).
    Stack,
    /// Multi-tab router ([`crate::Tabs`]).
    Tabs,
    /// Drawer or slide-over panel overlay.
    Drawer,
    /// Multi-column [`crate::NavigationSplitView`] container.
    Split,
    /// Modal overlay host.
    Modal,
}

/// Internal per-level outcome during bubbling traversal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BubbleOutcome {
    /// This navigator handled the action.
    Handled,
    /// A [`crate::use_leave_guard`] held the transition; stop bubbling immediately.
    Held,
    /// A synchronous navigation guard blocked or forbade the matched transition; stop bubbling.
    Blocked,
    /// This navigator is at root / unmatched; bubble to enclosing parent navigator.
    PassThrough,
}

/// Final outcome returned to callers invoking [`BubbleNavigator::go_back`] or
/// [`BubbleNavigator::navigate_uri`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BubbleResult {
    /// An enclosing navigator handled the action.
    Handled,
    /// A leave guard held the transition (do not bubble further).
    Held,
    /// A synchronous guard blocked or forbade the matched transition (do not bubble further).
    Blocked,
    /// No navigator in the hierarchy could handle the action.
    Unhandled,
}

/// Type-erased node in the enclosing navigator hierarchy.
pub(crate) struct NavigatorNode {
    id: u64,
    kind: NavigatorKind,
    can_go_back: Rc<dyn Fn() -> bool>,
    try_back: Rc<dyn Fn() -> BubbleOutcome>,
    try_navigate_uri: Rc<dyn Fn(&str) -> BubbleOutcome>,
    parent: Option<Rc<NavigatorNode>>,
}

impl NavigatorNode {
    pub(crate) fn register_in_scope(
        scope: ScopeId,
        kind: NavigatorKind,
        can_go_back: impl Fn() -> bool + 'static,
        try_back: impl Fn() -> BubbleOutcome + 'static,
        try_navigate_uri: impl Fn(&str) -> BubbleOutcome + 'static,
    ) -> Rc<Self> {
        let parent = try_use_context::<Rc<NavigatorNode>>();
        let node = Rc::new(Self {
            id: NEXT_NAVIGATOR_NODE_ID.fetch_add(1, Ordering::Relaxed),
            kind,
            can_go_back: Rc::new(can_go_back),
            try_back: Rc::new(try_back),
            try_navigate_uri: Rc::new(try_navigate_uri),
            parent,
        });
        provide_context_in_scope(scope, Rc::clone(&node));
        node
    }

    /// Returns this node's role kind.
    #[inline]
    pub(crate) const fn kind(&self) -> NavigatorKind {
        self.kind
    }

    /// Returns `true` if this navigator or any ancestor (bounded & cycle-safe) can go back.
    pub(crate) fn can_go_back_chain(&self) -> bool {
        let mut visited = [0u64; MAX_NAVIGATOR_BUBBLE_DEPTH];
        let mut count = 0usize;
        let mut cur: Option<&NavigatorNode> = Some(self);
        while let Some(node) = cur {
            if count >= MAX_NAVIGATOR_BUBBLE_DEPTH || visited[..count].contains(&node.id) {
                break;
            }
            visited[count] = node.id;
            count += 1;
            if (node.can_go_back)() {
                return true;
            }
            cur = node.parent.as_deref();
        }
        false
    }

    /// Attempts `go_back` starting from `self` and bubbling upward through parents when at root.
    pub(crate) fn go_back_chain(&self) -> BubbleResult {
        self.walk_chain(|node| (node.try_back)())
    }

    /// Attempts `go_back` starting strictly at `self.parent` (when `self` already tried and was
    /// at root).
    pub(crate) fn go_back_parent_chain(&self) -> BubbleResult {
        match &self.parent {
            Some(parent) => parent.go_back_chain(),
            None => BubbleResult::Unhandled,
        }
    }

    /// Attempts to navigate to `uri` starting from `self`, bubbling up to parents if `uri` does
    /// not match the current navigator's route type.
    pub(crate) fn navigate_uri_chain(&self, uri: &str) -> BubbleResult {
        self.walk_chain(|node| (node.try_navigate_uri)(uri))
    }

    /// Attempts to navigate to `uri` starting strictly at `self.parent`.
    pub(crate) fn navigate_uri_parent_chain(&self, uri: &str) -> BubbleResult {
        match &self.parent {
            Some(parent) => parent.navigate_uri_chain(uri),
            None => BubbleResult::Unhandled,
        }
    }

    /// Closes any open enclosing [`NavigatorKind::Drawer`] nodes in the ancestor chain (bounded &
    /// cycle-safe), used by deep-link hydration when `plan.drawer_open == Some(false)`.
    pub(crate) fn close_enclosing_drawers(&self) {
        let mut visited = [0u64; MAX_NAVIGATOR_BUBBLE_DEPTH];
        let mut count = 0usize;
        let mut cur: Option<&NavigatorNode> = Some(self);
        while let Some(node) = cur {
            if count >= MAX_NAVIGATOR_BUBBLE_DEPTH || visited[..count].contains(&node.id) {
                break;
            }
            visited[count] = node.id;
            count += 1;
            if node.kind == NavigatorKind::Drawer && (node.can_go_back)() {
                let _ = (node.try_back)();
            }
            cur = node.parent.as_deref();
        }
    }

    fn walk_chain(&self, mut step: impl FnMut(&NavigatorNode) -> BubbleOutcome) -> BubbleResult {
        let mut visited = [0u64; MAX_NAVIGATOR_BUBBLE_DEPTH];
        let mut count = 0usize;
        let mut cur: Option<&NavigatorNode> = Some(self);
        while let Some(node) = cur {
            if count >= MAX_NAVIGATOR_BUBBLE_DEPTH || visited[..count].contains(&node.id) {
                return BubbleResult::Unhandled;
            }
            visited[count] = node.id;
            count += 1;
            match step(node) {
                BubbleOutcome::Handled => return BubbleResult::Handled,
                BubbleOutcome::Held => return BubbleResult::Held,
                BubbleOutcome::Blocked => return BubbleResult::Blocked,
                BubbleOutcome::PassThrough => cur = node.parent.as_deref(),
            }
        }
        BubbleResult::Unhandled
    }
}

/// Type-erased handle to the nearest navigator hierarchy for cross-level action bubbling.
#[derive(Clone)]
pub struct BubbleNavigator {
    node: Rc<NavigatorNode>,
}

impl BubbleNavigator {
    /// Returns the kind of the nearest enclosing navigator.
    #[inline]
    pub fn kind(&self) -> NavigatorKind {
        self.node.kind()
    }

    /// Returns `true` if any navigator in the enclosing hierarchy can go back or dismiss.
    pub fn can_go_back(&self) -> bool {
        self.node.can_go_back_chain()
    }

    /// Pops or dismisses on the innermost navigator that can handle Back, bubbling cleanly up
    /// through `Child Stack -> Parent Tab -> Drawer -> Root Modal Stack` with cycle protection.
    pub fn go_back(&self) -> BubbleResult {
        self.node.go_back_chain()
    }

    /// Navigates to `uri` on the innermost matching navigator, bubbling up through parent
    /// navigators when the current navigator does not own `uri`.
    pub fn navigate_uri(&self, uri: &str) -> BubbleResult {
        self.node.navigate_uri_chain(uri)
    }

    /// Returns the number of enclosing navigators in the hierarchy chain (capped at
    /// [`MAX_NAVIGATOR_BUBBLE_DEPTH`]).
    pub fn hierarchy_depth(&self) -> usize {
        let mut visited = [0u64; MAX_NAVIGATOR_BUBBLE_DEPTH];
        let mut count = 0usize;
        let mut cur: Option<&NavigatorNode> = Some(&self.node);
        while let Some(node) = cur {
            if count >= MAX_NAVIGATOR_BUBBLE_DEPTH || visited[..count].contains(&node.id) {
                break;
            }
            visited[count] = node.id;
            count += 1;
            cur = node.parent.as_deref();
        }
        count
    }
}

/// Registers a drawer/overlay back handler in `scope` so nested child navigators bubble Back to
/// close the drawer before reaching outer root/modal navigators.
pub fn register_drawer_back_handler(
    scope: ScopeId,
    is_open: impl Fn() -> bool + 'static,
    close: impl Fn() -> bool + 'static,
) {
    let is_open_for_check = Rc::new(is_open);
    let is_open_for_back = Rc::clone(&is_open_for_check);
    let _ = NavigatorNode::register_in_scope(
        scope,
        NavigatorKind::Drawer,
        move || (is_open_for_check)(),
        move || {
            if (is_open_for_back)() && close() {
                BubbleOutcome::Handled
            } else {
                BubbleOutcome::PassThrough
            }
        },
        |_| BubbleOutcome::PassThrough,
    );
}

/// Returns a [`BubbleNavigator`] for the nearest enclosing navigator hierarchy, falling back to a
/// detached no-op navigator when called outside any router or split-view scope.
pub fn use_navigation_bubbling() -> BubbleNavigator {
    try_use_navigation_bubbling().unwrap_or_else(|| BubbleNavigator {
        node: Rc::new(NavigatorNode {
            id: 0,
            kind: NavigatorKind::Stack,
            can_go_back: Rc::new(|| false),
            try_back: Rc::new(|| BubbleOutcome::PassThrough),
            try_navigate_uri: Rc::new(|_| BubbleOutcome::PassThrough),
            parent: None,
        }),
    })
}

/// Fallible variant of [`use_navigation_bubbling`].
pub fn try_use_navigation_bubbling() -> Option<BubbleNavigator> {
    try_use_context::<Rc<NavigatorNode>>().map(|node| BubbleNavigator { node })
}
