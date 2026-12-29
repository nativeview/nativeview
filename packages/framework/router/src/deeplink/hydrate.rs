//! Declarative synthetic deep-link back-stack hydration ([`DeepLinkPlan`],
//! [`hydrate_deep_link_stack`], [`hydrate_deep_link_tabs`]).
//!
//! Hydrates multi-level parent→child navigator hierarchies (e.g. `Drawer -> Tab B -> Stack [List,
//! Detail #42] -> Modal`) atomically with strict depth/modal/hierarchy caps and synchronous guard
//! validation so Back pops `Modal -> Detail #42 -> List` naturally.

use std::fmt;

use crate::route::Routable;
use crate::stack::{NavigationError, NavigationTransition, RouterState};
use crate::tabs::TabRouterState;

use super::{DeepLinkConfig, DeepLinkError, DeepLinkMatch};

/// Default maximum synthetic stack depth permitted during deep-link hydration.
pub const DEFAULT_MAX_DEEP_LINK_STACK_DEPTH: usize = 32;
/// Default maximum synthetic modal overlays permitted during deep-link hydration.
pub const DEFAULT_MAX_DEEP_LINK_MODALS: usize = 8;
/// Default maximum parent→child navigator nesting depth permitted in a [`DeepLinkPlan`].
pub const DEFAULT_MAX_DEEP_LINK_HIERARCHY_DEPTH: usize = 8;

/// Strict bounds enforced during synthetic deep-link back-stack hydration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeepLinkHydrationLimits {
    /// Maximum entries permitted in `plan.stack` (`>= 1`).
    pub max_stack_depth: usize,
    /// Maximum modal overlays permitted in `plan.modals`.
    pub max_modals: usize,
    /// Maximum parent→child hierarchy depth permitted in `plan.nested_segments`.
    pub max_hierarchy_depth: usize,
}

impl Default for DeepLinkHydrationLimits {
    #[inline]
    fn default() -> Self {
        Self {
            max_stack_depth: DEFAULT_MAX_DEEP_LINK_STACK_DEPTH,
            max_modals: DEFAULT_MAX_DEEP_LINK_MODALS,
            max_hierarchy_depth: DEFAULT_MAX_DEEP_LINK_HIERARCHY_DEPTH,
        }
    }
}

/// One nested child navigator segment inside a multi-level [`DeepLinkPlan`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeepLinkSegment {
    /// Logical navigator identifier (e.g. `"drawer"`, `"detail-stack"`).
    pub navigator: String,
    /// Ordered synthetic URIs (bottom to top) for this child navigator.
    pub uris: Vec<String>,
    /// Optional deeper child navigator segment.
    pub child: Option<Box<DeepLinkSegment>>,
}

impl DeepLinkSegment {
    /// Creates a child navigator segment with `navigator` name and ordered synthetic `uris`.
    pub fn new(navigator: impl Into<String>, uris: Vec<String>) -> Self {
        Self {
            navigator: navigator.into(),
            uris,
            child: None,
        }
    }

    /// Attaches a deeper nested child navigator segment.
    pub fn with_child(mut self, child: DeepLinkSegment) -> Self {
        self.child = Some(Box::new(child));
        self
    }

    /// Computes nesting depth (capped iteratively to avoid stack overflow on adversarial input).
    pub fn depth(&self) -> usize {
        let mut depth = 1usize;
        let mut cur = self.child.as_deref();
        while let Some(next) = cur {
            depth = depth.saturating_add(1);
            if depth > 1024 {
                break;
            }
            cur = next.child.as_deref();
        }
        depth
    }
}

/// Declarative hydration plan targeting a complete navigator hierarchy:
/// optional outer drawer state -> optional target tab -> synthetic stack `[root, ..., top]` ->
/// optional synthetic modal stack -> optional nested child navigator segments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeepLinkPlan<R, T = ()> {
    /// Optional outer drawer state (`Some(false)` ensures the drawer closes on deep link;
    /// `Some(true)` opens it).
    pub drawer_open: Option<bool>,
    /// Optional target tab key when hydrating a [`TabRouterState`] / [`crate::Tabs`].
    pub tab: Option<T>,
    /// Ordered synthetic back-stack (root first, active leaf last; must be non-empty).
    pub stack: Vec<R>,
    /// Ordered synthetic modal overlays placed above the stack (bottom to top).
    pub modals: Vec<R>,
    /// Optional nested child navigator hierarchy descriptors.
    pub nested: Option<DeepLinkSegment>,
}

impl<R, T> DeepLinkPlan<R, T> {
    /// Creates a [`DeepLinkPlan`] with the synthetic back-stack `stack` (root first).
    pub fn new(stack: Vec<R>) -> Self {
        Self {
            drawer_open: None,
            tab: None,
            stack,
            modals: Vec::new(),
            nested: None,
        }
    }

    /// Creates a [`DeepLinkPlan`] targeting a single route.
    pub fn single(route: R) -> Self {
        Self::new(vec![route])
    }

    /// Sets the target tab key `tab`.
    #[inline]
    pub fn with_tab(mut self, tab: T) -> Self {
        self.tab = Some(tab);
        self
    }

    /// Sets the desired outer drawer open/closed state.
    #[inline]
    pub fn with_drawer_open(mut self, open: bool) -> Self {
        self.drawer_open = Some(open);
        self
    }

    /// Appends a modal overlay route on top of the hydrated stack.
    pub fn with_modal(mut self, modal: R) -> Self {
        self.modals.push(modal);
        self
    }

    /// Sets the complete synthetic modal overlay stack (bottom to top).
    #[inline]
    pub fn with_modals(mut self, modals: Vec<R>) -> Self {
        self.modals = modals;
        self
    }

    /// Attaches a nested child navigator segment hierarchy.
    #[inline]
    pub fn with_nested(mut self, nested: DeepLinkSegment) -> Self {
        self.nested = Some(nested);
        self
    }

    /// Validates all stack, modal, and hierarchy bounds against `limits`.
    pub fn validate(&self, limits: DeepLinkHydrationLimits) -> Result<(), DeepLinkHydrationError> {
        if self.stack.is_empty() {
            return Err(DeepLinkHydrationError::EmptyStack);
        }
        let max_stack = limits.max_stack_depth.max(1);
        if self.stack.len() > max_stack {
            return Err(DeepLinkHydrationError::DepthLimitExceeded {
                len: self.stack.len(),
                max: max_stack,
            });
        }
        if self.modals.len() > limits.max_modals {
            return Err(DeepLinkHydrationError::ModalLimitExceeded {
                len: self.modals.len(),
                max: limits.max_modals,
            });
        }
        let mut hierarchy_depth = 1usize;
        if self.drawer_open.is_some() {
            hierarchy_depth += 1;
        }
        if self.tab.is_some() {
            hierarchy_depth += 1;
        }
        if !self.modals.is_empty() {
            hierarchy_depth += 1;
        }
        if let Some(nested) = &self.nested {
            let mut cur = Some(nested);
            while let Some(seg) = cur {
                if seg.uris.is_empty() {
                    return Err(DeepLinkHydrationError::EmptyStack);
                }
                if seg.uris.len() > max_stack {
                    return Err(DeepLinkHydrationError::DepthLimitExceeded {
                        len: seg.uris.len(),
                        max: max_stack,
                    });
                }
                hierarchy_depth = hierarchy_depth.saturating_add(1);
                if hierarchy_depth > limits.max_hierarchy_depth.max(1) {
                    return Err(DeepLinkHydrationError::HierarchyDepthExceeded {
                        depth: hierarchy_depth,
                        max: limits.max_hierarchy_depth.max(1),
                    });
                }
                cur = seg.child.as_deref();
            }
        }
        if hierarchy_depth > limits.max_hierarchy_depth.max(1) {
            return Err(DeepLinkHydrationError::HierarchyDepthExceeded {
                depth: hierarchy_depth,
                max: limits.max_hierarchy_depth.max(1),
            });
        }
        Ok(())
    }

    /// Walks validated nested child navigator segments in outer-to-inner order, invoking
    /// `apply(navigator_name, uris)` on each segment for callers mounting heterogeneous nested
    /// child navigators.
    pub fn apply_nested_segments(
        &self,
        limits: DeepLinkHydrationLimits,
        mut apply: impl FnMut(&str, &[String]) -> Result<(), NavigationError>,
    ) -> Result<(), DeepLinkHydrationError> {
        self.validate(limits)?;
        let mut cur = self.nested.as_ref();
        let mut steps = 0usize;
        while let Some(seg) = cur {
            steps += 1;
            if steps > limits.max_hierarchy_depth.max(1) {
                return Err(DeepLinkHydrationError::HierarchyDepthExceeded {
                    depth: steps,
                    max: limits.max_hierarchy_depth.max(1),
                });
            }
            apply(&seg.navigator, &seg.uris).map_err(DeepLinkHydrationError::Navigation)?;
            cur = seg.child.as_deref();
        }
        Ok(())
    }
}

/// Errors returned when resolving or hydrating a [`DeepLinkPlan`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeepLinkHydrationError {
    /// Raw URI failed [`DeepLinkConfig`] extraction or route parsing.
    DeepLink(DeepLinkError),
    /// Plan had an empty stack.
    EmptyStack,
    /// Synthetic stack length exceeded `limits.max_stack_depth`.
    DepthLimitExceeded {
        /// Actual stack depth.
        len: usize,
        /// Configured cap.
        max: usize,
    },
    /// Synthetic modal stack length exceeded `limits.max_modals`.
    ModalLimitExceeded {
        /// Actual modal count.
        len: usize,
        /// Configured cap.
        max: usize,
    },
    /// Navigator nesting depth exceeded `limits.max_hierarchy_depth`.
    HierarchyDepthExceeded {
        /// Computed depth.
        depth: usize,
        /// Configured cap.
        max: usize,
    },
    /// A navigation guard, leave guard, or tab lookup rejected the hydration.
    Navigation(NavigationError),
}

impl fmt::Display for DeepLinkHydrationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DeepLink(e) => write!(f, "deep-link parse failed: {e}"),
            Self::EmptyStack => write!(f, "deep-link hydration plan stack cannot be empty"),
            Self::DepthLimitExceeded { len, max } => {
                write!(f, "deep-link stack depth {len} exceeds max {max}")
            }
            Self::ModalLimitExceeded { len, max } => {
                write!(f, "deep-link modal count {len} exceeds max {max}")
            }
            Self::HierarchyDepthExceeded { depth, max } => {
                write!(f, "deep-link hierarchy depth {depth} exceeds max {max}")
            }
            Self::Navigation(e) => write!(f, "deep-link hydration rejected: {e}"),
        }
    }
}

impl std::error::Error for DeepLinkHydrationError {}

impl From<DeepLinkError> for DeepLinkHydrationError {
    fn from(value: DeepLinkError) -> Self {
        Self::DeepLink(value)
    }
}

impl From<NavigationError> for DeepLinkHydrationError {
    fn from(value: NavigationError) -> Self {
        Self::Navigation(value)
    }
}

type PlanBuilder<R, T> = Box<dyn Fn(&DeepLinkMatch<R>) -> DeepLinkPlan<R, T>>;

/// Declarative resolver mapping inbound URIs matched by [`DeepLinkConfig`] into a structured
/// [`DeepLinkPlan`].
pub struct DeepLinkPlanResolver<R: Routable, T = ()> {
    config: DeepLinkConfig,
    limits: DeepLinkHydrationLimits,
    build_plan: PlanBuilder<R, T>,
}

impl<R: Routable, T> DeepLinkPlanResolver<R, T> {
    /// Creates a resolver pairing `config` with `build_plan`.
    pub fn new(
        config: DeepLinkConfig,
        build_plan: impl Fn(&DeepLinkMatch<R>) -> DeepLinkPlan<R, T> + 'static,
    ) -> Self {
        Self {
            config,
            limits: DeepLinkHydrationLimits::default(),
            build_plan: Box::new(build_plan),
        }
    }

    /// Overrides the hydration safety limits enforced on resolved plans.
    #[inline]
    pub fn with_limits(mut self, limits: DeepLinkHydrationLimits) -> Self {
        self.limits = limits;
        self
    }

    /// Extracts, parses, resolves, and validates a [`DeepLinkPlan`] from `raw_uri`.
    pub fn resolve(&self, raw_uri: &str) -> Result<DeepLinkPlan<R, T>, DeepLinkHydrationError> {
        let matched = self.config.match_uri::<R>(raw_uri)?;
        let plan = (self.build_plan)(&matched);
        plan.validate(self.limits)?;
        Ok(plan)
    }

    /// Returns the configured hydration safety limits.
    #[inline]
    pub const fn limits(&self) -> DeepLinkHydrationLimits {
        self.limits
    }
}

/// Atomically hydrates `router` with the synthetic back-stack and modal overlays described by
/// `plan`, enforcing `limits` and synchronous guards before mutating any state.
pub fn hydrate_deep_link_stack<R: Routable, T>(
    router: &mut RouterState<R>,
    plan: &DeepLinkPlan<R, T>,
    limits: DeepLinkHydrationLimits,
) -> Result<NavigationTransition<R>, DeepLinkHydrationError> {
    plan.validate(limits)?;
    router
        .reset_with_modals(plan.stack.clone(), plan.modals.clone())
        .map_err(DeepLinkHydrationError::Navigation)
}

/// Atomically hydrates a multi-tab `tabs` router with `plan`: switches to `plan.tab` (if any),
/// replaces that tab's synthetic back-stack, and hydrates the shared modal stack, enforcing
/// `limits` and shared synchronous guards before mutating any state.
pub fn hydrate_deep_link_tabs<T: Copy + Eq + Ord + 'static, R: Routable>(
    tabs: &mut TabRouterState<T, R>,
    plan: &DeepLinkPlan<R, T>,
    limits: DeepLinkHydrationLimits,
) -> Result<NavigationTransition<R>, DeepLinkHydrationError> {
    plan.validate(limits)?;
    tabs.hydrate_tab_stack(plan.tab, plan.stack.clone(), plan.modals.clone())
        .map_err(DeepLinkHydrationError::Navigation)
}
