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
        for (slot, id) in paras.text_overflow_roots() {
            let (left, top, width) = self.layout.layout_of(id).map_or((0.0, 0.0, f32::NAN), |rect| {
                let (left, top, right, _) = self.paragraph_content_insets(store, id, rect.width);
                (left, top, rect.width - left - right)
            });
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
