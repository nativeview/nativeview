//! Publishes every resource override of a frame (an in-flight corner-shape or filter transition:
//! `ScenePublishOverrides::resources`) as a runtime-owned resource, so every host reads the
//! animated `Visual::border_shape`, `filter` or `backdrop_filter` through `resource_payload` like
//! an authored one.
//!
//! The resources live outside the store, under ids of generation
//! [`ResourceId::PUBLISHED_GENERATION`], which no store ever assigns, so they never collide with
//! the app's or a wire replica's resources. Each animating `(node, field)` owns two of them and
//! alternates per frame: the published `Visual` word changes every frame, so hosts that re-read
//! resources only for dirty rows see the new value, and every rewritten id is listed in
//! `dirty_resources` for hosts that cache by id. A pair is freed on the first publish without its
//! override. Payloads are validated against the field's resource kind; invalid ones are dropped.
//! Steady state performs zero allocations.

use nativeview_abi::hash::HashMap;
use nativeview_abi::{Key64, ResourceOverrideRecord};
use nativeview_engine::{
    NodePublishOverride, ScenePublishOverrides, OVERRIDE_RESOURCES, OVERRIDE_RES_BORDER_SHAPE,
    OVERRIDE_RES_BOX_BORDERS, OVERRIDE_RES_FIELDS,
};
use nativeview_store::{FlatResource, NodeId, ResourceId, words_as_le_bytes};
use nativeview_tables::filter::FilterListRes;
use nativeview_tables::shape::BoxShapeRes;
use nativeview_tables::tables::{BoxBorders, MaskImageRes};

/// Resource kind of each `OVERRIDE_RES_*` field.
const FIELD_KINDS: [Key64; OVERRIDE_RES_FIELDS] = [
    BoxShapeRes::KIND,
    FilterListRes::KIND,
    FilterListRes::KIND,
    BoxBorders::KIND,
    MaskImageRes::KIND,
];

/// Whether `words` is a valid payload of `kind`.
fn valid(kind: Key64, words: &[u32]) -> bool {
    if kind == BoxShapeRes::KIND {
        BoxShapeRes::validate(words)
    } else if kind == FilterListRes::KIND {
        FilterListRes::validate(words)
    } else if kind == BoxBorders::KIND {
        BoxBorders::validate(words)
    } else {
        kind == MaskImageRes::KIND && MaskImageRes::validate(words)
    }
}

#[derive(Debug, Clone, Copy)]
struct Slots {
    /// Owned buffer slots, alternated per frame.
    slots: [u32; 2],
    /// Index into `slots` published last.
    front: u8,
    /// Publish generation this pair was last written in.
    seen: u64,
}

#[derive(Debug, Default)]
struct Buffer {
    kind: Key64,
    words: Vec<u32>,
}

/// Runtime-owned published resources of the resource overrides of one surface.
#[derive(Debug, Default)]
pub(crate) struct OverrideResources {
    pairs: HashMap<(NodeId, u32), Slots>,
    /// Persistent double-buffered slots for cascade-synthesized resources (`BoxShapeRes` from
    /// composable `corner_shape`/`corners_logical` and merged/palette-resolved `BoxBorders`).
    cascade_pairs: HashMap<(NodeId, u32), Slots>,
    /// Payloads by slot (`slot + 1` is the published resource index).
    buffers: Vec<Buffer>,
    free: Vec<u32>,
    generation: u64,
    /// Raw ids rewritten by the last [`Self::materialize`] or cascade synthesis (published as dirty).
    rewritten: Vec<u32>,
}

impl OverrideResources {
    /// Publishes every valid resource override of `out` into its pair's back buffer and stores
    /// the published id in the node's entry (`NodePublishOverride::resources`, adding an entry
    /// with only [`OVERRIDE_RESOURCES`] when the hook emitted none), then frees the pairs of
    /// `(node, field)`s no longer overridden.
    pub(crate) fn materialize(&mut self, out: &mut ScenePublishOverrides) {
        self.rewritten.clear();
        if self.pairs.is_empty() && out.resources.is_empty() {
            return;
        }
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        for i in 0..out.resources.len() {
            let rec: ResourceOverrideRecord = out.resources[i];
            let field = rec.field as usize;
            let kind = Key64(rec.kind);
            if rec.node.is_null() || field >= OVERRIDE_RES_FIELDS || FIELD_KINDS[field] != kind {
                continue;
            }
            let words = out.resource_payload(&rec);
            if !valid(kind, words) {
                continue;
            }
            let pair = match self.pairs.get_mut(&(rec.node, rec.field)) {
                Some(p) => p,
                None => {
                    let slots = [self.alloc(), self.alloc()];
                    self.pairs.entry((rec.node, rec.field)).or_insert(Slots { slots, front: 1, seen: generation })
                }
            };
            let back = 1 - pair.front;
            pair.front = back;
            pair.seen = generation;
            let slot = pair.slots[usize::from(back)];
            let buf = &mut self.buffers[slot as usize];
            buf.kind = kind;
            buf.words.clear();
            buf.words.extend_from_slice(words);
            let id = published_id(slot);
            self.rewritten.push(id.0);
            let entry = match out.entries.iter_mut().rposition(|e| e.node == rec.node) {
                Some(j) => &mut out.entries[j],
                None => {
                    out.entries.push(NodePublishOverride::new(rec.node));
                    out.entries.last_mut().expect("just pushed")
                }
            };
            entry.mask |= OVERRIDE_RESOURCES;
            entry.resources[field] = id;
        }
        let Self { pairs, free, buffers, .. } = self;
        pairs.retain(|_, p| {
            if p.seen == generation {
                return true;
            }
            for slot in p.slots {
                buffers[slot as usize].words.clear();
                free.push(slot);
            }
            false
        });
    }

    fn alloc(&mut self) -> u32 {
        self.free.pop().unwrap_or_else(|| {
            self.buffers.push(Buffer::default());
            (self.buffers.len() - 1) as u32
        })
    }

    /// Publishes or updates a cascade-synthesized resource for `(node, field)`.
    ///
    /// If the current front slot already holds identical `(kind, words)`, returns its existing
    /// [`ResourceId`] without flipping buffers or marking `dirty_resources`. Otherwise writes into
    /// the back slot, flips `front`, records the new id in `rewritten`, and returns it.
    pub(crate) fn publish_cascade(
        &mut self,
        node: NodeId,
        field: u32,
        kind: Key64,
        words: &[u32],
    ) -> ResourceId {
        if node.is_null()
            || (field as usize) >= OVERRIDE_RES_FIELDS
            || FIELD_KINDS[field as usize] != kind
            || !valid(kind, words)
        {
            return ResourceId::NONE;
        }
        if let Some(pair) = self.cascade_pairs.get_mut(&(node, field)) {
            let cur_slot = pair.slots[usize::from(pair.front)];
            let cur_buf = &self.buffers[cur_slot as usize];
            if cur_buf.kind == kind && cur_buf.words.as_slice() == words {
                return published_id(cur_slot);
            }
            let back = 1 - pair.front;
            pair.front = back;
            let slot = pair.slots[usize::from(back)];
            let buf = &mut self.buffers[slot as usize];
            buf.kind = kind;
            buf.words.clear();
            buf.words.extend_from_slice(words);
            let id = published_id(slot);
            self.rewritten.push(id.0);
            return id;
        }
        let slots = [self.alloc(), self.alloc()];
        let slot = slots[0];
        let buf = &mut self.buffers[slot as usize];
        buf.kind = kind;
        buf.words.clear();
        buf.words.extend_from_slice(words);
        self.cascade_pairs
            .insert((node, field), Slots { slots, front: 0, seen: 0 });
        let id = published_id(slot);
        self.rewritten.push(id.0);
        id
    }

    /// Releases the cascade-synthesized resource slot for `(node, field)`, if any.
    #[inline]
    pub(crate) fn remove_cascade(&mut self, node: NodeId, field: u32) {
        if let Some(pair) = self.cascade_pairs.remove(&(node, field)) {
            for slot in pair.slots {
                self.buffers[slot as usize].words.clear();
                self.free.push(slot);
            }
        }
    }

    /// Releases all cascade-synthesized resource slots belonging to `node`.
    #[inline]
    pub(crate) fn remove_cascade_node(&mut self, node: NodeId) {
        if self.cascade_pairs.is_empty() {
            return;
        }
        self.remove_cascade(node, OVERRIDE_RES_BORDER_SHAPE);
        self.remove_cascade(node, OVERRIDE_RES_BOX_BORDERS);
    }

    /// Releases every cascade-synthesized resource slot (called on full rebuild / scene reset).
    pub(crate) fn clear_all_cascade(&mut self) {
        if self.cascade_pairs.is_empty() {
            return;
        }
        let Self { cascade_pairs, buffers, free, .. } = self;
        for (_, pair) in cascade_pairs.drain() {
            for slot in pair.slots {
                buffers[slot as usize].words.clear();
                free.push(slot);
            }
        }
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
        let buf = self.buffers.get(id.index() - 1)?;
        (!buf.words.is_empty()).then(|| (buf.kind, words_as_le_bytes(&buf.words)))
    }
}

#[inline]
fn published_id(slot: u32) -> ResourceId {
    ResourceId::new(slot + 1, ResourceId::PUBLISHED_GENERATION)
}
