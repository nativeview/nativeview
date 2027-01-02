//! Style inputs and stacking-context classification shared by [`super::StackingPlan`] and
//! backend `COMPOSITE` fast paths.

use std::cell::Cell;

use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{
    BlendMode, Display, Interaction, Isolation, Overflow, Position, Scroll, TextContent,
    is_closed_overlay, is_translucent_opacity,
};
use nativeview_tables::transform::Transform2D;

use crate::{LayoutRect, MAX_TREE_DEPTH};

use super::StackingBucket;
use super::super::style_cascade::{ResponsivePatches, StackingStyle, StyleCascade};

/// Effective style inputs consulted by [`super::StackingPlan::build`] (allowing backends to layer
/// `StateRules` and live animation overrides such as `MotionDriver` opacity/transform).
pub trait StackingStyleSource {
    /// Returns `true` if `id` is dead or effectively `display: none`.
    fn is_display_none(&self, store: &NodeStore, id: NodeId) -> bool;
    /// Returns `true` if non-root `id` is effectively `display: contents`.
    fn is_display_contents(&self, store: &NodeStore, id: NodeId) -> bool;
    /// Returns the effective CSS `display` mode of `id`.
    fn display_of(&self, store: &NodeStore, id: NodeId) -> Display;
    /// Returns the effective CSS `position` mode of `id`.
    fn position_of(&self, store: &NodeStore, id: NodeId) -> Position;
    /// Returns the explicit `z-index` of `id`, if set.
    fn z_index_of(&self, store: &NodeStore, id: NodeId) -> Option<i32>;
    /// Returns the effective opacity of `id` (including live animation overrides).
    fn opacity_of(&self, store: &NodeStore, id: NodeId) -> f32;
    /// Returns the effective CSS `isolation` mode of `id`.
    fn isolation_of(&self, store: &NodeStore, id: NodeId) -> Isolation;
    /// Returns `true` if `id` carries a non-identity 2D transform (including animated overrides).
    fn has_transform(&self, store: &NodeStore, id: NodeId) -> bool;
    /// Resolves whether `id` is effectively `visibility: hidden` given `inherited_hidden`.
    fn visibility_hidden(&self, store: &NodeStore, id: NodeId, inherited_hidden: bool) -> bool;
    /// Returns `true` if `id` clips descendant painting/hit-testing to its overflow box.
    fn clips_overflow(&self, store: &NodeStore, id: NodeId) -> bool;
    /// Returns `true` if `id` is a scroll container (`Scroll` table or `overflow: scroll|auto`).
    fn is_scrollable(&self, store: &NodeStore, id: NodeId) -> bool;
    /// Returns `true` if `id` carries an active CSS `clip-path` shape (`Visual::clip_path`).
    #[inline]
    fn has_clip_path(&self, _store: &NodeStore, _id: NodeId) -> bool {
        false
    }
    /// Returns `true` if `id` carries an active unified box shape (`Visual::border_shape`).
    #[inline]
    fn has_border_shape(&self, _store: &NodeStore, _id: NodeId) -> bool {
        false
    }
    /// Returns `true` if `id` carries a `filter` or `backdrop-filter` list (`Visual::filter`,
    /// `Visual::backdrop_filter`), which creates a stacking context.
    #[inline]
    fn has_filter(&self, _store: &NodeStore, _id: NodeId) -> bool {
        false
    }
    /// Returns the effective CSS `mix-blend-mode` of `id` (non-`Normal` creates a stacking context).
    #[inline]
    fn mix_blend_mode_of(&self, _store: &NodeStore, _id: NodeId) -> BlendMode {
        BlendMode::Normal
    }
    /// Returns `true` if `id` carries a `mask-image` resource (`Visual::mask_image`), which creates
    /// a stacking context.
    #[inline]
    fn has_mask_image(&self, _store: &NodeStore, _id: NodeId) -> bool {
        false
    }
    /// Returns `true` if `id` is a scroll container whose effective scrollbar policy is not `Never`.
    #[inline]
    fn shows_scrollbars(&self, store: &NodeStore, id: NodeId) -> bool {
        crate::scene::shows_scrollbars(store, id)
    }
    /// Returns the effective CSS `order` of Flex/Grid item `id` (defaults to `0`).
    #[inline]
    fn order_of(&self, _store: &NodeStore, _id: NodeId) -> i32 {
        0
    }
    /// Returns `true` if Flex/Grid item `id` has non-zero cascaded `order` or `display: contents`.
    #[inline]
    fn has_order_or_contents(&self, store: &NodeStore, id: NodeId) -> bool {
        self.order_of(store, id) != 0 || self.is_display_contents(store, id)
    }
}

/// Live animation overrides (transform & opacity) layered onto [`SceneStackingStyleSource`].
/// Any transform closure `Fn(NodeId, Option<Transform2D>) -> Option<Transform2D>` implements this
/// with identity opacity.
pub trait StackingOverrides {
    /// Returns the effective 2D transform for `id` given its committed `base` transform.
    fn resolve_transform(&self, id: NodeId, base: Option<Transform2D>) -> Option<Transform2D>;

    /// Returns the effective opacity for `id` given its committed `base` opacity.
    #[inline]
    fn resolve_opacity(&self, _id: NodeId, base: f32) -> f32 {
        base
    }

    /// Returns the live clip override (`OVERRIDE_CLIP_RECT`) of `id`: its rect and corner radius.
    #[inline]
    fn clip_override(&self, _id: NodeId) -> Option<(LayoutRect, f32)> {
        None
    }

    /// Returns `true` when a live clip override (`OVERRIDE_CLIP_RECT`) clips `id` like an
    /// authored `clip-path`.
    #[inline]
    fn has_clip_override(&self, id: NodeId) -> bool {
        self.clip_override(id).is_some_and(|(r, radius)| r.sanitized_clip(radius).is_some())
    }

    /// Returns `true` when an in-flight filter transition paints a non-empty `filter` or
    /// `backdrop-filter` list on `id` (a stacking context while it animates, like CSS).
    #[inline]
    fn has_filter_override(&self, _id: NodeId) -> bool {
        false
    }

    /// Returns the effective `mix-blend-mode` for `id` given its committed `base` mode.
    #[inline]
    fn resolve_mix_blend_mode(&self, _id: NodeId, base: BlendMode) -> BlendMode {
        base
    }

    /// Returns `true` when a live resource override supplies a `mask-image` on `id`.
    #[inline]
    fn has_mask_image_override(&self, _id: NodeId) -> bool {
        false
    }

    /// Returns `true` when a live frame hook overrides `border_shape` on `id`.
    #[inline]
    fn has_border_shape_override(&self, _id: NodeId) -> bool {
        false
    }
}

impl<F: Fn(NodeId, Option<Transform2D>) -> Option<Transform2D>> StackingOverrides for F {
    #[inline]
    fn resolve_transform(&self, id: NodeId, base: Option<Transform2D>) -> Option<Transform2D> {
        (self)(id, base)
    }
}

/// The scene's [`StyleCascade`] (base -> `@media` -> `@container` -> state rules) + optional
/// animated transform/opacity overrides. Every accessor reads one `StackingStyle` per node: the
/// builder asks a node for ~10 properties in a row, so the last node's style is kept.
pub struct SceneStackingStyleSource<'a, F, R: ResponsivePatches + ?Sized = dyn ResponsivePatches> {
    cascade: StyleCascade<'a, R>,
    overrides: F,
    last: Cell<Option<(NodeId, StackingStyle)>>,
}

impl<'a, F, R: ResponsivePatches + ?Sized> SceneStackingStyleSource<'a, F, R> {
    /// Wraps `cascade` and live animation `overrides` with a 1-entry per-node style cache.
    #[inline]
    pub fn new(cascade: StyleCascade<'a, R>, overrides: F) -> Self {
        Self {
            cascade,
            overrides,
            last: Cell::new(None),
        }
    }

    #[inline]
    fn style(&self, store: &NodeStore, id: NodeId) -> StackingStyle {
        if let Some((last_id, style)) = self.last.get()
            && last_id == id
        {
            return style;
        }
        let style = self.cascade.stacking_style(store, id);
        self.last.set(Some((id, style)));
        style
    }
}

impl<F: StackingOverrides, R: ResponsivePatches + ?Sized> StackingStyleSource
    for SceneStackingStyleSource<'_, F, R>
{
    #[inline]
    fn shows_scrollbars(&self, store: &NodeStore, id: NodeId) -> bool {
        self.cascade.shows_scrollbars(store, id)
    }

    #[inline]
    fn is_display_none(&self, store: &NodeStore, id: NodeId) -> bool {
        !store.is_live(id) || self.display_of(store, id) == Display::None
    }

    #[inline]
    fn is_display_contents(&self, store: &NodeStore, id: NodeId) -> bool {
        id != NodeId::ROOT && store.is_live(id) && self.display_of(store, id) == Display::Contents
    }

    #[inline]
    fn display_of(&self, store: &NodeStore, id: NodeId) -> Display {
        self.style(store, id).display
    }

    #[inline]
    fn position_of(&self, store: &NodeStore, id: NodeId) -> Position {
        self.style(store, id).position
    }

    #[inline]
    fn z_index_of(&self, store: &NodeStore, id: NodeId) -> Option<i32> {
        self.style(store, id).z_index
    }

    #[inline]
    fn opacity_of(&self, store: &NodeStore, id: NodeId) -> f32 {
        self.overrides.resolve_opacity(id, self.style(store, id).opacity)
    }

    #[inline]
    fn isolation_of(&self, store: &NodeStore, id: NodeId) -> Isolation {
        self.style(store, id).isolation
    }

    #[inline]
    fn has_transform(&self, store: &NodeStore, id: NodeId) -> bool {
        self.overrides
            .resolve_transform(id, self.style(store, id).transform)
            .is_some_and(|t| !t.is_identity())
    }

    #[inline]
    fn visibility_hidden(&self, store: &NodeStore, id: NodeId, inherited_hidden: bool) -> bool {
        self.style(store, id)
            .visibility
            .map_or(inherited_hidden, |v| v.resolve(inherited_hidden))
    }

    #[inline]
    fn clips_overflow(&self, store: &NodeStore, id: NodeId) -> bool {
        if store.has::<Scroll>(id) {
            return true;
        }
        let s = self.style(store, id);
        s.overflow_x.is_some_and(Overflow::clips) || s.overflow_y.is_some_and(Overflow::clips)
    }

    #[inline]
    fn is_scrollable(&self, store: &NodeStore, id: NodeId) -> bool {
        if store.has::<Scroll>(id) {
            return true;
        }
        let s = self.style(store, id);
        s.overflow_x.is_some_and(Overflow::is_scrollable)
            || s.overflow_y.is_some_and(Overflow::is_scrollable)
    }

    #[inline]
    fn has_clip_path(&self, store: &NodeStore, id: NodeId) -> bool {
        self.style(store, id).has_clip_path || self.overrides.has_clip_override(id)
    }

    #[inline]
    fn has_border_shape(&self, store: &NodeStore, id: NodeId) -> bool {
        self.style(store, id).has_border_shape || self.overrides.has_border_shape_override(id)
    }

    #[inline]
    fn has_filter(&self, store: &NodeStore, id: NodeId) -> bool {
        self.style(store, id).has_filter || self.overrides.has_filter_override(id)
    }

    #[inline]
    fn mix_blend_mode_of(&self, store: &NodeStore, id: NodeId) -> BlendMode {
        self.overrides
            .resolve_mix_blend_mode(id, self.style(store, id).mix_blend_mode)
    }

    #[inline]
    fn has_mask_image(&self, store: &NodeStore, id: NodeId) -> bool {
        self.style(store, id).has_mask_image || self.overrides.has_mask_image_override(id)
    }

    #[inline]
    fn order_of(&self, store: &NodeStore, id: NodeId) -> i32 {
        self.style(store, id).order
    }

    #[inline]
    fn has_order_or_contents(&self, store: &NodeStore, id: NodeId) -> bool {
        if let Some((last_id, style)) = self.last.get()
            && last_id == id
        {
            return style.order != 0 || style.display == Display::Contents;
        }
        StyleCascade::<R>::may_have_order_or_contents(store, id)
    }
}

/// Maps a real stacking context's effective `z_index` to its CSS 2.1 Appendix E bucket.
#[inline]
pub const fn bucket_for_sc_z(z: i32) -> StackingBucket {
    if z < 0 {
        StackingBucket::NegSc
    } else if z == 0 {
        StackingBucket::Step8
    } else {
        StackingBucket::PosSc
    }
}

/// Classifies stacking-context creation and effective `z_index` for `id` given its nearest box
/// ancestor's `Display` mode. Single source of truth shared by `StackingPlan::build` and Skia's
/// `COMPOSITE` fast path.
#[inline]
pub fn classify_node_sc_with_parent_display<S: StackingStyleSource>(
    store: &NodeStore,
    style: &S,
    id: NodeId,
    box_parent_display: Display,
    is_top_layer_root: bool,
) -> (bool, i32, bool, Position, Display) {
    let pos = style.position_of(store, id);
    let display = style.display_of(store, id);
    let is_positioned = pos != Position::Static;
    let parent_is_flex_or_grid = matches!(
        box_parent_display,
        Display::Flex | Display::InlineFlex | Display::Grid
    );
    let z_applies = is_positioned || parent_is_flex_or_grid;
    let eff_z = if z_applies {
        style.z_index_of(store, id)
    } else {
        None
    };
    let has_transform = style.has_transform(store, id);
    let creates_sc = id == NodeId::ROOT
        || is_top_layer_root
        || eff_z.is_some()
        || matches!(pos, Position::Fixed | Position::Sticky)
        || is_translucent_opacity(style.opacity_of(store, id))
        || has_transform
        || style.isolation_of(store, id) == Isolation::Isolate
        || style.mix_blend_mode_of(store, id) != BlendMode::Normal
        || style.has_clip_path(store, id)
        || style.has_filter(store, id)
        || style.has_mask_image(store, id)
        || store
            .node_tables(id)
            .intersects(store.stacking_context_tables());
    (creates_sc, eff_z.unwrap_or(0), has_transform, pos, display)
}

/// The `display` by which a box places its children: a paragraph and its runs put them in lines, whatever `display`
/// they have, so nothing in them is a flex or grid item.
#[inline]
pub(crate) fn inner_display(store: &NodeStore, id: NodeId, display: Display) -> Display {
    let in_lines = store.is_inline(id) || store.is_inline_context_root(id);
    if in_lines && !matches!(display, Display::None | Display::Contents) { Display::Block } else { display }
}

/// The [`inner_display`] of the nearest ancestor of `id` with a box of its own.
pub(crate) fn box_parent_display<S: StackingStyleSource>(
    store: &NodeStore,
    style: &S,
    id: NodeId,
    is_top_layer_root: bool,
) -> Display {
    if id == NodeId::ROOT || is_top_layer_root {
        return Display::Block;
    }
    let mut cur = store.parent(id);
    for _ in 0..MAX_TREE_DEPTH {
        let Some(p) = cur else { break };
        if !style.is_display_contents(store, p) {
            return inner_display(store, p, style.display_of(store, p));
        }
        cur = store.parent(p).filter(|&gp| gp != p);
    }
    Display::Block
}

/// Resolves `(creates_sc, sc_z, has_transform)` for `id` by walking past any `display: contents`
/// ancestors to obtain `box_parent_display`.
pub fn resolve_node_sc_state<S: StackingStyleSource>(
    store: &NodeStore,
    style: &S,
    id: NodeId,
    is_top_layer_root: bool,
) -> (bool, i32, bool) {
    let box_parent_display = box_parent_display(store, style, id, is_top_layer_root);
    let (creates_sc, sc_z, has_transform, _, _) = classify_node_sc_with_parent_display(
        store,
        style,
        id,
        box_parent_display,
        is_top_layer_root,
    );
    (creates_sc, sc_z, has_transform)
}

/// Snapshot of a box node's stacking, clip, scroll, and visibility structural role used by
/// retained incremental layout/paragraph fast paths to verify `StackingPlan` invariance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StackingNodeRole {
    /// `true` if the node generates no box (`display: none`, closed overlay, or non-top-layer `contents`).
    pub absent: bool,
    /// Effective CSS `position` mode.
    pub position: Position,
    /// Effective CSS `display` mode.
    pub display: Display,
    /// `true` if the node establishes a real CSS stacking context.
    pub is_real_sc: bool,
    /// Effective stacking context `z-index` (`0` when `auto`).
    pub sc_z: i32,
    /// `true` if the node carries a non-identity 2D transform.
    pub has_transform: bool,
    /// `true` if the node clips children to its padding/border box.
    pub clips_children: bool,
    /// `true` if the node carries an active CSS `clip-path` shape.
    pub has_clip_path: bool,
    /// `true` if the node carries an active unified `Visual::border_shape`.
    pub has_border_shape: bool,
    /// `true` if the node carries a `Scroll` table row.
    pub has_scroll_table: bool,
    /// `true` if the node renders overlay scrollbars.
    pub shows_scrollbars: bool,
    /// `true` if the node is scrollable on at least one axis.
    pub is_scrollable: bool,
    /// `true` if the node is effectively `visibility: hidden`.
    pub effective_hidden: bool,
    /// `true` if the node splits background and foreground paint phases (text / text input).
    pub has_text_split: bool,
}

impl StackingNodeRole {
    /// Resolves `id`'s current structural role under `style` and `parent_hidden`.
    ///
    /// Runs `resolve_node_sc_state` first (which inspects the box parent before `id`) so `id`
    /// stays hot in `SceneStackingStyleSource`'s 1-entry cache for every remaining query.
    pub fn resolve<S: StackingStyleSource>(
        store: &NodeStore,
        style: &S,
        id: NodeId,
        is_top_layer: bool,
        parent_hidden: bool,
    ) -> Self {
        let (is_real_sc, sc_z, has_transform) =
            resolve_node_sc_state(store, style, id, is_top_layer);
        let is_contents = style.is_display_contents(store, id);
        let absent = style.is_display_none(store, id)
            || is_closed_overlay(store, id)
            || (!is_top_layer && is_contents);
        let position = style.position_of(store, id);
        let display = style.display_of(store, id);
        let has_scroll_table = store.has::<Scroll>(id);
        let shows_scrollbars = style.shows_scrollbars(store, id);
        Self {
            absent,
            position,
            display,
            is_real_sc,
            sc_z,
            has_transform,
            clips_children: !is_contents && style.clips_overflow(store, id),
            has_clip_path: !is_contents && style.has_clip_path(store, id),
            has_border_shape: !is_contents && style.has_border_shape(store, id),
            has_scroll_table,
            shows_scrollbars,
            is_scrollable: has_scroll_table || style.is_scrollable(store, id),
            effective_hidden: style.visibility_hidden(store, id, parent_hidden),
            has_text_split: store.has::<TextContent>(id)
                || store
                    .try_row::<Interaction>(id)
                    .is_some_and(|i| i.captures_text_keys()),
        }
    }
}
