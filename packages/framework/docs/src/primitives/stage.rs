//! Live stages: [`InteractiveStage`] (a registered playground in a framed, always-live panel)
//! and [`SplitStageLayout`] (reading column beside a sticky stage on wide viewports, the stage
//! inline above the text on narrow ones).
//!
//! A page declares its stage in frontmatter (`stage: <playground id>`, see [`page_stage`]);
//! pages without one keep the plain reading column.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_island::IslandTrigger;
use nativeview_mdx::CompiledPage;
use nativeview_style::TypedStyle;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::layout_ext::PositionMode;
use nativeview_tables::tables::{AriaRole, Overflow};
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_ui::{use_theme, Separator};
use nativeview_view::{component, AnyView, AriaProps, Node, Text, View};

use crate::primitives::module::part;
use crate::primitives::{DeviceHandoffQr, ZoomNodeExt};
use crate::render::live_demo::{island_region, registered_playground};
use crate::state::DocsState;
use crate::tokens::{card_radius, surface, text};

/// Viewport width from which the stage sits beside the text (narrower: inline above it).
pub const STAGE_SPLIT_MIN_PX: u16 = 1280;
/// Width of the stage column in the split layout.
pub const STAGE_WIDTH: f32 = 400.0;
/// Gap between the reading column and the stage column.
pub const STAGE_GAP: f32 = 36.0;
/// Whether the active page declares a stage (reactive on the route).
#[must_use]
pub fn page_has_stage(state: DocsState) -> bool {
    let _ = state.active_route();
    state.with_untracked(|s| s.current_page().is_some_and(|p| page_stage(p).is_some()))
}

/// The playground id `page` declares as its stage (`stage: module-camera`).
#[must_use]
pub fn page_stage(page: &CompiledPage) -> Option<&str> {
    page.frontmatter.stage()
}

/// `main` beside a sticky `stage` from [`STAGE_SPLIT_MIN_PX`]; below it the stage comes first,
/// full width, followed by `main`.
#[component]
pub fn SplitStageLayout(
    /// The reading column.
    main: AnyView,
    /// The stage column.
    stage: AnyView,
) -> impl View {
    let split = MediaQuery::min_width(STAGE_SPLIT_MIN_PX);
    Node::new()
        .test_id("docs-split-stage")
        .style(
            TypedStyle::new()
                .width_pct(100.0)
                .min_width_px(0.0)
                .flex_col()
                .gap(28.0)
                .at(split, RowPatch::new().flex_direction(nativeview_abi::FlexDirection::RowReverse).gap(STAGE_GAP).align_items(FlexAlign::FlexStart)),
        )
        .child(
            Node::new()
                .test_id("docs-split-stage-aside")
                .aria(AriaProps::new().role(AriaRole::Complementary).label("Live demo"))
                .style(
                    TypedStyle::new()
                        .width_pct(100.0)
                        .min_width_px(0.0)
                        .flex_shrink(0.0)
                        .flex_col()
                        .at(split, RowPatch::new().width_px(STAGE_WIDTH).position(PositionMode::Sticky).inset_top(nativeview_abi::Dimension::Points(16.0))),
                )
                .child(stage),
        )
        .child(
            Node::new()
                .test_id("docs-split-stage-main")
                .style(TypedStyle::new().flex_grow(1.0).flex_shrink(1.0).min_width_px(0.0).width_pct(100.0).flex_col().gap(18.0))
                .child(main),
        )
}

/// The playground registered as `id`, live in a framed panel: a compact single-row header
/// (`● <title>` + mode badge), the playground edge to edge, and a footer with [`DeviceHandoffQr`].
/// With `zoom_key` the frame is the `stage` part of that zoom destination.
#[component]
pub fn InteractiveStage(
    /// [`crate::PlaygroundRegistry`] id.
    id: String,
    /// Zoom destination key whose `stage` part the frame is.
    zoom_key: Option<String>,
) -> impl View {
    let (meta, content) = registered_playground(&id);
    let title = meta.as_ref().map_or_else(|| id.clone(), |m| m.title.clone());
    let header = Node::new()
        .style(
            TypedStyle::new()
                .width_pct(100.0)
                .flex_row()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .gap(8.0)
                .padding_xy(14.0, 9.0),
        )
        .child(
            Node::new()
                .style(TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(8.0).min_width_px(0.0))
                .child(Node::new().style(|| {
                    let theme = use_theme();
                    TypedStyle::new().width_px(7.0).height_px(7.0).radius(999.0).flex_shrink(0.0).bg(theme.status.success.text)
                }))
                .child(Text(title.clone()).style(|| {
                    let theme = use_theme();
                    text(theme.typography.ui.size, 600, theme.text.primary)
                })),
        )
        .child(
            Text("Live").style(|| {
                let theme = use_theme();
                text(theme.typography.caption.size, 500, theme.text.secondary)
                    .flex_shrink(0.0)
                    .padding_xy(7.0, 1.5)
                    .radius(999.0)
                    .bg(surface::sidebar(&theme))
                    .border(1.0, theme.border.subtle)
            }),
        );
    let footer = Node::new()
        .style(
            TypedStyle::new()
                .width_pct(100.0)
                .flex_row()
                .justify_content(FlexJustify::FlexEnd)
                .align_items(FlexAlign::Center)
                .padding_xy(10.0, 6.0),
        )
        .child(DeviceHandoffQr::new(format!("docs-stage-handoff-{id}")));
    let frame = Node::new()
        .test_id(format!("docs-stage-{id}"))
        .aria(AriaProps::new().role(AriaRole::Region).label(title))
        .with(island_region(id, IslandTrigger::Load))
        .style(|| {
            let theme = use_theme();
            TypedStyle::new()
                .width_pct(100.0)
                .flex_col()
                .radius(card_radius(&theme))
                .border(1.0, theme.border.default)
                .bg(surface::elevated(&theme))
                // The handoff popover opens upward out of the footer.
                .overflow_mode(Overflow::Visible)
        })
        .child(header)
        .child(Separator::new())
        .child(
            Node::new()
                .style(|| {
                    let theme = use_theme();
                    TypedStyle::new().width_pct(100.0).min_width_px(0.0).flex_col().bg(theme.surface.canvas)
                })
                .child(content),
        )
        .child(Separator::new())
        .child(footer);
    match zoom_key {
        Some(key) => frame.zoom_destination(&key, part::STAGE),
        None => frame,
    }
}
