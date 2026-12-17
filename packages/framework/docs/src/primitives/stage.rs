//! Live stages: [`InteractiveStage`] (a registered playground in a framed, always-live panel),
//! [`SplitStageLayout`] (reading column beside a sticky stage on desktop viewports, with the
//! reading column first and the stage inline below it on narrower ones), and [`StageActionStrip`]
//! (composable `"Apply to Stage"` command pills).
//!
//! A page declares its stage in frontmatter (`stage: <playground id>`, see [`page_stage`]), or
//! inherits its module overview's stage across sibling guide routes (see [`active_stage_slot`]);
//! pages without one keep the plain reading column.

use std::cell::Cell;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_island::IslandTrigger;
use nativeview_mdx::CompiledPage;
use nativeview_reactive::{LocalSignal, create_effect, try_use_context};
use nativeview_style::TypedStyle;
use nativeview_tables::layout_ext::PositionMode;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaRole, CursorKind, FlexWrap, Overflow, TextOverflow};
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_ui::{use_theme, Separator};
use nativeview_view::{component, AnyView, AriaProps, Node, Show, Text, View};

use crate::hooks::try_use_docs_state;
use crate::primitives::module::part;
use crate::primitives::platform_showcase::{ShowcaseTab, ShowcaseTabOpts, build_showcase_parts};
use crate::primitives::{DeviceHandoffQr, ZoomNodeExt};
use crate::render::live_demo::{island_region, registered_playground};
use crate::state::{
    stage_key_for, stage_slot_for_state, try_use_stage_context, DocsState, StageSlot,
};
use crate::tokens::{card_radius, control, surface, text};

/// Marker provided by [`crate::shell::DocsShell`] when the shell itself owns the persistent
/// cross-route stage outside the per-route `Match`, so `DocsArticle` renders only the reading
/// column without mounting or tearing down a duplicate stage per route.
#[derive(Clone, Copy)]
pub(crate) struct ShellStageHost;

/// Viewport width from which the stage sits beside the text (narrower: inline below it).
pub const STAGE_SPLIT_MIN_PX: u16 = 1024;
/// Viewport width from which the stage expands to its full [`STAGE_WIDTH`].
pub const STAGE_WIDE_MIN_PX: u16 = 1280;
/// Compact stage column width between [`STAGE_SPLIT_MIN_PX`] and [`STAGE_WIDE_MIN_PX`] so the
/// sidebar, reading column, and sticky stage fit with zero horizontal clipping.
pub const STAGE_WIDTH_COMPACT: f32 = 340.0;
/// Compact gap between reading column and stage column at `1024..1279px`.
pub const STAGE_GAP_COMPACT: f32 = 24.0;
/// Width of the stage column in the wide split layout (`>= 1280px`).
pub const STAGE_WIDTH: f32 = 400.0;
/// Gap between the reading column and the stage column (`>= 1280px`).
pub const STAGE_GAP: f32 = 36.0;

/// Reactive [`StageSlot`] for the active route (`None` when the route has no stage).
#[must_use]
pub fn active_stage_slot(state: DocsState) -> Option<StageSlot> {
    let _ = state.active_route();
    state.with_untracked(stage_slot_for_state)
}

/// Whether the active page declares or inherits a stage (reactive on the route).
#[must_use]
pub fn page_has_stage(state: DocsState) -> bool {
    active_stage_slot(state).is_some()
}

/// The playground id `page` declares as its stage (`stage: module-camera`), filtering out
/// explicit `"none"` / `"off"` opt-outs.
#[must_use]
pub fn page_stage(page: &CompiledPage) -> Option<&str> {
    page.frontmatter
        .stage()
        .filter(|raw| !raw.eq_ignore_ascii_case("none") && !raw.eq_ignore_ascii_case("off"))
}

/// Renders the responsive split-stage container directly (used both by the shell's persistent
/// stage host and by standalone [`SplitStageLayout`] callers).
pub(crate) fn split_stage_frame(main: AnyView, stage: AnyView) -> Node {
    let split = MediaQuery::min_width(STAGE_SPLIT_MIN_PX);
    let wide = MediaQuery::min_width(STAGE_WIDE_MIN_PX);
    Node::new()
        .test_id("docs-split-stage")
        .style(
            TypedStyle::new()
                .width_pct(100.0)
                .min_width_px(0.0)
                .flex_col()
                .gap(24.0)
                .at(
                    split,
                    RowPatch::new()
                        .flex_direction(nativeview_abi::FlexDirection::Row)
                        .gap(STAGE_GAP_COMPACT)
                        .align_items(FlexAlign::FlexStart),
                )
                .at(wide, RowPatch::new().gap(STAGE_GAP)),
        )
        .child(
            Node::new()
                .test_id("docs-split-stage-main")
                .style(
                    TypedStyle::new()
                        .flex_grow(1.0)
                        .flex_shrink(1.0)
                        .min_width_px(0.0)
                        .width_pct(100.0)
                        .flex_col()
                        .gap(18.0),
                )
                .child(main),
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
                        .at(
                            split,
                            RowPatch::new()
                                .width_px(STAGE_WIDTH_COMPACT)
                                .position(PositionMode::Sticky)
                                .inset_top(nativeview_abi::Dimension::Points(16.0)),
                        )
                        .at(wide, RowPatch::new().width_px(STAGE_WIDTH)),
                )
                .child(stage),
        )
}

/// `main` beside a sticky `stage` from [`STAGE_SPLIT_MIN_PX`]; below it `main` comes first,
/// followed by `stage` full width below it.
///
/// When rendered inside [`crate::shell::DocsShell`], the shell mounts the persistent stage outside
/// the per-route `Match`, so this component passes through `main` untouched without mounting
/// `stage`.
#[component]
pub fn SplitStageLayout(
    /// The reading column.
    main: AnyView,
    /// The stage column.
    stage: AnyView,
) -> impl View {
    if try_use_context::<ShellStageHost>().is_some() {
        return main;
    }
    AnyView::new(split_stage_frame(main, stage))
}

/// The playground registered as `id`, live in a framed panel: a compact single-row header
/// (`● <title>` + mode badge or platform switcher when [`crate::DemoManifest`] has captures for
/// `demo_id`), the playground edge to edge, and a footer with [`DeviceHandoffQr`].
/// With `zoom_key` the frame is the `stage` part of that zoom destination.
#[component]
pub fn InteractiveStage(
    /// [`crate::PlaygroundRegistry`] id.
    id: String,
    /// Zoom destination key whose `stage` part the frame is.
    zoom_key: Option<String>,
    /// Optional [`crate::DemoManifest`] identifier (e.g. `"camera"`, `"motion"`) enabling
    /// per-platform screenshot switching in the stage header.
    #[prop(default)]
    demo_id: Option<String>,
) -> impl View {
    let (meta, content) = registered_playground(&id);
    let title = meta.as_ref().map_or_else(|| id.clone(), |m| m.title.clone());
    let stage_ctx = try_use_stage_context();
    let effective_demo_id = demo_id
        .filter(|s| !s.trim().is_empty())
        .or_else(|| meta.as_ref().and_then(|m| m.demo_id.clone()))
        .unwrap_or_else(|| stage_key_for(&id).to_owned());

    let showcase = try_use_docs_state().and_then(|state| {
        let config = state.config();
        let entries: Vec<_> = config
            .demo_manifest
            .entries_for(&effective_demo_id)
            .iter()
            .filter(|e| e.has_any_capture())
            .cloned()
            .collect();
        if entries.is_empty() {
            return None;
        }
        Some((config, entries))
    });

    let (switcher_tabs, stage_body) = match showcase {
        Some((config, entries)) => {
            let active_tab = LocalSignal::new(ShowcaseTab::Live);
            // When the user presses an "Apply to Stage" action while inspecting a platform
            // capture, switch back to `Live` immediately so they see the live stage respond.
            if let Some(ctx) = stage_ctx {
                let stage_key = stage_key_for(&id).to_owned();
                let last_cmd_seq = Cell::new(ctx.latest_command_seq());
                create_effect(move || {
                    let Some(cmd) = ctx.last_command() else { return };
                    if cmd.seq == last_cmd_seq.get() || !cmd.matches_stage(&stage_key) {
                        return;
                    }
                    last_cmd_seq.set(cmd.seq);
                    if active_tab.with_untracked(|t| *t != ShowcaseTab::Live) {
                        active_tab.set(ShowcaseTab::Live);
                    }
                });
            }
            match build_showcase_parts(
                format!("docs-stage-{id}-platforms"),
                effective_demo_id,
                title.clone(),
                config,
                entries,
                Some(content),
                ShowcaseTabOpts {
                    active: Some(active_tab),
                    compact: true,
                },
            ) {
                Ok(parts) => (Some(parts.tab_list), AnyView::new(parts.body)),
                Err(returned_live) => (None, returned_live.unwrap_or_else(|| AnyView::new(()))),
            }
        }
        None => (None, content),
    };
    let title_row = Node::new()
        .style(
            TypedStyle::new()
                .width_pct(100.0)
                .flex_row()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .gap(8.0),
        )
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .gap(8.0)
                        .min_width_px(0.0),
                )
                .child(Node::new().style(move || {
                    let theme = use_theme();
                    let active = stage_ctx
                        .and_then(|c| c.status())
                        .is_none_or(|s| s.active);
                    let dot = if active {
                        theme.status.success.text
                    } else {
                        theme.text.tertiary
                    };
                    TypedStyle::new()
                        .width_px(7.0)
                        .height_px(7.0)
                        .radius(999.0)
                        .flex_shrink(0.0)
                        .bg(dot)
                }))
                .child(Text(title.clone()).style(|| {
                    let theme = use_theme();
                    text(theme.typography.ui.size, 600, theme.text.primary)
                        .max_lines(1)
                        .text_overflow(TextOverflow::Ellipsis)
                        .min_width_px(0.0)
                })),
        )
        .child(stage_status_pill(&id, stage_ctx));
    let header = Node::new()
        .style(
            TypedStyle::new()
                .width_pct(100.0)
                .min_width_px(0.0)
                .flex_col()
                .gap(8.0)
                .padding_xy(14.0, 10.0),
        )
        .child(title_row)
        .child(switcher_tabs);
    let footer = Node::new()
        .style(
            TypedStyle::new()
                .width_pct(100.0)
                .flex_row()
                .justify_content(FlexJustify::SpaceBetween)
                .align_items(FlexAlign::Center)
                .gap(8.0)
                .padding_xy(10.0, 6.0),
        )
        .child(stage_feedback_badge())
        .child(
            Node::new()
                .style(TypedStyle::new().flex_shrink(0.0))
                .child(DeviceHandoffQr::new(format!("docs-stage-handoff-{id}"))),
        );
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
                .child(stage_body),
        )
        .child(Separator::new())
        .child(footer);
    match zoom_key {
        Some(key) => frame.zoom_destination(&key, part::STAGE),
        None => frame,
    }
}

/// The stage's reported status (`Paused`, `Recording`, ...) as quiet caption text beside the
/// title. A plain live stage shows only the title's green dot: "Live" twice is noise.
fn stage_status_pill(id: &str, stage_ctx: Option<crate::state::StageContext>) -> impl View + use<> {
    let id = id.to_owned();
    Show::new(
        move || stage_ctx.and_then(|c| c.status()).is_some(),
        move || {
            Text(move || stage_ctx.and_then(|c| c.status()).map(|s| s.label).unwrap_or_default())
                .test_id(format!("docs-stage-status-{id}"))
                .style(|| {
                    let theme = use_theme();
                    text(theme.typography.caption.size, 500, theme.text.tertiary).flex_shrink(0.0)
                })
        },
    )
}

/// Quiet feedback chip inside [`InteractiveStage`]'s footer showing the latest command outcome
/// reported through [`crate::state::StageContext::set_feedback`].
fn stage_feedback_badge() -> impl View {
    let stage_ctx = try_use_stage_context();
    let has_feedback = move || stage_ctx.and_then(|c| c.feedback()).is_some();
    let feedback_text = move || stage_ctx.and_then(|c| c.feedback()).unwrap_or_default();
    Node::new()
        .style(TypedStyle::new().flex_grow(1.0).min_width_px(0.0).flex_row().align_items(FlexAlign::Center))
        .child(Show::new(has_feedback, move || {
            Text(feedback_text)
                .test_id("docs-stage-feedback")
                .style(|| {
                    let theme = use_theme();
                    text(theme.typography.caption.size, 500, theme.status.accent.text)
                        .padding_xy(8.0, 2.0)
                        .radius(999.0)
                        .bg(theme.status.accent.subtle)
                })
        }))
}

/// Declarative specification for one `"Apply to Stage"` button in a [`StageActionStrip`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StageActionSpec {
    /// Stable test id suffix (full test id is `docs-stage-action-{id}`).
    pub id: String,
    /// Short button label (e.g. `"2× Zoom"`, `"Take Photo"`, `"Bouncy"`).
    pub label: String,
    /// Optional target stage key (`None` targets whichever stage is currently mounted).
    pub stage_key: Option<String>,
    /// Typed [`crate::state::StageCommand::action`] dispatched on press.
    pub action: String,
    /// Optional [`crate::state::StageCommand::value`] payload.
    pub value: Option<String>,
}

impl StageActionSpec {
    /// Creates an action spec targeting the active stage.
    #[must_use]
    pub fn new(
        id: impl Into<String>,
        label: impl Into<String>,
        action: impl Into<String>,
        value: Option<&str>,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            stage_key: None,
            action: action.into(),
            value: value.map(str::to_owned),
        }
    }

    /// Scopes the command to a specific `stage_key` (e.g. `"camera"`, `"motion"`).
    #[must_use]
    pub fn for_stage(mut self, stage_key: impl Into<String>) -> Self {
        self.stage_key = Some(stage_key.into());
        self
    }
}

/// Composable `"Apply to Stage"` quick-action strip that dispatches typed
/// [`crate::state::StageCommand`]s to the enclosing [`crate::state::StageContext`].
#[component]
pub fn StageActionStrip(
    /// Optional leading eyebrow label (e.g. `"Apply to stage"`).
    heading: Option<String>,
    /// Ordered quick-action command buttons.
    actions: Vec<StageActionSpec>,
) -> impl View {
    let stage_ctx = try_use_stage_context();
    let buttons: Vec<AnyView> = actions
        .into_iter()
        .map(|spec| {
            let tid = format!("docs-stage-action-{}", spec.id);
            let label = spec.label.clone();
            let a11y_label = format!("Apply to stage: {}", spec.label);
            let stage_key = spec.stage_key;
            let action = spec.action;
            let value = spec.value;
            AnyView::new(
                Node::new()
                    .test_id(tid)
                    .aria(AriaProps::new().role(AriaRole::Button).label(a11y_label))
                    .style(move || {
                        let theme = use_theme();
                        control(&theme, surface::elevated(&theme))
                            .flex_shrink(0.0)
                            .padding_xy(9.0, 4.0)
                            .radius(999.0)
                            .cursor(CursorKind::Pointer)
                    })
                    .on_press(move |_| {
                        if let Some(ctx) = stage_ctx {
                            ctx.dispatch(stage_key.as_deref(), action.clone(), value.clone());
                        }
                    })
                    .child(Text(label).style(|| {
                        let theme = use_theme();
                        text(theme.typography.caption.size, 600, theme.text.primary)
                    })),
            )
        })
        .collect();

    Node::new()
        .test_id("docs-stage-actions")
        .style(
            TypedStyle::new()
                .width_pct(100.0)
                .min_width_px(0.0)
                .flex_row()
                .flex_wrap(FlexWrap::Wrap)
                .align_items(FlexAlign::Center)
                .gap(6.0),
        )
        .child(heading.map(|h| {
            Text(h).style(|| {
                let theme = use_theme();
                text(theme.typography.caption.size, 600, theme.text.tertiary)
            })
        }))
        .children(buttons)
}
