//! Pixel-exact [`BreakRuler`] evaluating a story across every integer width in
//! `min_width..=max_width` (`step_px = 1` by default — explicitly NOT binary search, per
//! `docs/design/studio.md` §6).

use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;

use nativeview_abi::{DeviceTier, FrameId, NodeId, SurfaceId};
use nativeview_engine::Viewport;
use nativeview_engine::devtools::DevToolsAgent;
use nativeview_layout::{LaidOutScene, StoreLayoutEngine};
#[cfg(not(target_arch = "wasm32"))]
use nativeview_layout::TaffyStoreLayout;
use nativeview_reactive::Signal;
use nativeview_store::{ChangeSet, Length};
use nativeview_tables::media::{MediaContrastPref, MediaEnv};
use nativeview_tables::tables::{Layout as NvLayout, register_core_tables};
use nativeview_ui::ThemeProvider;
use nativeview_view::{IntoAnyView, ReactiveSurface, View, view};

use super::audit::{FindingKey, FindingSample, run_unified_audits, theme_for_context};
use super::geometry::{
    EffectiveTree, TextBaseline, detect_clipping_and_overflow, detect_line_wraps,
    detect_sibling_overlaps,
};
#[cfg(not(target_arch = "wasm32"))]
use super::StorySpec;
use super::{
    BreakReport, BreakRulerConfig, FindingSeverity, StoryContext, StoryFinding, StoryId,
    StoryPointer, WidthRange,
};

/// Sweeps a story across every integer width in `min_width..=max_width` on a single mounted
/// `ReactiveSurface` + `LaidOutScene`, reporting exact `[start_px..=end_px]` break ranges.
#[derive(Debug, Clone, Copy, Default)]
pub struct BreakRuler {
    config: BreakRulerConfig,
}

impl BreakRuler {
    /// Creates a [`BreakRuler`] with explicit sweep settings.
    #[inline]
    pub const fn new(config: BreakRulerConfig) -> Self {
        Self { config }
    }

    /// Returns the active [`BreakRulerConfig`].
    #[inline]
    pub const fn config(&self) -> &BreakRulerConfig {
        &self.config
    }

    /// Sweeps a registered `#[story]` descriptor in `context` using `TaffyStoreLayout`.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn sweep_story(&self, story: &StorySpec, context: &StoryContext) -> BreakReport {
        let spec = *story;
        self.sweep_with_engine(
            spec.name,
            Some(spec.id),
            context,
            TaffyStoreLayout::new(),
            move || spec.build_view(),
        )
    }

    /// Sweeps a `#[story]` across all of its declared contexts (or `[StoryContext::default()]`
    /// when none were declared).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn sweep_story_contexts(&self, story: &StorySpec) -> Vec<BreakReport> {
        story
            .resolve_contexts()
            .into_iter()
            .map(|ctx| self.sweep_story(story, &ctx))
            .collect()
    }

    /// Sweeps an ad-hoc view factory in `context` using `TaffyStoreLayout`.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn sweep_view<F, V>(
        &self,
        story_name: impl Into<String>,
        context: &StoryContext,
        build: F,
    ) -> BreakReport
    where
        F: FnOnce() -> V + 'static,
        V: View + 'static,
    {
        self.sweep_with_engine(story_name, None, context, TaffyStoreLayout::new(), build)
    }

    /// Sweeps a view factory with any [`StoreLayoutEngine`] implementation (portable to `wasm32`
    /// as well as native hosts).
    pub fn sweep_with_engine<E, F, V>(
        &self,
        story_name: impl Into<String>,
        story_id: Option<StoryId>,
        context: &StoryContext,
        engine: E,
        build: F,
    ) -> BreakReport
    where
        E: StoreLayoutEngine,
        F: FnOnce() -> V + 'static,
        V: View + 'static,
    {
        register_core_tables();
        let cfg = self.config.sanitized();
        let sctx = context.sanitized();
        let height = sctx.height;
        let ui_theme = theme_for_context(&sctx);

        // Compute exact sampled integer widths in ascending order, then sweep descending
        // (`widest -> narrowest`) so every text node is baselined at its widest visible width.
        let mut widths = Vec::new();
        let mut cur_w = cfg.min_width;
        while cur_w <= cfg.max_width {
            widths.push(cur_w);
            match cur_w.checked_add(cfg.step_px) {
                Some(next) => cur_w = next,
                None => break,
            }
        }
        let initial_w = widths.last().copied().unwrap_or(cfg.max_width) as f32;

        let width_slot: Rc<Cell<Option<Signal<f32>>>> = Rc::new(Cell::new(None));
        let width_slot_c = Rc::clone(&width_slot);
        let ctx_for_mount = sctx.clone();

        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let w_sig = Signal::new(initial_w);
            width_slot_c.set(Some(w_sig));
            let inner = build().into_any_view();
            let with_ui = view! {
                ThemeProvider(theme: ui_theme) {
                    {inner}
                }
            }
            .into_any_view();
            ctx_for_mount.wrap_with_width(w_sig, with_ui)
        });

        let mut scene = LaidOutScene::new(engine);
        scene.layout_engine_mut().set_capture_box_edges(true);
        let mut frame_no = 1u64;
        let mut merged_changes = ChangeSet::default();
        let mut baseline_text: BTreeMap<NodeId, TextBaseline> = BTreeMap::new();
        let mut agent = DevToolsAgent::new();
        let mut open_ranges: BTreeMap<FindingKey, OpenRange> = BTreeMap::new();
        let mut completed: Vec<StoryFinding> = Vec::new();
        let mut widths_tested = 0u32;

        for &w in widths.iter().rev() {
            widths_tested = widths_tested.saturating_add(1);
            let vp = Viewport {
                width: w as f32,
                height,
                scale_factor: 1.0,
            };
            layout_at_width(
                &mut surface,
                &mut scene,
                &width_slot,
                &sctx,
                vp,
                &mut frame_no,
                &mut merged_changes,
            );

            let cascade = scene.style_cascade();
            let tree = EffectiveTree::collect(surface.store(), &cascade);
            let mut active: BTreeMap<FindingKey, FindingSample> = BTreeMap::new();
            detect_line_wraps(&surface, &scene, &tree, &cfg, &mut baseline_text, &mut active);
            detect_sibling_overlaps(&surface, &scene, &tree, &cfg, &mut active);
            detect_clipping_and_overflow(&surface, &scene, &tree, vp, &cfg, &mut active);
            run_unified_audits(
                &surface,
                &scene,
                &tree,
                vp,
                &sctx,
                &cfg,
                &mut agent,
                &mut active,
            );

            advance_ranges_desc(w, cfg.step_px, active, &mut open_ranges, &mut completed);
        }

        for (key, open) in open_ranges {
            completed.push(open.into_finding(key));
        }
        completed.sort_by(|a, b| {
            (
                a.kind,
                a.widths.start_px,
                a.widths.end_px,
                a.node_id.raw(),
                a.related_node_id.map_or(0, NodeId::raw),
            )
                .cmp(&(
                    b.kind,
                    b.widths.start_px,
                    b.widths.end_px,
                    b.node_id.raw(),
                    b.related_node_id.map_or(0, NodeId::raw),
                ))
        });

        BreakReport {
            story_name: story_name.into(),
            story_id,
            context: sctx,
            min_width: cfg.min_width,
            max_width: cfg.max_width,
            step_px: cfg.step_px,
            widths_tested,
            findings: completed,
        }
    }
}

struct OpenRange {
    start_px: u32,
    end_px: u32,
    sample: FindingSample,
}

impl OpenRange {
    fn into_finding(self, key: FindingKey) -> StoryFinding {
        StoryFinding {
            kind: key.kind,
            severity: self.sample.severity,
            widths: WidthRange::new(self.start_px, self.end_px),
            node_id: NodeId::from_raw_or_null(key.node_id),
            related_node_id: (key.related_node_id != 0)
                .then(|| NodeId::from_raw_or_null(key.related_node_id)),
            test_id: self.sample.test_id,
            origin: self.sample.origin,
            message: self.sample.message,
        }
    }
}

/// Coalesces descending widths (`w` decreases by `step_px` each iteration) into exact inclusive
/// `[start_px..=end_px]` ranges while escalating severity (`Warning -> Error`) if any width in
/// the contiguous range hits `Error`.
fn advance_ranges_desc(
    width: u32,
    step_px: u32,
    active: BTreeMap<FindingKey, FindingSample>,
    open_ranges: &mut BTreeMap<FindingKey, OpenRange>,
    completed: &mut Vec<StoryFinding>,
) {
    let closed_keys: Vec<FindingKey> = open_ranges
        .iter()
        .filter(|(k, r)| !active.contains_key(*k) || width.saturating_add(step_px) != r.start_px)
        .map(|(&k, _)| k)
        .collect();
    for key in closed_keys {
        if let Some(open) = open_ranges.remove(&key) {
            completed.push(open.into_finding(key));
        }
    }

    for (key, sample) in active {
        if let Some(open) = open_ranges.get_mut(&key) {
            open.start_px = width;
            if sample.severity == FindingSeverity::Error
                && open.sample.severity != FindingSeverity::Error
            {
                open.sample.severity = FindingSeverity::Error;
                open.sample.message = sample.message;
            }
        } else {
            open_ranges.insert(
                key,
                OpenRange {
                    start_px: width,
                    end_px: width,
                    sample,
                },
            );
        }
    }
}

fn media_env_for(ctx: &StoryContext, viewport: Viewport) -> MediaEnv {
    MediaEnv {
        width_pt: viewport.width,
        height_pt: viewport.height,
        dvh_px: viewport.height,
        svh_px: viewport.height,
        lvh_px: viewport.height,
        safe_top_px: 0.0,
        safe_right_px: 0.0,
        safe_bottom_px: 0.0,
        safe_left_px: 0.0,
        kb_bottom_px: 0.0,
        dark_mode: ctx.polarity.is_dark(),
        reduced_motion: false,
        coarse_pointer: matches!(ctx.pointer, StoryPointer::Touch),
        device_tier: DeviceTier::Standard,
        is_print: false,
        contrast: if ctx.high_contrast {
            MediaContrastPref::More
        } else {
            MediaContrastPref::NoPreference
        },
        forced_colors: ctx.high_contrast,
    }
}

fn layout_at_width<E: StoreLayoutEngine>(
    surface: &mut ReactiveSurface,
    scene: &mut LaidOutScene<E>,
    width_slot: &Rc<Cell<Option<Signal<f32>>>>,
    ctx: &StoryContext,
    viewport: Viewport,
    frame_no: &mut u64,
    merged: &mut ChangeSet,
) {
    if let Some(sig) = width_slot.get() {
        let _enter = surface.runtime().enter();
        sig.set(viewport.width);
    }
    let frame_id = FrameId(*frame_no);
    *frame_no = frame_no.saturating_add(1);

    *merged = ChangeSet::default();
    let view_changes = surface.reconcile(frame_id);
    merged.merge_from(view_changes);
    {
        let mut tx = surface.store_mut().tx();
        tx.edit::<NvLayout>(NodeId::ROOT)
            .width(Length::points(viewport.width))
            .height(Length::points(viewport.height));
        tx.commit_into(merged);
    }

    scene.set_viewport(viewport);
    scene.set_media_env(media_env_for(ctx, viewport));
    scene.commit_frame(surface.store(), merged);
}
