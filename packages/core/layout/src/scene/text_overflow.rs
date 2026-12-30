//! Applies the paragraphs' `text-overflow` cuts once layout is current (the cut itself lives in
//! `paragraph::overflow`): each cut needs its paragraph's laid-out content width.

use nativeview_store::NodeStore;

use crate::{ParagraphStore, StoreLayoutEngine};

use super::LaidOutScene;

impl<L: StoreLayoutEngine> LaidOutScene<L> {
    /// Re-applies `text-overflow` cuts after a layout pass (`ran`) or any paragraph recompile.
    /// Cuts whose paragraph and content width are unchanged cost no measurement.
    pub(crate) fn apply_text_overflow(&mut self, store: &NodeStore, ran: bool) {
        let Some(paras) = self.layout.paragraphs() else {
            return;
        };
        if !ran && paras.epoch() == self.text_overflow_epoch {
            return;
        }
        let mut roots = core::mem::take(&mut self.text_overflow_roots);
        let mut insets = core::mem::take(&mut self.text_overflow_insets);
        roots.clear();
        insets.clear();
        let viewport_width = Some(self.viewport.width).filter(|w| w.is_finite() && *w > 0.0);
        for (slot, id) in paras.text_overflow_roots() {
            let (left, top, width) =
                self.style_cascade().paragraph_content_box(store, id, viewport_width, |n| self.layout.laid_out_width_of(n));
            roots.push((slot, width));
            insets.push((slot, left, top));
        }
        if !roots.is_empty()
            && let Some(paras) = self.layout.paragraphs_mut()
        {
            for &(slot, left, top) in &insets {
                paras.set_overflow_content_insets(slot, left, top);
            }
            paras.apply_text_overflow(store, &*self.text_measurer, &roots);
            self.layout.reconcile_clipped_placeholders(store);
        }
        self.text_overflow_roots = roots;
        self.text_overflow_insets = insets;
        self.text_overflow_epoch = self.layout.paragraphs().map_or(0, ParagraphStore::epoch);
    }
}
