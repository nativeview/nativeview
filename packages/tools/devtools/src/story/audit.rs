//! Unified per-width audit pass combining DevTools' `GetA11yAudit` (WCAG contrast, missing
//! accessible names, heading skips, hidden focusables, duplicate test IDs), shared pointer-aware
//! interactive target sizing (`44×44` touch / `24×24` mouse), and full-palette theme-bypass checks.

use std::collections::BTreeMap;

use nativeview_abi::{ColorRgba, NodeId};
use nativeview_engine::Viewport;
use nativeview_engine::devtools::{
    A11ySeverity, DevToolsAgent, DevToolsContext, DevToolsRequest, DevToolsResponse, DevToolsStore,
    NodeOrigin, OverlayFlags, SourcePlace, is_inline_prose_link, is_interactive_target,
    small_target_message_for,
};
use nativeview_engine::semantics::effective_semantic_role;
use nativeview_layout::{
    LaidOutScene, NodeHeatInfo, StoreLayoutEngine, compute_node_diagnostics,
};
use nativeview_store::{NodeStore, NvTable, Rgba, Transaction};
use nativeview_style::ThemeValues;
use nativeview_tables::tables::{
    BorderStyle, DebugId, HitOutset, Interaction, Typography, Visual,
};
use nativeview_ui::Theme;
use nativeview_view::ReactiveSurface;

use super::geometry::EffectiveTree;
use super::{
    BreakRulerConfig, FindingKind, FindingSeverity, StoryContext, StoryPolarity,
    is_story_stage_test_id,
};

/// Key identifying one logical finding instance across widths so contiguous widths coalesce into
/// exact `[start_px..=end_px]` ranges.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct FindingKey {
    pub(super) kind: FindingKind,
    pub(super) node_id: u32,
    pub(super) related_node_id: u32,
    pub(super) sub_key: u32,
}

/// Per-width finding payload captured before coalescing across widths.
#[derive(Debug, Clone)]
pub(super) struct FindingSample {
    pub(super) severity: FindingSeverity,
    pub(super) test_id: Option<String>,
    pub(super) origin: Option<SourcePlace>,
    pub(super) message: String,
}

/// Resolves the matching 4-polarity `nativeview_ui::Theme` preset for `context`.
pub(super) fn theme_for_context(context: &StoryContext) -> Theme {
    match (context.polarity, context.high_contrast) {
        (StoryPolarity::Light, false) => Theme::LIGHT,
        (StoryPolarity::Dark, false) => Theme::DARK,
        (StoryPolarity::Light, true) => Theme::HIGH_CONTRAST_LIGHT,
        (StoryPolarity::Dark, true) => Theme::HIGH_CONTRAST_DARK,
    }
}

pub(super) fn node_test_id(store: &NodeStore, id: NodeId) -> Option<String> {
    let tid = store.try_row::<DebugId>(id)?.test_id();
    (!tid.is_empty()).then(|| tid.to_owned())
}

pub(super) fn is_stage_wrapper(store: &NodeStore, id: NodeId) -> bool {
    id == NodeId::ROOT
        || store
            .try_row::<DebugId>(id)
            .is_some_and(|d| is_story_stage_test_id(d.test_id()))
}

pub(super) fn node_origin_place(surface: &ReactiveSurface, id: NodeId) -> Option<SourcePlace> {
    surface.origin_of(id, false).place
}

/// Runs DevTools `GetA11yAudit`, shared pointer-aware interactive target checks, and theme-bypass
/// checks for the current layout snapshot, writing every finding into `hits`.
#[allow(clippy::too_many_arguments)]
pub(super) fn run_unified_audits<E: StoreLayoutEngine>(
    surface: &ReactiveSurface,
    scene: &LaidOutScene<E>,
    tree: &EffectiveTree,
    viewport: Viewport,
    context: &StoryContext,
    config: &BreakRulerConfig,
    agent: &mut DevToolsAgent,
    hits: &mut BTreeMap<FindingKey, FindingSample>,
) {
    let store = surface.store();

    if config.check_a11y {
        run_devtools_a11y(surface, scene, tree, viewport, agent, hits);
        check_interactive_targets(surface, scene, tree, context, config, hits);
    }

    if config.check_theme_bypass {
        check_theme_bypass(surface, store, tree, context, hits);
    }
}

struct ReadOnlyStore<'a>(&'a NodeStore);

impl DevToolsStore for ReadOnlyStore<'_> {
    fn store(&self) -> &NodeStore {
        self.0
    }

    fn edit(&mut self, _f: &mut dyn FnMut(&mut Transaction<'_>)) -> Result<(), String> {
        Err("read-only break ruler audit store".to_owned())
    }
}

fn run_devtools_a11y<E: StoreLayoutEngine>(
    surface: &ReactiveSurface,
    scene: &LaidOutScene<E>,
    tree: &EffectiveTree,
    viewport: Viewport,
    agent: &mut DevToolsAgent,
    hits: &mut BTreeMap<FindingKey, FindingSample>,
) {
    let store = surface.store();
    let mut store_adapter = ReadOnlyStore(store);
    let dt_ctx = DevToolsContext {
        viewport,
        overlay_flags: OverlayFlags::EMPTY,
        selected_node: None,
        hovered_node: None,
        layout_of: &|id| scene.layout_of(id),
        background_of: &|s, id| Some(scene.style_cascade().scalar(s, id, Visual::BACKGROUND)),
        diagnostics_of: &|s, id, rect| {
            compute_node_diagnostics(s, id, rect, viewport, scene.layout_engine().box_edges_of(id))
        },
        hit_test: &|s, x, y| scene.hit_test_painted(s, x, y),
        heat_of: &|_| NodeHeatInfo::default(),
        origins_of: &|ids, fields| {
            ids.iter()
                .map(|&id| {
                    if store.is_live(id) {
                        surface.origin_of(id, fields)
                    } else {
                        NodeOrigin::default()
                    }
                })
                .collect()
        },
        ..DevToolsContext::noop(viewport)
    };

    let (DevToolsResponse::A11yAudit(audit), _) =
        agent.handle(&DevToolsRequest::GetA11yAudit, &mut store_adapter, &dt_ctx)
    else {
        return;
    };

    for issue in audit.issues {
        if is_stage_wrapper(store, issue.node_id) {
            continue;
        }
        // `SMALL_TOUCH_TARGET` is superseded by `check_interactive_targets` (44×44 touch / 24×24
        // mouse sharing `small_target_message_for`) so there are zero duplicate findings.
        let kind = match issue.code.as_str() {
            "MISSING_NAME" => FindingKind::MissingA11yName,
            "LOW_CONTRAST" => FindingKind::LowContrast,
            "HEADING_SKIP" => FindingKind::HeadingSkip,
            "HIDDEN_FOCUSABLE" => FindingKind::HiddenFocusable,
            "DUPLICATE_TEST_ID" => FindingKind::DuplicateTestId,
            "SMALL_TOUCH_TARGET" => continue,
            _ => continue,
        };
        // Filter out nodes that are hidden/closed/opacity-0/inert (except `HIDDEN_FOCUSABLE`
        // which specifically checks focusables inside non-inert `aria-hidden` subtrees).
        let Some(vis) = tree.state_of(issue.node_id) else {
            continue;
        };
        if kind != FindingKind::HiddenFocusable && (!vis.is_painted() || vis.inert) {
            continue;
        }
        let severity = match issue.severity {
            A11ySeverity::Error => FindingSeverity::Error,
            A11ySeverity::Warning => FindingSeverity::Warning,
        };
        let key = FindingKey {
            kind,
            node_id: issue.node_id.raw(),
            related_node_id: 0,
            sub_key: 0,
        };
        hits.entry(key).or_insert_with(|| FindingSample {
            severity,
            test_id: node_test_id(store, issue.node_id),
            origin: node_origin_place(surface, issue.node_id),
            message: issue.message,
        });
    }
}

fn check_interactive_targets<E: StoreLayoutEngine>(
    surface: &ReactiveSurface,
    scene: &LaidOutScene<E>,
    tree: &EffectiveTree,
    context: &StoryContext,
    config: &BreakRulerConfig,
    hits: &mut BTreeMap<FindingKey, FindingSample>,
) {
    let store = surface.store();
    let min_px = config.target_min_for(context);
    if !min_px.is_finite() || min_px <= 0.0 {
        return;
    }

    for &(id, vis) in tree.nodes() {
        if is_stage_wrapper(store, id) || !vis.is_hit_interactive() {
            continue;
        }
        if store
            .try_row::<Interaction>(id)
            .is_some_and(|i| i.disabled())
        {
            continue;
        }
        if !is_interactive_target(store, id) {
            continue;
        }
        let role = effective_semantic_role(store, id);
        if is_inline_prose_link(store, id, role) {
            continue;
        }
        let Some(rect) = scene.layout_of(id) else {
            continue;
        };
        if rect.width <= 0.0 || rect.height <= 0.0 {
            continue;
        }
        if let Some(base_msg) =
            small_target_message_for(rect.width, rect.height, HitOutset::read(store, id), min_px)
        {
            let key = FindingKey {
                kind: FindingKind::TouchTargetTooSmall,
                node_id: id.raw(),
                related_node_id: 0,
                sub_key: 0,
            };
            hits.entry(key).or_insert_with(|| FindingSample {
                severity: FindingSeverity::Warning,
                test_id: node_test_id(store, id),
                origin: node_origin_place(surface, id),
                message: format!("{base_msg} ({} pointer)", context.pointer.as_str()),
            });
        }
    }
}

fn check_theme_bypass(
    surface: &ReactiveSurface,
    store: &NodeStore,
    tree: &EffectiveTree,
    context: &StoryContext,
    hits: &mut BTreeMap<FindingKey, FindingSample>,
) {
    let theme_values = context.to_theme_values();
    let ui_theme = theme_for_context(context);
    let default_bg = Visual::BACKGROUND.get(Visual::DESC.defaults);
    let default_border = Visual::BORDER_COLOR.get(Visual::DESC.defaults);

    for &(id, vis_state) in tree.nodes() {
        if is_stage_wrapper(store, id) || !vis_state.is_painted() {
            continue;
        }
        let bindings = store.semantic_color_bindings(id);
        let node_palette = store.resolve_node_palette(id).map(|p| &p.colors);

        if let Some(vis) = store.try_row::<Visual>(id) {
            let bg = vis.background();
            let bg_bound = bindings.is_some_and(|b| !b.background.is_none());
            if !bg_bound
                && bg != default_bg
                && bg.a() > 0
                && !is_known_theme_color(bg, &theme_values, &ui_theme, node_palette)
            {
                record_theme_bypass(surface, store, id, 1, "nv.visual.background", bg, hits);
            }
            let border = vis.border_color();
            let border_bound = bindings.is_some_and(|b| !b.border_color.is_none());
            if !border_bound
                && vis.border_width() > 0.0
                && vis.border_style() != BorderStyle::None
                && border != default_border
                && border.a() > 0
                && !is_known_theme_color(border, &theme_values, &ui_theme, node_palette)
            {
                record_theme_bypass(
                    surface,
                    store,
                    id,
                    2,
                    "nv.visual.border_color",
                    border,
                    hits,
                );
            }
        }
        if let Some(typo) = store.try_row::<Typography>(id) {
            let fg_bound = bindings.is_some_and(|b| !b.text_color.is_none());
            if !fg_bound && typo.is_color_explicit() {
                let fg = typo.color();
                if fg.a() > 0 && !is_known_theme_color(fg, &theme_values, &ui_theme, node_palette)
                {
                    record_theme_bypass(surface, store, id, 3, "nv.typography.color", fg, hits);
                }
            }
        }
    }
}

fn record_theme_bypass(
    surface: &ReactiveSurface,
    store: &NodeStore,
    id: NodeId,
    sub_key: u32,
    field: &str,
    color: Rgba,
    hits: &mut BTreeMap<FindingKey, FindingSample>,
) {
    let key = FindingKey {
        kind: FindingKind::ThemeBypass,
        node_id: id.raw(),
        related_node_id: 0,
        sub_key,
    };
    hits.entry(key).or_insert_with(|| FindingSample {
        severity: FindingSeverity::Warning,
        test_id: node_test_id(store, id),
        origin: node_origin_place(surface, id),
        message: format!(
            "{field} uses hardcoded color #{:02x}{:02x}{:02x} outside the active theme tokens",
            color.r(),
            color.g(),
            color.b()
        ),
    });
}

fn is_known_theme_color(
    c: Rgba,
    tv: &ThemeValues,
    ui_theme: &Theme,
    node_palette: Option<&[ColorRgba; nativeview_store::SEMANTIC_COLOR_COUNT]>,
) -> bool {
    let target = ColorRgba::rgba(c.r(), c.g(), c.b(), c.a());
    if tv.colors.contains(&target) {
        return true;
    }
    if node_palette.is_some_and(|pal| pal.contains(&target)) {
        return true;
    }
    theme_contains_color(ui_theme, target)
}

fn theme_contains_color(t: &Theme, target: ColorRgba) -> bool {
    let tones = [
        t.status.accent,
        t.status.success,
        t.status.warning,
        t.status.danger,
        t.status.info,
    ];
    if tones.iter().any(|tone| {
        tone.solid == target
            || tone.on_solid == target
            || tone.subtle == target
            || tone.border == target
            || tone.text == target
    }) {
        return true;
    }
    let colors = [
        t.surface.canvas,
        t.surface.base,
        t.surface.raised,
        t.surface.overlay,
        t.surface.sunken,
        t.surface.subtle,
        t.scrim,
        t.state.hover,
        t.state.active,
        t.state.selected,
        t.text.primary,
        t.text.secondary,
        t.text.tertiary,
        t.text.link,
        t.text.on_accent,
        t.border.subtle,
        t.border.default,
        t.border.strong,
        t.border.focus,
        t.syntax.plain,
        t.syntax.keyword,
        t.syntax.type_name,
        t.syntax.string,
        t.syntax.comment,
        t.syntax.number,
        t.syntax.function,
        t.syntax.macro_name,
        t.syntax.attribute,
    ];
    colors.contains(&target)
}
