//! "Bento grid of bento grids" for `/docs/modules` and the module directory below it.
//!
//! One component tree renders:
//! - `<ModuleBento id="overview" />`: six module tiles (Camera, Motion, Charts, Widgets, Media
//!   Picker, UI Controls) that open their module pages with shared-element projection.
//! - `<ModuleBento id="modules-directory" />`: category tabs, search, and every module card.
//! - `overview-{dark,light}.png` marketing exports and `overview-og.png`, the OpenGraph card of
//!   `/docs/modules` and of every module page without its own bento.

mod art;
pub mod catalog;
mod directory;
mod minis;
mod og;
mod tile;
mod tiles;

use nativeview_docs::try_use_module_bento_transition;
use nativeview_motion::{NodeMotionExt, SharedContentMode, SharedElementConfig};
use nativeview_style::TypedStyle;
use nativeview_ui::use_theme;
use nativeview_view::{AnyView, Node, View, component};

pub use catalog::{ModuleCatalog, ModuleEntry};
pub use directory::ModulesDirectory;

use crate::bento::overview::minis::{controls_tile, media_picker_tile, widgets_tile};
use crate::bento::overview::og::ModulesOgCard;
use crate::bento::overview::tile::Metrics;
use crate::bento::overview::tiles::{camera_tile, charts_tile, motion_tile};
use crate::bento::primitives::mosaic_grid;
use crate::bento::{BentoAccent, BentoMode, BentoPalette};

/// `MODULE_BENTOS` id of the overview bento (`overview-og.png`).
pub const OVERVIEW_BENTO_ID: &str = "overview";
/// `<ModuleBento id>` of the module directory.
pub const DIRECTORY_BENTO_ID: &str = "modules-directory";
/// `ModuleBentoTransition` key the camera bento root adopts the overview tile's `layout_id`
/// from, so opening Camera morphs the tile into the camera mosaic.
pub const CAMERA_ENTRY_HERO: &str = "module-camera";

pub(crate) const ACCENT: BentoAccent = BentoAccent::CobaltCyan;

/// Six-tile module overview mosaic (docs, marketing PNG) or its OpenGraph card.
#[component]
pub fn ModulesOverviewBento(mode: BentoMode) -> impl View {
    if mode == BentoMode::OgSocial {
        return AnyView::new(ModulesOgCard::new());
    }
    let is_marketing = mode == BentoMode::MarketingCard;
    AnyView::new(
        Node::new()
            .test_id(if is_marketing {
                "modules-overview-marketing"
            } else {
                "modules-overview-root"
            })
            .style(move || {
                let theme = use_theme();
                let p = BentoPalette::resolve(&theme, ACCENT);
                let st = TypedStyle::new()
                    .width_pct(100.0)
                    .flex_col()
                    .bg(p.canvas)
                    .padding(if is_marketing { 14.0 } else { 10.0 });
                if is_marketing {
                    st
                } else {
                    st.radius(24.0).squircle()
                }
            })
            .child(overview_grid(Metrics::for_mode(mode))),
    )
}

/// The 12-column overview mosaic: Camera (2×2 featured), Motion and Charts stacked beside it,
/// and Widgets, Media Picker, UI Controls along the bottom row.
fn overview_grid(m: Metrics) -> Node {
    mosaic_grid(
        "modules-overview-grid",
        m.rows.to_vec(),
        m.gap,
        vec![
            camera_tile(m),
            motion_tile(m),
            charts_tile(m),
            widgets_tile(m),
            media_picker_tile(m),
            controls_tile(m),
        ],
    )
}

/// Gives a module bento root the shared-element `layout_id` its overview tile recorded on press
/// (keyed by `hero_id`), so the tile morphs into the module's own mosaic.
pub(crate) fn adopt_overview_entry(node: Node, hero_id: &str) -> Node {
    match try_use_module_bento_transition().and_then(|tr| tr.active_layout_id_for(hero_id)) {
        Some(layout_id) => node.layout_id_with(
            &layout_id,
            SharedElementConfig::new().content(SharedContentMode::ClipMorph),
        ),
        None => node,
    }
}
