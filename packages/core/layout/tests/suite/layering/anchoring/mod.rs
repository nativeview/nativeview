//! Comprehensive tests for general in-tree element anchoring (`anchor_name`, `anchor_target`),
//! subtree `anchor_scope: all`, `anchor-fill` size matching (`Width`/`Height`/`Both`),
//! `@container anchored(fallback: ...)` resolution (in-tree and top-layer overlays), and
//! zero-allocation `CountingAlloc` guards.

use nativeview_engine::Viewport;
use nativeview_layout::{LaidOutScene, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba, RowPatch};
use nativeview_tables::container::{AnchoredFallbackQuery, ContainerQuery};
use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
use nativeview_tables::tables::{
    AnchorFallbackKind, AnchorFlags, AnchorPlacement, AnchorSizeMatch,
    ContainerType, DebugId, Display, FlexDirection, Layout, Overlay, OverlayFlags, OverlayLayer,
    OverlayPlacement, Position, Responsive, Scroll, ScrollAxes, Side, TextContent, Transform,
    Visual, register_core_tables,
};
use nativeview_test_support::{assert_counts_only_this_thread, count_allocs};

const VP: Viewport = Viewport {
    width: 400.0,
    height: 300.0,
    scale_factor: 1.0,
};


mod fallback_and_nesting;
mod scope_and_alloc;
mod stack;
