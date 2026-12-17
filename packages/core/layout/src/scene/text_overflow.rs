//! Applies the paragraphs' `text-overflow` cuts once layout is current (the cut itself lives in
//! `paragraph::overflow`): each cut needs its paragraph's laid-out content width.

use nativeview_store::NodeStore;

use crate::{ParagraphStore, StoreLayoutEngine};

use super::{LaidOutScene, cascade_of};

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
        roots.clear();
        let cascade = cascade_of(&self.layout, &self.interaction);
        for (slot, id) in paras.text_overflow_roots() {
            let width = self.layout.layout_of(id).map_or(f32::NAN, |rect| {
                let (left, _, right, _) = cascade.paragraph_content_insets(store, id, rect.width);
                rect.width - left - right
            });
            roots.push((slot, width));
        }
        if !roots.is_empty()
            && let Some(paras) = self.layout.paragraphs_mut()
        {
            paras.apply_text_overflow(store, &*self.text_measurer, &roots);
        }
        self.text_overflow_roots = roots;
        self.text_overflow_epoch = self.layout.paragraphs().map_or(0, ParagraphStore::epoch);
    }
}
