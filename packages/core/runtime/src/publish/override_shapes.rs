//! Publishes the rect-like border shape of every `OVERRIDE_BORDER_SHAPE` override (an in-flight
//! corner-shape transition) as a runtime-owned `nv.res.box_shape` resource, so every host reads
//! the animated shape through `Visual::border_shape` and `resource_payload` like an authored one.
//!
//! The resources live outside the store, under ids of generation
//! [`ResourceId::PUBLISHED_GENERATION`], which no store ever assigns, so they never collide with
//! the app's or a wire replica's resources. Each animating node owns two of them and alternates
//! per frame: the published `Visual::border_shape` word changes every frame, so hosts that re-read
//! resources only for dirty rows see the new shape, and every rewritten id is listed in
//! `dirty_resources` for hosts that cache by id. A node's resources are freed on the first publish
//! without its override. Steady state performs zero allocations.

use nativeview_abi::hash::HashMap;
use nativeview_abi::Key64;
use nativeview_engine::{NodePublishOverride, OVERRIDE_BORDER_SHAPE};
use nativeview_store::{FlatResource, NodeId, ResourceId, words_as_le_bytes};
use nativeview_tables::shape::{BoxShapeRes, RectShapeWords};

#[derive(Debug, Clone, Copy)]
struct NodeShapes {
    /// Owned buffer slots, alternated per frame.
    slots: [u32; 2],
    /// Index into `slots` published last.
    front: u8,
    /// Publish generation this node was last written in.
    seen: u64,
}

/// Runtime-owned published resources of the border-shape overrides of one surface.
#[derive(Debug, Default)]
pub(crate) struct OverrideShapes {
    nodes: HashMap<NodeId, NodeShapes>,
    /// Encoded shapes by slot (`slot + 1` is the published resource index).
    buffers: Vec<RectShapeWords>,
    free: Vec<u32>,
    generation: u64,
    /// Raw ids rewritten by the last [`Self::materialize`] (published as dirty).
    rewritten: Vec<u32>,
}

impl OverrideShapes {
    /// Encodes the shape of every `OVERRIDE_BORDER_SHAPE` entry into its node's back buffer and
    /// stores its published id in `entry.border_shape_res` (dropping the channel when the shape
    /// does not encode), then frees the buffers of nodes no longer overridden.
    pub(crate) fn materialize(&mut self, entries: &mut [NodePublishOverride]) {
        self.rewritten.clear();
        if self.nodes.is_empty() && !entries.iter().any(|e| (e.mask & OVERRIDE_BORDER_SHAPE) != 0) {
            return;
        }
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        for entry in entries.iter_mut().filter(|e| (e.mask & OVERRIDE_BORDER_SHAPE) != 0) {
            let words = entry.border_shape.to_words();
            if words.len == 0 {
                entry.mask &= !OVERRIDE_BORDER_SHAPE;
                entry.border_shape_res = ResourceId::NONE;
                continue;
            }
            let node = match self.nodes.get_mut(&entry.node) {
                Some(n) => n,
                None => {
                    let slots = [self.alloc(), self.alloc()];
                    self.nodes.entry(entry.node).or_insert(NodeShapes { slots, front: 1, seen: generation })
                }
            };
            let back = 1 - node.front;
            node.front = back;
            node.seen = generation;
            let slot = node.slots[usize::from(back)];
            self.buffers[slot as usize] = words;
            let id = published_id(slot);
            entry.border_shape_res = id;
            self.rewritten.push(id.0);
        }
        let Self { nodes, free, buffers, .. } = self;
        nodes.retain(|_, n| {
            if n.seen == generation {
                return true;
            }
            for slot in n.slots {
                buffers[slot as usize].len = 0;
                free.push(slot);
            }
            false
        });
    }

    fn alloc(&mut self) -> u32 {
        self.free.pop().unwrap_or_else(|| {
            self.buffers.push(RectShapeWords::default());
            (self.buffers.len() - 1) as u32
        })
    }

    /// Raw ids of the resources the last [`Self::materialize`] rewrote.
    #[inline]
    pub(crate) fn rewritten(&self) -> &[u32] {
        &self.rewritten
    }

    /// Kind and payload bytes of published override resource `id` (`None` unless `id` is one).
    pub(crate) fn payload(&self, id: ResourceId) -> Option<(Key64, &[u8])> {
        if id.generation() != ResourceId::PUBLISHED_GENERATION || id.index() == 0 {
            return None;
        }
        let words = self.buffers.get(id.index() - 1)?.as_slice();
        (!words.is_empty()).then(|| (BoxShapeRes::KIND, words_as_le_bytes(words)))
    }
}

#[inline]
fn published_id(slot: u32) -> ResourceId {
    ResourceId::new(slot + 1, ResourceId::PUBLISHED_GENERATION)
}
