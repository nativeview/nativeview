//! Renderer-agnostic frame-hook ([`CompositorFrameHooks`]) and plugin ([`CompositorPlugins`])
//! traits, zero-cost ZST defaults ([`NoFrameHooks`], [`NoPlugins`]), and shared display-list /
//! typography helpers used by [`crate::CompositorScene`].

use nativeview_abi::num::canonical_f32;
use nativeview_abi::{ColorRgba, NodeId, NvParamOverride};
use nativeview_engine::LayoutRect;
use nativeview_layout::{
    HitOverrideSourceId, HitOverrides, LaidOutScene, StackingOverrides, StoreLayoutEngine,
    SCROLLBAR_THUMB_COLOR,
};
use nativeview_store::{ChangeSet, NodeStore, Rgba};
use nativeview_tables::filter::FilterList;
use nativeview_tables::shape::RectShape;
use nativeview_engine::snapshots::VisualSnapshot;
use nativeview_tables::tables::{BlendMode, MaskImage, TextAlign};
use nativeview_tables::transform::Transform2D;

use crate::chunks::ResolvedChunkText;

/// Paint phase at which a custom table-system plugin draws relative to node backgrounds, borders,
/// and text. The discriminant is the phase's paint order.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, nativeview_abi::ReprEnum)]
pub enum PluginPaintPhase {
    /// Drawn before the node's own background fill/gradient, borders, text, and child subtrees
    /// (CSS `backdrop-filter` layer).
    BeforeBackground = 0,
    /// Drawn after the node's own background fill/gradient and before inset shadows, borders,
    /// text, and child subtrees (CSS background layer).
    BeforeBorders = 1,
    /// Drawn after borders and text in CSS 2.1 Appendix E Step 7 (foreground content layer).
    #[default]
    Foreground = 2,
}

/// Static-dispatch animation / visual override hook consumed by [`crate::CompositorScene`] during
/// commit classification, property-tree sync, and stacking-plan rebuilds.
pub trait CompositorFrameHooks: StackingOverrides {
    /// Returns `true` when no frame hooks are registered.
    #[inline]
    fn is_empty(&self) -> bool {
        true
    }

    /// Returns `true` when `changes` mutates a table watched by any hook that requires paint-tier
    /// scene classification even without a core `Visual` paint effect.
    #[inline]
    fn watches_changes(&self, _changes: &ChangeSet) -> bool {
        false
    }

    /// Overrides `style` with in-flight animated values of `node`.
    #[inline]
    fn apply_visual(&self, _node: NodeId, _style: &mut VisualSnapshot) {}

    /// Whether the animated text color of `node` overrides inherited typography.
    #[inline]
    fn overrides_text_color(&self, _node: NodeId) -> bool {
        false
    }

    /// Returns `true` when any hook currently overrides at least one node's layout rect.
    #[inline]
    fn has_rect_overrides(&self) -> bool {
        false
    }

    /// Resolves `node`'s live layout rectangle (e.g. an in-flight `anchor-fill` glide),
    /// returning `base` unchanged when no override is active.
    #[inline]
    fn resolve_rect(&self, _node: NodeId, base: Option<LayoutRect>) -> Option<LayoutRect> {
        base
    }

    /// Active sorted parameter overrides for `node` (`&[]` when none).
    #[inline]
    fn param_overrides(&self, _node: NodeId) -> &[NvParamOverride] {
        &[]
    }

    /// Returns `true` when any hook currently holds active parameter overrides.
    #[inline]
    fn has_param_overrides(&self) -> bool {
        false
    }

    /// Returns `true` when any hook currently promotes a node into the top layer
    /// (`OVERRIDE_TOP_LAYER_PROMOTE`); `false` skips every per-node promotion query.
    #[inline]
    fn has_top_layer_promotions(&self) -> bool {
        false
    }

    /// Returns `true` when `node` paints as an extra top-layer root above every open overlay,
    /// escaping ancestor clips and stacking contexts while keeping its layout rect.
    ///
    /// Promotion changes the stacking plan: hooks must request a full scene resync whenever the
    /// set of promoted nodes changes.
    #[inline]
    fn is_top_layer_promoted(&self, _node: NodeId) -> bool {
        false
    }

    /// Whether the painted subtree should be excluded from pointer hits.
    fn is_inert(&self, _node: NodeId) -> bool { false }

    /// Viewport-space rect promoted `node` is placed at directly (its own `OVERRIDE_RECT`),
    /// replacing its layout box carried by its ancestors' scroll, sticky, and overlay offsets
    /// ([`LaidOutScene::promoted_box`]). Consulted only for promoted nodes.
    #[inline]
    fn promoted_rect(&self, _node: NodeId) -> Option<LayoutRect> {
        None
    }

    /// Returns `node`'s live clip override (`OVERRIDE_CLIP_RECT`) as `(rect, corner radius)`, the
    /// rect in the node's own untransformed border-box space. It replaces any authored
    /// `clip-path` and clips the node and its subtree.
    ///
    /// Report a node whose clip changed as paint-dirty.
    #[inline]
    fn resolve_clip_rect(&self, _node: NodeId) -> Option<(LayoutRect, f32)> {
        None
    }

    /// Returns `node`'s in-flight border shape (a corner-shape transition), replacing its
    /// authored `border_shape` and scalar corners for paint. Report a node whose shape changed as
    /// paint-dirty.
    #[inline]
    fn resolve_border_shape(&self, _node: NodeId) -> Option<RectShape> {
        None
    }

    /// Returns `node`'s in-flight `filter` (`backdrop == false`) or `backdrop-filter` list (a
    /// filter transition), replacing the authored list for paint. Report a node whose list
    /// changed as paint-dirty.
    #[inline]
    fn resolve_filter(&self, _node: NodeId, _backdrop: bool) -> Option<FilterList> {
        None
    }

    /// Returns `node`'s in-flight `mask-image` override, replacing the authored mask for paint.
    #[inline]
    fn resolve_mask_image(&self, _node: NodeId) -> Option<MaskImage> {
        None
    }

    /// Optional `(source_id, epoch)` identifying the current stacking-relevant override state.
    #[inline]
    fn overrides_epoch(&self) -> Option<(HitOverrideSourceId, u64)> {
        None
    }
}

/// Borrowed [`StackingOverrides`] / [`HitOverrides`] adapter over any [`CompositorFrameHooks`].
#[derive(Clone, Copy)]
pub struct HookOverrides<'a, H: CompositorFrameHooks + ?Sized>(pub &'a H);

impl<H: CompositorFrameHooks + ?Sized> StackingOverrides for HookOverrides<'_, H> {
    #[inline]
    fn resolve_transform(&self, id: NodeId, base: Option<Transform2D>) -> Option<Transform2D> {
        StackingOverrides::resolve_transform(self.0, id, base)
    }

    #[inline]
    fn resolve_opacity(&self, id: NodeId, base: f32) -> f32 {
        StackingOverrides::resolve_opacity(self.0, id, base)
    }

    #[inline]
    fn clip_override(&self, id: NodeId) -> Option<(LayoutRect, f32)> {
        self.0.resolve_clip_rect(id)
    }

    #[inline]
    fn has_filter_override(&self, id: NodeId) -> bool {
        [false, true].into_iter().any(|b| self.0.resolve_filter(id, b).is_some_and(|l| !l.is_empty()))
    }

    #[inline]
    fn resolve_mix_blend_mode(&self, id: NodeId, base: BlendMode) -> BlendMode {
        StackingOverrides::resolve_mix_blend_mode(self.0, id, base)
    }

    #[inline]
    fn has_mask_image_override(&self, id: NodeId) -> bool {
        self.0.resolve_mask_image(id).is_some()
    }

    #[inline]
    fn has_border_shape_override(&self, id: NodeId) -> bool {
        self.0.resolve_border_shape(id).is_some()
    }
}

impl<H: CompositorFrameHooks + ?Sized> HitOverrides for HookOverrides<'_, H> {
    #[inline]
    fn has_rect_overrides(&self) -> bool {
        self.0.has_rect_overrides()
    }

    #[inline]
    fn resolve_transform(&self, id: NodeId, base: Option<Transform2D>) -> Option<Transform2D> {
        StackingOverrides::resolve_transform(self.0, id, base)
    }

    #[inline]
    fn resolve_rect(&self, id: NodeId, base: Option<LayoutRect>) -> Option<LayoutRect> {
        self.0.resolve_rect(id, base)
    }

    #[inline]
    fn is_inert(&self, id: NodeId) -> bool { self.0.is_inert(id) }

    fn promoted_rect(&self, id: NodeId) -> Option<LayoutRect> {
        self.0.promoted_rect(id)
    }

    #[inline]
    fn resolve_clip_rect(&self, id: NodeId) -> Option<(LayoutRect, f32)> {
        self.0.resolve_clip_rect(id)
    }

    #[inline]
    fn resolve_mix_blend_mode(&self, id: NodeId, base: BlendMode) -> BlendMode {
        StackingOverrides::resolve_mix_blend_mode(self.0, id, base)
    }

    #[inline]
    fn has_mask_image_override(&self, id: NodeId) -> bool {
        self.0.resolve_mask_image(id).is_some()
    }

    #[inline]
    fn overrides_epoch(&self) -> Option<(HitOverrideSourceId, u64)> {
        self.0.overrides_epoch()
    }
}

/// Zero-size no-op [`CompositorFrameHooks`] default for renderers without animated frame hooks.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoFrameHooks;

impl StackingOverrides for NoFrameHooks {
    #[inline]
    fn resolve_transform(&self, _id: NodeId, base: Option<Transform2D>) -> Option<Transform2D> {
        base
    }
}
impl CompositorFrameHooks for NoFrameHooks {
    #[inline]
    fn overrides_epoch(&self) -> Option<(HitOverrideSourceId, u64)> {
        Some((HitOverrideSourceId::EMPTY, 0))
    }
}

/// Static-dispatch plugin table-mask provider consumed by [`crate::CompositorScene`] when emitting
/// [`crate::LocalPaintOp::Plugin`] placeholders.
pub trait CompositorPlugins {
    /// Returns `true` if no paint plugins are registered.
    fn is_empty(&self) -> bool;
    /// Returns `true` if a paint plugin is registered for table `slot`.
    fn has_slot(&self, slot: nativeview_store::TableSlot) -> bool;
    /// Returns the bitmask of registered plugin table slots currently attached to `node`.
    fn active_mask(&self, store: &NodeStore, node: NodeId) -> u128;
    /// Returns the bitmask of plugin table slots that draw in [`PluginPaintPhase::BeforeBackground`].
    #[inline]
    fn before_background_mask(&self) -> u128 {
        0
    }
    /// Returns the bitmask of plugin table slots that draw in [`PluginPaintPhase::BeforeBorders`].
    fn before_borders_mask(&self) -> u128;
    /// Returns the bitmask of plugin table slots that draw in [`PluginPaintPhase::Foreground`].
    fn foreground_mask(&self) -> u128;
    /// Returns the bitmask of plugin table slots that suppress default text painting on a node.
    fn suppresses_text_mask(&self) -> u128;

    /// Returns `true` if any registered plugin table is attached to `node`.
    #[inline]
    fn has_any_on(&self, store: &NodeStore, node: NodeId) -> bool {
        self.active_mask(store, node) != 0
    }

    /// Returns `true` if any `BeforeBackground` plugin is attached to `node`.
    #[inline]
    fn has_before_background_on(&self, store: &NodeStore, node: NodeId) -> bool {
        (self.active_mask(store, node) & self.before_background_mask()) != 0
    }

    /// Returns `true` if any `BeforeBorders` plugin is attached to `node`.
    #[inline]
    fn has_before_borders_on(&self, store: &NodeStore, node: NodeId) -> bool {
        (self.active_mask(store, node) & self.before_borders_mask()) != 0
    }

    /// Returns `true` if any `Foreground` plugin is attached to `node`.
    #[inline]
    fn has_foreground_on(&self, store: &NodeStore, node: NodeId) -> bool {
        (self.active_mask(store, node) & self.foreground_mask()) != 0
    }
}

impl<T: CompositorPlugins + ?Sized> CompositorPlugins for &T {
    #[inline]
    fn is_empty(&self) -> bool {
        (**self).is_empty()
    }

    #[inline]
    fn has_slot(&self, slot: nativeview_store::TableSlot) -> bool {
        (**self).has_slot(slot)
    }

    #[inline]
    fn active_mask(&self, store: &NodeStore, node: NodeId) -> u128 {
        (**self).active_mask(store, node)
    }

    #[inline]
    fn before_background_mask(&self) -> u128 {
        (**self).before_background_mask()
    }

    #[inline]
    fn before_borders_mask(&self) -> u128 {
        (**self).before_borders_mask()
    }

    #[inline]
    fn foreground_mask(&self) -> u128 {
        (**self).foreground_mask()
    }

    #[inline]
    fn suppresses_text_mask(&self) -> u128 {
        (**self).suppresses_text_mask()
    }
}

/// Zero-size no-op [`CompositorPlugins`] default for renderers without table-system plugins.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoPlugins;

impl CompositorPlugins for NoPlugins {
    #[inline]
    fn is_empty(&self) -> bool {
        true
    }

    #[inline]
    fn has_slot(&self, _slot: nativeview_store::TableSlot) -> bool {
        false
    }

    #[inline]
    fn active_mask(&self, _store: &NodeStore, _node: NodeId) -> u128 {
        0
    }

    #[inline]
    fn before_borders_mask(&self) -> u128 {
        0
    }

    #[inline]
    fn foreground_mask(&self) -> u128 {
        0
    }

    #[inline]
    fn suppresses_text_mask(&self) -> u128 {
        0
    }
}

/// Sanitizes a backing scale factor into `(0.0, 64.0]`, falling back to `1.0`.
#[inline]
pub fn sanitize_scale(scale_factor: f32) -> f32 {
    if scale_factor.is_finite() && scale_factor > 0.0 {
        canonical_f32(scale_factor.min(64.0))
    } else {
        1.0
    }
}

/// Collapses logical/justified [`TextAlign`] variants onto horizontal line-offset modes
/// (`Left`, `Center`, `Right`).
#[inline]
pub const fn normalize_text_align(align: TextAlign) -> TextAlign {
    match align {
        TextAlign::Start | TextAlign::Left | TextAlign::Justify => TextAlign::Left,
        TextAlign::Center => TextAlign::Center,
        TextAlign::End | TextAlign::Right => TextAlign::Right,
    }
}

/// Computes overlay vertical & horizontal scrollbar thumb geometry for a `Scroll` container and
/// yields each visible `(thumb_rect, corner_radius, color)` to `emit`.
#[inline]
pub fn for_each_scrollbar_thumb(
    rect: LayoutRect,
    scroll: (f32, f32),
    content: (f32, f32),
    overscroll: (f32, f32),
    emit: impl FnMut(LayoutRect, f32, ColorRgba),
) {
    for_each_scrollbar_thumb_rtl(rect, scroll, content, overscroll, false, emit);
}

/// Direction-aware [`for_each_scrollbar_thumb`]: places the vertical thumb on the left edge under
/// RTL and maps negative RTL horizontal scroll offsets onto `[0, 1]`.
#[inline]
pub fn for_each_scrollbar_thumb_rtl(
    rect: LayoutRect,
    scroll: (f32, f32),
    content: (f32, f32),
    overscroll: (f32, f32),
    is_rtl: bool,
    mut emit: impl FnMut(LayoutRect, f32, ColorRgba),
) {
    nativeview_layout::for_each_scrollbar_thumb_geom_rtl(
        rect,
        scroll,
        content,
        overscroll,
        is_rtl,
        |r, rad| {
            emit(r, rad, SCROLLBAR_THUMB_COLOR);
        },
    );
}

/// Returns `true` if `id` itself is effectively `display: none` under `layout_scene`'s cascade.
#[inline]
pub fn is_node_display_none_effective<L: StoreLayoutEngine>(
    store: &NodeStore,
    layout_scene: &LaidOutScene<L>,
    id: NodeId,
) -> bool {
    nativeview_engine::semantics::SemanticStyleOracle::is_display_none(
        &layout_scene.style_cascade(),
        store,
        id,
    )
}

/// Returns `true` if `id` itself is effectively `display: contents` (non-root; same cascade).
#[inline]
pub fn is_node_display_contents_effective<L: StoreLayoutEngine>(
    store: &NodeStore,
    layout_scene: &LaidOutScene<L>,
    id: NodeId,
) -> bool {
    nativeview_engine::semantics::SemanticStyleOracle::is_display_contents(
        &layout_scene.style_cascade(),
        store,
        id,
    )
}

/// Returns `true` if `id` or any ancestor up to root is effectively `display: none`.
#[inline]
pub fn is_subtree_display_none_effective<L: StoreLayoutEngine>(
    store: &NodeStore,
    layout_scene: &LaidOutScene<L>,
    id: NodeId,
) -> bool {
    nativeview_engine::semantics::SemanticStyleOracle::is_subtree_display_none(
        &layout_scene.style_cascade(),
        store,
        id,
    )
}

/// Resolves effective typography for `id` using branchless `ResolvedRow<Typography>` inheritance
/// over `parent_text`, layered with `StateRules` patches and active [`CompositorFrameHooks`].
#[inline]
pub fn resolve_node_text_style<L: StoreLayoutEngine, H: CompositorFrameHooks>(
    store: &NodeStore,
    layout_scene: &LaidOutScene<L>,
    frame_hooks: &H,
    id: NodeId,
    style: &VisualSnapshot,
    parent_text: Option<ResolvedChunkText>,
) -> ResolvedChunkText {
    let pt = parent_text.map(|p| {
        (
            p.font_weight,
            p.text_align,
            Rgba::from(p.text_color),
            p.font_size,
            p.font_variations,
        )
    });
    let (font_weight, align, color, font_size, font_variations) =
        layout_scene.resolve_text_style_fields(
            store,
            id,
            style,
            pt,
            frame_hooks.overrides_text_color(id),
        );
    ResolvedChunkText {
        font_weight,
        text_align: normalize_text_align(align),
        text_color: ColorRgba::from(color),
        font_size,
        font_variations,
    }
}
