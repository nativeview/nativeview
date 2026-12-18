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
    interaction::{CursorKind, InteractionState, StateStyleRule},
    media::{MediaQuery, ResponsiveRule},
    tables::{
        Accessibility, AriaRole, DebugId, FlexDirection, Interaction, Layout, Responsive,
        ResponsiveRules, StateRules, TextContent, Transform, Typography,
    },
};

mod css_and_security;
mod lists;
mod text_overflow;
mod plugins_and_retag;
mod retag;
mod ssr_and_a11y;
