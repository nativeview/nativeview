//! `EmojiPicker`, `InputMask` and `Wizard`, mounted.

#[cfg(feature = "text-input")]
mod emoji_picker;
#[cfg(feature = "text-input")]
mod input_mask;
mod wizard;

#[cfg(feature = "text-input")]
use std::cell::Cell;
#[cfg(feature = "text-input")]
use std::rc::Rc;

#[cfg(feature = "text-input")]
use nativeview_reactive::LocalSignal;
#[cfg(feature = "text-input")]
use nativeview_ui::prelude::*;
#[cfg(feature = "text-input")]
use nativeview_view::{AnyView, Show};

#[cfg(feature = "text-input")]
use crate::common::UiHarness;

#[cfg(feature = "text-input")]
#[test]
fn wave8a1_controls_unmount_disposed_scope_cleanly() {
    let mounted: Rc<Cell<Option<LocalSignal<bool>>>> = Rc::new(Cell::new(None));
    let m_slot = Rc::clone(&mounted);

    let mut h = UiHarness::new(move || {
        let sig = LocalSignal::new(true);
        m_slot.set(Some(sig));
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(Show::new(
                move || sig.get(),
                move || {
                    AnyView::new((
                        EmojiPicker::builder().test_id("um-ep").build(),
                        InputMask::builder()
                            .test_id("um-im")
                            .pattern(MaskPattern::us_phone())
                            .build(),
                        InlineEdit::builder().test_id("um-ie").value("Hi").build(),
                    ))
                },
            )))
            .build()
    });

    assert!(h.maybe_find("um-ep-grid").is_some());
    assert!(h.maybe_find("um-im").is_some());
    assert!(h.maybe_find("um-ie-read").is_some());

    let sig = mounted.get().expect("mounted sig");
    h.surface.in_root_scope(|| sig.set(false));
    h.render();
    assert!(h.maybe_find("um-ep-grid").is_none());
    assert!(h.maybe_find("um-im").is_none());
    assert!(h.maybe_find("um-ie-read").is_none());
}
