//! Zero-copy borrowed view and `FlatResource` codec for [`ContextMenuDeferred`]
//! (`nv.res.context_menu_deferred`).
//!
//! Nested `CONTEXT_MENU_ELEMENT_DEFERRED` placeholders are explicitly rejected inside deferred
//! resolution payloads to guarantee acyclic termination across all host decoders.

use nativeview_abi::Key64;
use nativeview_store::{FlatResource, ValidatedWords};

use crate::codec::{ContextMenuItemsView, skip_element, validate_elements, write_elements};
use crate::types::{CONTEXT_MENU_WIRE_VERSION, ContextMenuDeferred, CONTEXT_MENU_MAX_DEFERRED_ENTRIES};

/// Zero-copy borrowed view over a validated [`ContextMenuDeferred`] word buffer.
#[derive(Debug, Clone, Copy)]
pub struct ContextMenuDeferredView<'a> {
    words: &'a [u32],
}

impl<'a> ContextMenuDeferredView<'a> {
    /// Revision number bumped whenever new deferred entries are resolved.
    #[inline]
    pub fn revision(&self) -> u32 {
        self.words.get(1).copied().unwrap_or(0)
    }

    /// Number of resolved deferred entries in this resource.
    #[inline]
    pub fn entry_count(&self) -> usize {
        self.words.get(2).copied().unwrap_or(0) as usize
    }

    /// Finds the first resolved entry for `deferred_id` with zero heap allocations.
    pub fn find(&self, deferred_id: u32) -> Option<ContextMenuItemsView<'a>> {
        let entries = self.entry_count();
        let mut pos = 3usize;
        for _ in 0..entries {
            let id = *self.words.get(pos)?;
            let count = *self.words.get(pos + 1)? as usize;
            pos += 2;
            let start = pos;
            for _ in 0..count {
                skip_element(self.words, &mut pos)?;
            }
            if id == deferred_id {
                return Some(ContextMenuItemsView {
                    words: self.words,
                    start,
                    count,
                });
            }
        }
        None
    }
}

impl FlatResource for ContextMenuDeferred {
    const KIND: Key64 = Key64::of("nv.res.context_menu_deferred");

    type View<'a> = ContextMenuDeferredView<'a>;

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        if self.entries.len() > CONTEXT_MENU_MAX_DEFERRED_ENTRIES {
            return false;
        }
        let start = out.len();
        out.push(CONTEXT_MENU_WIRE_VERSION);
        out.push(self.revision);
        out.push(self.entries.len() as u32);
        let mut total = 0usize;
        for entry in &self.entries {
            out.push(entry.deferred_id.raw());
            out.push(entry.items.len() as u32);
            if !write_elements(&entry.items, 0, &mut total, false, out) {
                out.truncate(start);
                return false;
            }
        }
        true
    }

    fn validate(words: &[u32]) -> bool {
        if words.len() < 3 || words[0] != CONTEXT_MENU_WIRE_VERSION {
            return false;
        }
        let entry_count = words[2] as usize;
        if entry_count > CONTEXT_MENU_MAX_DEFERRED_ENTRIES {
            return false;
        }
        let mut pos = 3usize;
        let mut total = 0usize;
        for _ in 0..entry_count {
            let (Some(&_deferred_id), Some(&item_count)) = (words.get(pos), words.get(pos + 1))
            else {
                return false;
            };
            pos += 2;
            if !validate_elements(words, &mut pos, item_count as usize, 0, &mut total, false) {
                return false;
            }
        }
        pos == words.len()
    }

    #[inline]
    fn view<'a>(words: ValidatedWords<'a, Self>) -> Self::View<'a> {
        ContextMenuDeferredView {
            words: words.as_slice(),
        }
    }
}
