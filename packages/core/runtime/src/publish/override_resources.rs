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
use nativeview_engine::{NodePublishOverride, ScenePublishOverrides, OVERRIDE_RESOURCES, OVERRIDE_RES_FIELDS};
use nativeview_store::{FlatResource, NodeId, ResourceId, words_as_le_bytes};
use nativeview_tables::filter::FilterListRes;
use nativeview_tables::shape::BoxShapeRes;

/// Resource kind of each `OVERRIDE_RES_*` field.
const FIELD_KINDS: [Key64; OVERRIDE_RES_FIELDS] = [BoxShapeRes::KIND, FilterListRes::KIND, FilterListRes::KIND];

/// Whether `words` is a valid payload of `kind`.
fn valid(kind: Key64, words: &[u32]) -> bool {
    if kind == BoxShapeRes::KIND {
        BoxShapeRes::validate(words)
    } else {
        kind == FilterListRes::KIND && FilterListRes::validate(words)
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
    /// Payloads by slot (`slot + 1` is the published resource index).
    buffers: Vec<Buffer>,
    free: Vec<u32>,
    generation: u64,
    /// Raw ids rewritten by the last [`Self::materialize`] (published as dirty).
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
