//! Live `wasm32` flushing of compiled CSS into the document's single NV cascade
//! ([`crate::document_host`]): `base reset -> structural (.nv-c-*) -> @media (.nv-m-*) -> state
//! tiers (Group < Semantic < FocusWithin < Hover < Focus < FocusVisible < Active < DragOver < Disabled)`.

use crate::stylesheet::StyleSheetCache;

impl StyleSheetCache {
    /// Returns `true` when any compiled CSS rules are queued and not yet flushed to the DOM.
    #[inline]
    pub(crate) fn has_pending_rules(&self) -> bool {
        !self.pending_blocks.is_empty()
            || !self.pending_structural.is_empty()
            || !self.pending_media.is_empty()
            || self.pending_state.iter().any(|tier| !tier.is_empty())
    }

    /// Flushes all pending compiled CSS rules into `doc`'s shared cascade.
    pub fn flush_to_dom(&mut self, doc: &web_sys::Document) {
        let blocks = std::mem::take(&mut self.pending_blocks);
        let structural = std::mem::take(&mut self.pending_structural);
        let media = std::mem::take(&mut self.pending_media);
        let states = std::mem::take(&mut self.pending_state);
        let [s0, s1, s2, s3, s4, s5, s6, s7, s8] = &states;
        crate::document_host::flush_document_styles(
            doc,
            &blocks,
            [&structural, &media, s0, s1, s2, s3, s4, s5, s6, s7, s8],
        );
    }
}
