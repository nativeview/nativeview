//! Unstyled, accessible, compound Sidebar primitive (`sidebar::{Root, Panel, Header, Body,
//! Footer, Group, GroupLabel, Item, Subgroup, Trigger, Content, ActiveIndicator, HoverIndicator}`).
//!
//! Composes directly over [`crate::widgets::glide`] (isolated anchor-scoped gliding selection &
//! hover indicators) and [`crate::pressable::Pressable`] (roving focus + RTL-aware tree keyboard
//! navigation), with collapsed-ancestor fallback anchoring and preserved desktop mode across
//! mobile drawer breakpoints.

#[cfg(feature = "button")]
mod context;
#[cfg(feature = "button")]
mod items;
#[cfg(feature = "button")]
mod shell;
mod state;

#[cfg(feature = "button")]
pub use context::{SidebarContext, current_sidebar_visible, use_sidebar, use_sidebar_depth};
#[cfg(feature = "button")]
pub use items::{Item, Subgroup};
#[cfg(feature = "button")]
pub use shell::{
    ActiveIndicator, Body, Content, Footer, Group, GroupLabel, Header, HoverIndicator, Panel, Root,
    Trigger, trap_sidebar_drawer_tab,
};
pub use state::{
    MAX_SIDEBAR_DEPTH, SidebarCollapseBehavior, SidebarEntry, SidebarKeyAction,
    SidebarKeyActionRef, SidebarMode, SidebarState,
};
