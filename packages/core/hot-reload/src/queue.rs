//! Flat bounded reusable arena ([`PendingHotPatchQueue`]) for queued
//! [`HotPatchMsg::TemplatePatch`] updates.

use core::ops::Range;

use nativeview_engine::HotPatchMsg;
use nativeview_store::Transaction;

use crate::apply::apply_hot_patch_inner;
use crate::{AnchorKey, HotPatchIndex};

/// Maximum queued hot patches retained before rejecting overflow (forces Tier-2 fallback).
pub const MAX_QUEUED_PATCHES: usize = 256;

/// Maximum total arena bytes retained in [`PendingHotPatchQueue`] before rejecting overflow.
pub const MAX_QUEUE_ARENA_BYTES: usize = 256 * 1024;

/// Maximum retained backing capacities after [`PendingHotPatchQueue::clear`] drains a burst.
const MAX_RETAINED_ENTRIES_CAP: usize = 32;
const MAX_RETAINED_ARENA_BYTES: usize = 16 * 1024;

#[derive(Debug, Clone)]
struct QueuedPatchMeta {
    anchor_key: AnchorKey,
    target_test_id: Option<Range<usize>>,
    row_patch_words: Range<usize>,
    text_updates: Range<usize>,
    text_replacements: Range<usize>,
}

/// Flat bounded reusable arena for pending [`HotPatchMsg::TemplatePatch`]es.
///
/// Once warmed, pushing and draining patches performs **zero** heap allocations while capping
/// queued entries/bytes (`256` entries / `256 KiB`) and shrinking post-burst spikes on [`Self::clear`].
///
/// # Examples
///
/// ```rust
/// use nativeview_engine::HotPatchMsg;
/// use nativeview_hot_reload::PendingHotPatchQueue;
///
/// let mut queue = PendingHotPatchQueue::new();
/// assert!(queue.is_empty());
///
/// let patch = HotPatchMsg::TemplatePatch {
///     generation: 1,
///     template_key: 1,
///     node_path: Vec::new(),
///     target_test_id: None,
///     row_patch_words: Vec::new(),
///     text_updates: vec![(0, "Updated".into())],
///     text_replacements: Vec::new(),
/// };
/// assert!(queue.push(&patch));
/// assert_eq!(queue.len(), 1);
/// assert!(!queue.is_overflowed());
/// ```
#[derive(Debug, Default)]
pub struct PendingHotPatchQueue {
    entries: Vec<QueuedPatchMeta>,
    row_patch_words: Vec<u32>,
    test_ids: String,
    text_updates: Vec<(usize, Range<usize>)>,
    text_replacements: Vec<(Range<usize>, Range<usize>)>,
    text_arena: String,
    overflowed: bool,
}

impl PendingHotPatchQueue {
    /// Creates an empty queue with zero eager heap allocations.
    #[inline]
    pub const fn new() -> Self {
        Self {
            entries: Vec::new(),
            row_patch_words: Vec::new(),
            test_ids: String::new(),
            text_updates: Vec::new(),
            text_replacements: Vec::new(),
            text_arena: String::new(),
            overflowed: false,
        }
    }

    /// Returns `true` if a cap rejected a `TemplatePatch` since the last [`Self::clear`].
    ///
    /// While `overflowed` is `true`, all subsequent [`Self::push`] calls are rejected so patches
    /// can never apply out of order across a dropped intermediate patch.
    #[inline]
    pub const fn is_overflowed(&self) -> bool {
        self.overflowed
    }

    /// Returns `true` if no patches are currently queued.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Returns the number of currently queued `TemplatePatch` entries.
    #[inline]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns the total payload bytes currently stored across the queue's arenas.
    #[inline]
    pub fn arena_bytes(&self) -> usize {
        self.row_patch_words.len() * core::mem::size_of::<u32>()
            + self.test_ids.len()
            + self.text_updates.len() * core::mem::size_of::<(usize, Range<usize>)>()
            + self.text_replacements.len() * core::mem::size_of::<(Range<usize>, Range<usize>)>()
            + self.text_arena.len()
    }

    /// Retained entry-vector capacity (for memory-discipline verification).
    #[inline]
    pub fn entries_capacity(&self) -> usize {
        self.entries.capacity()
    }

    /// Retained text-arena capacity in bytes (for memory-discipline verification).
    #[inline]
    pub fn text_arena_capacity(&self) -> usize {
        self.text_arena.capacity()
    }

    /// Enqueues a [`HotPatchMsg::TemplatePatch`]. Returns `false` if `patch` is not a
    /// `TemplatePatch`, if the queue has already overflowed since the last [`Self::clear`], or
    /// if enqueueing would exceed [`MAX_QUEUED_PATCHES`] or [`MAX_QUEUE_ARENA_BYTES`].
    pub fn push(&mut self, patch: &HotPatchMsg) -> bool {
        let HotPatchMsg::TemplatePatch {
            template_key,
            target_test_id,
            row_patch_words,
            text_updates,
            text_replacements,
            ..
        } = patch
        else {
            return false;
        };
        if self.overflowed {
            return false;
        }

        let incoming_text: usize = text_updates.iter().map(|(_, t)| t.len()).sum::<usize>()
            + text_replacements
                .iter()
                .map(|(o, n)| o.len() + n.len())
                .sum::<usize>();
        let incoming_bytes = row_patch_words
            .len()
            .saturating_mul(core::mem::size_of::<u32>())
            .saturating_add(target_test_id.as_deref().map_or(0, str::len))
            .saturating_add(
                text_updates
                    .len()
                    .saturating_mul(core::mem::size_of::<(usize, Range<usize>)>()),
            )
            .saturating_add(
                text_replacements
                    .len()
                    .saturating_mul(core::mem::size_of::<(Range<usize>, Range<usize>)>()),
            )
            .saturating_add(incoming_text);
        if self.entries.len() >= MAX_QUEUED_PATCHES
            || self.arena_bytes().saturating_add(incoming_bytes) > MAX_QUEUE_ARENA_BYTES
        {
            self.overflowed = true;
            return false;
        }

        let tid_range = target_test_id.as_deref().map(|tid| {
            let s = self.test_ids.len();
            self.test_ids.push_str(tid);
            s..self.test_ids.len()
        });

        let rp_start = self.row_patch_words.len();
        self.row_patch_words.extend_from_slice(row_patch_words);
        let rp_range = rp_start..self.row_patch_words.len();

        let tu_start = self.text_updates.len();
        for (idx, text) in text_updates {
            let s = self.text_arena.len();
            self.text_arena.push_str(text);
            self.text_updates.push((*idx, s..self.text_arena.len()));
        }
        let tu_range = tu_start..self.text_updates.len();

        let tr_start = self.text_replacements.len();
        for (old_t, new_t) in text_replacements {
            let os = self.text_arena.len();
            self.text_arena.push_str(old_t);
            let oe = self.text_arena.len();
            self.text_arena.push_str(new_t);
            let ne = self.text_arena.len();
            self.text_replacements.push((os..oe, oe..ne));
        }
        let tr_range = tr_start..self.text_replacements.len();

        self.entries.push(QueuedPatchMeta {
            anchor_key: AnchorKey::new(*template_key),
            target_test_id: tid_range,
            row_patch_words: rp_range,
            text_updates: tu_range,
            text_replacements: tr_range,
        });
        true
    }

    /// Applies every queued hot patch directly onto `tx` via `index`, then clears the queue.
    pub fn apply_all(&mut self, index: &mut HotPatchIndex, tx: &mut Transaction<'_>) -> bool {
        if self.entries.is_empty() {
            self.overflowed = false;
            return false;
        }
        let mut changed = false;
        for entry in &self.entries {
            let target_test_id = entry
                .target_test_id
                .as_ref()
                .map(|r| &self.test_ids[r.clone()]);
            let row_patch_words = &self.row_patch_words[entry.row_patch_words.clone()];
            let tu_slice = &self.text_updates[entry.text_updates.clone()];
            let tr_slice = &self.text_replacements[entry.text_replacements.clone()];
            let text_arena = &self.text_arena;
            changed |= apply_hot_patch_inner(
                index,
                tx,
                entry.anchor_key,
                target_test_id,
                row_patch_words,
                tu_slice.len(),
                |i| {
                    let (idx, ref r) = tu_slice[i];
                    (idx, &text_arena[r.clone()])
                },
                tr_slice.len(),
                |i| {
                    let (ref old_r, ref new_r) = tr_slice[i];
                    (&text_arena[old_r.clone()], &text_arena[new_r.clone()])
                },
            );
        }
        self.clear();
        changed
    }

    /// Clears queued entries, resets sticky overflow state, and shrinks any post-burst
    /// over-allocated backing capacities.
    pub fn clear(&mut self) {
        self.overflowed = false;
        self.entries.clear();
        self.row_patch_words.clear();
        self.test_ids.clear();
        self.text_updates.clear();
        self.text_replacements.clear();
        self.text_arena.clear();
        if self.entries.capacity() > MAX_RETAINED_ENTRIES_CAP {
            self.entries.shrink_to(MAX_RETAINED_ENTRIES_CAP);
        }
        let u32_cap = MAX_RETAINED_ARENA_BYTES / core::mem::size_of::<u32>();
        if self.row_patch_words.capacity() > u32_cap {
            self.row_patch_words.shrink_to(u32_cap);
        }
        if self.test_ids.capacity() > MAX_RETAINED_ARENA_BYTES {
            self.test_ids.shrink_to(MAX_RETAINED_ARENA_BYTES);
        }
        if self.text_updates.capacity() > MAX_RETAINED_ENTRIES_CAP {
            self.text_updates.shrink_to(MAX_RETAINED_ENTRIES_CAP);
        }
        if self.text_replacements.capacity() > MAX_RETAINED_ENTRIES_CAP {
            self.text_replacements.shrink_to(MAX_RETAINED_ENTRIES_CAP);
        }
        if self.text_arena.capacity() > MAX_RETAINED_ARENA_BYTES {
            self.text_arena.shrink_to(MAX_RETAINED_ARENA_BYTES);
        }
    }
}
