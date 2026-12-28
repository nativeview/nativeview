//! Accessible, responsive [`SidebarLayout`] and compound [`Sidebar`] components built directly
//! on `nativeview_primitives::{sidebar, glide}` with OKLCH [`crate::SidebarRecipe`] theming,
//! gliding selection & hover indicators, collapsible nested subgroups with collapsed-ancestor
//! fallback anchoring, compact icon-rail collapse with tooltips, and mobile edge-drawer adaptation.

pub mod chrome;
pub mod items;
pub mod shell;
pub mod subgroup;

pub use nativeview_primitives::glide::{
    DEFAULT_GLIDE_FADE_MS, DEFAULT_GLIDE_LEAVE_GRACE_MS, DEFAULT_GLIDE_WARM_WINDOW_MS, GlideFit,
    GlideGroupContext, GlideMotion, GlidePhase, GlideSnapshot, GlideSource, GlideTrackState,
    GlideTransitionKind, Indicator as GlideIndicator, Scope as GlideScope, Target as GlideTarget,
    glide_anchor_name, glide_target_mod, use_glide_group,
};
pub use nativeview_primitives::sidebar::{
    SidebarCollapseBehavior, SidebarContext, SidebarEntry, SidebarKeyAction, SidebarMode,
    SidebarState, use_sidebar, use_sidebar_depth,
};

pub use crate::parts::{SidebarHoverStyle, SidebarIndicatorStyle, SidebarVisualConfig};
pub use chrome::{SidebarContent, SidebarFooter, SidebarHeader, SidebarTrigger};
pub use items::{SidebarBody, SidebarGroup, SidebarGroupLabel, SidebarItem};
pub use shell::{Sidebar, SidebarLayout, resolve_sidebar_slots, use_sidebar_visual_config};
pub use subgroup::{SidebarSearchTrigger, SidebarSubgroup};
