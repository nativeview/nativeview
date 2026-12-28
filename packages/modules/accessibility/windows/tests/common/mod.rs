//! Shared `PublishedScene` test builder for `nativeview-accessibility-windows` integration tests.

use nativeview_abi::table::NvTableView;
use nativeview_abi::{NvLayoutRect, NvSceneFact, NvSceneView, NvScrollOffset, SceneFact};
use nativeview_store::{ChangeSet, NodeId, NodeStore};

pub struct PublishedScene {
    pub tables: Vec<NvTableView>,
    _dirty_buf: Vec<NodeId>,
    pub rects: Vec<NvLayoutRect>,
    pub scrolls: Vec<NvScrollOffset>,
    pub dirty_indices: Vec<u32>,
    pub removed_ids: Vec<u32>,
    pub moved_indices: Vec<u32>,
    pub dirty_resources: Vec<u32>,
    #[allow(dead_code)]
    pub box_kinds: Box<[u8]>,
    pub facts: Vec<NvSceneFact>,
    pub frame_id: u64,
    pub scene_epoch: u32,
}

impl PublishedScene {
    pub fn build(
        store: &NodeStore,
        changes: &ChangeSet,
        frame_id: u64,
        scene_epoch: u32,
        scrolls: Vec<NvScrollOffset>,
    ) -> Self {
        let mut tables = Vec::new();
        let mut dirty_buf = Vec::new();
        store.publish_table_views(changes, &mut tables, &mut dirty_buf);
        let cap = store.node_rows().len();
        let rects = (0..cap)
            .map(|i| NvLayoutRect {
                x: 0.0,
                y: (i as f32) * 32.0,
                width: 320.0,
                height: 28.0,
            })
            .collect();
        let mut dirty_indices: Vec<u32> = changes
            .created
            .iter()
            .chain(changes.touched.iter())
            .chain(changes.children.iter())
            .map(|id| id.index() as u32)
            .collect();
        dirty_indices.sort_unstable();
        dirty_indices.dedup();
        let removed_ids = changes.removed.iter().map(|id| id.raw()).collect();
        Self {
            tables,
            _dirty_buf: dirty_buf,
            rects,
            scrolls,
            dirty_indices,
            removed_ids,
            moved_indices: Vec::new(),
            dirty_resources: Vec::new(),
            box_kinds: Box::default(),
            facts: Vec::new(),
            frame_id,
            scene_epoch,
        }
    }

    #[allow(dead_code)]
    pub fn with_box_kinds(mut self, kinds: Vec<u8>) -> Self {
        self.box_kinds = kinds.into_boxed_slice();
        self.facts.clear();
        if !self.box_kinds.is_empty() {
            self.facts.push(NvSceneFact {
                fact_id: nativeview_abi::Key64(SceneFact::BoxKinds.spec().id),
                stride: 1,
                count: self.box_kinds.len() as u32,
                data: self.box_kinds.as_ptr(),
            });
        }
        self
    }

    pub fn view(&self, store: &NodeStore) -> NvSceneView {
        let rows = store.node_rows();
        NvSceneView {
            frame_id: self.frame_id,
            scene_epoch: self.scene_epoch,
            node_capacity: rows.len() as u32,
            dirty_count: self.dirty_indices.len() as u32,
            removed_count: self.removed_ids.len() as u32,
            moved_count: self.moved_indices.len() as u32,
            dirty_resource_count: self.dirty_resources.len() as u32,
            text_slab_len: store.text_slab().len() as u32,
            children_slab_len: store.children_slab().len() as u32,
            table_count: self.tables.len() as u32,
            scroll_count: self.scrolls.len() as u32,
            fact_count: self.facts.len() as u32,
            rows: rows.as_ptr().cast(),
            rects: self.rects.as_ptr(),
            text_slab: store.text_slab().as_ptr(),
            children_slab: store.children_slab().as_ptr().cast(),
            dirty_indices: self.dirty_indices.as_ptr(),
            removed_ids: self.removed_ids.as_ptr(),
            moved_indices: self.moved_indices.as_ptr(),
            dirty_resources: self.dirty_resources.as_ptr(),
            tables: self.tables.as_ptr(),
            scroll_offsets: self.scrolls.as_ptr(),
            facts: self.facts.as_ptr(),
            ..NvSceneView::default()
        }
    }
}
