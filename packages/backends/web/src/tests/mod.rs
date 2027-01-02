use nativeview_abi::ColorRgba;
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::{RowPatch, StylePatchExt, tables::Visual};

use crate::WebBackend;

#[cfg(feature = "ssr")]
use crate::SsrDocumentOptions;
#[cfg(feature = "ssr")]
use nativeview_store::{Length, Rgba};
#[cfg(feature = "ssr")]
use nativeview_tables::{
    interaction::{CursorKind, InteractionState},
    media::MediaQuery,
    rules::{RulePredicate, StyleRule, StyleRules},
    tables::{
        Accessibility, AriaRole, DebugId, FlexDirection, Interaction, Layout, Responsive,
        TextContent, Transform, Typography,
    },
};

mod base_rules;
mod css_and_security;
mod lists;
mod text_overflow;
mod plugins_and_retag;
mod retag;
mod ssr_and_a11y;
mod live_geometry;
mod wave2b_shapes_and_masks;
