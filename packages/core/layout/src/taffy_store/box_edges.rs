//! Opt-in resolved box-edge capture (`ResolvedBoxEdges`) and [`StoreLayoutEngine`] trait impl
//! for [`TaffyStoreLayout`].
//!
//! When disabled (`capture_box_edges == false`, the default), `box_edges` remains empty
//! (`capacity() == 0`, 0 B allocated).

use std::sync::Arc;

use nve_engine::{InteractionTracker, LayoutRect, Viewport};
use nve_store::{ChangeSet, NodeId, NodeStore, RowPatchView};
use nve_tables::media::{ConditionalTier, MediaEnv};

use crate::{
    ParagraphStore, ResolvedBoxEdges, SizeConstraints, StoreLayoutEngine, SurfaceMeasure,
    TextMeasurer, TopLayerIndex,
};

use super::TaffyStoreLayout;
use super::container_scope::committed_container_env;
use nve_tables::container::ContainerEnv;

impl TaffyStoreLayout {
    #[inline]
    pub fn resolved_container_env(&self, id: NodeId) -> ContainerEnv {
        committed_container_env(&self.resolved_container_env, id)
    }

    /// Whether per-node container scope buffers are currently allocated.
    #[inline]
    pub fn has_container_scopes(&self) -> bool {
        self.container_records.len() > 0
    }

    /// The top-layer index this engine hoists overlays from.
    #[inline]
    pub fn top_layer(&self) -> &TopLayerIndex {
        &self.top_layer
    }

    /// Completed full inheritance walks (each one rebuilds every box-children list).
    #[inline]
    pub fn inherit_walk_count(&self) -> u64 {
        self.inherit_walks
    }

    /// Enables or disables opt-in capture of exact Taffy resolved `margin`/`border`/`padding`/
    /// `content_size` into `self.box_edges`.
    ///
    /// Turning capture OFF clears and shrinks `box_edges` to `capacity() == 0` (0 B).
    /// Turning capture ON invalidates Taffy caches and marks layout dirty so the next
    /// `compute_layout` populates exact edges for every live node.
    pub fn set_capture_box_edges(&mut self, enabled: bool) {
        if self.capture_box_edges == enabled {
            return;
        }
        self.capture_box_edges = enabled;
        self.box_edges_valid_gen = 0;
        if !enabled {
            self.box_edges.clear();
            self.box_edges.shrink_to_fit();
            return;
        }
        self.box_edges
            .resize(self.boxes.len(), ResolvedBoxEdges::default());
        for c in &mut self.caches {
            c.clear();
        }
        self.layout_dirty = true;
    }

    #[inline]
    pub fn capture_box_edges(&self) -> bool {
        self.capture_box_edges
    }

    /// Returns the allocated slot capacity of the opt-in `box_edges` buffer (guaranteed `0` when
    /// capture is disabled).
    #[inline]
    pub fn box_edges_capacity(&self) -> usize {
        self.box_edges.capacity()
    }

    #[inline]
    pub fn box_edges_of(&self, id: NodeId) -> Option<ResolvedBoxEdges> {
        if !self.capture_box_edges
            || self.layout_gen == 0
            || self.box_edges_valid_gen != self.layout_gen
        {
            return None;
        }
        let idx = id.index();
        (idx < self.box_edges.len()
            && idx < self.rect_gen.len()
            && self.rect_gen[idx] == self.layout_gen
            && self.node_gens[idx] == id.generation())
        .then(|| self.box_edges[idx])
    }
}

impl StoreLayoutEngine for TaffyStoreLayout {
    fn name(&self) -> &'static str {
        "taffy"
    }

    fn sync_changes(&mut self, store: &NodeStore, changes: &ChangeSet) {
        TaffyStoreLayout::sync_changes(self, store, changes);
    }

    fn top_layer(&self) -> &TopLayerIndex {
        TaffyStoreLayout::top_layer(self)
    }

    fn sync_changes_with_interaction(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        interaction: Option<&InteractionTracker>,
    ) {
        TaffyStoreLayout::sync_changes_with_interaction(self, store, changes, interaction);
    }

    fn compute_layout(&mut self, store: &NodeStore, root: NodeId, viewport: Viewport) -> bool {
        TaffyStoreLayout::compute_layout(self, store, root, viewport)
    }

    fn compute_layout_with_interaction(
        &mut self,
        store: &NodeStore,
        root: NodeId,
        viewport: Viewport,
        interaction: Option<&InteractionTracker>,
    ) -> bool {
        TaffyStoreLayout::compute_layout_with_interaction(self, store, root, viewport, interaction)
    }

    fn sync_interaction_paragraphs(
        &mut self,
        store: &NodeStore,
        interaction: &InteractionTracker,
        dirty_nodes: &[NodeId],
    ) -> (&[NodeId], &[NodeId]) {
        TaffyStoreLayout::sync_interaction_paragraphs(self, store, interaction, dirty_nodes)
    }

    fn paragraphs(&self) -> Option<&ParagraphStore> {
        Some(TaffyStoreLayout::paragraphs(self))
    }

    fn paragraphs_mut(&mut self) -> Option<&mut ParagraphStore> {
        Some(&mut self.paragraphs)
    }

    fn measure_root(
        &mut self,
        store: &NodeStore,
        root: NodeId,
        constraints: SizeConstraints,
        ideal: bool,
    ) -> SurfaceMeasure {
        TaffyStoreLayout::measure_root(self, store, root, constraints, ideal)
    }

    fn layout_of(&self, id: NodeId) -> Option<LayoutRect> {
        TaffyStoreLayout::layout_of(self, id)
    }

    fn set_capture_box_edges(&mut self, enabled: bool) {
        TaffyStoreLayout::set_capture_box_edges(self, enabled);
    }

    fn capture_box_edges(&self) -> bool {
        TaffyStoreLayout::capture_box_edges(self)
    }

    fn box_edges_of(&self, id: NodeId) -> Option<ResolvedBoxEdges> {
        TaffyStoreLayout::box_edges_of(self, id)
    }

    fn set_text_measurer(&mut self, measurer: Arc<dyn TextMeasurer>) {
        TaffyStoreLayout::set_text_measurer(self, measurer);
    }

    fn reset(&mut self) {
        TaffyStoreLayout::reset(self);
    }

    fn set_media_env(&mut self, env: MediaEnv) -> bool {
        TaffyStoreLayout::set_media_env(self, env)
    }

    fn visit_responsive_patches<'a>(
        &self,
        store: &'a NodeStore,
        id: NodeId,
        f: &mut dyn FnMut(ConditionalTier, RowPatchView<'a>),
    ) {
        TaffyStoreLayout::visit_responsive_patches(self, store, id, f);
    }

    fn responsive_epoch(&self) -> u64 {
        self.responsive_epoch
    }

    fn is_show_on_hidden(&self, store: &NodeStore, id: NodeId) -> bool {
        self.responsive_node_count() > 0
            && super::responsive::is_node_show_on_hidden(store, id, &self.media_env())
    }
}
