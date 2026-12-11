//! Composable, domain-neutral docs primitives: zoom navigation ([`ZoomNodeExt`]), layered
//! surfaces and span grids ([`SurfaceCard`], [`SpanGrid`]), tab switching ([`TabView`],
//! [`FilterBar`]), and crate API sections ([`CrateDocSource`], [`CrateApiSection`]).

pub mod crate_doc;
pub mod surface;
pub mod tabs;
pub mod zoom;

pub use crate_doc::{CrateApiSection, CrateDoc, CrateDocSource, CrateItemDoc, CrateItemGroup};
pub use surface::{SpanGrid, SpanItem, SurfaceCard};
pub use tabs::{FilterBar, TabIndicator, TabItem, TabView};
pub use zoom::{try_use_zoom_handoff, DocsLinkExt, ZoomHandoff, ZoomNodeExt, ZOOM_LAYOUT_GROUP};
