//! Wave 8A-1 UI integration tests covering standard controls (`EmojiPicker`, `InputMask`,
//! `Wizard`) and Apple-grade craft primitives (`MediaHeader`, `InlineEdit`, `Marquee`,
//! `ToastViewport` reverse-swipe rubber-band, `ScrollArea`/`Sheet` scrollbar gutter,
//! `plus-lighter` chromatic muted text, concentric nested radii, and zero-shift hover rings).

mod controls;
mod craft;

use nativeview_abi::{EventBatchBuf, TimestampUs};
use nativeview_tables::tables::{FocusRequestToken, Interaction};

use crate::common::UiHarness;

/// The focus request of a node. It changes whenever something asks the host to focus the node.
fn focus_request(h: &UiHarness, test_id: &str) -> FocusRequestToken {
    h.surface
        .store()
        .try_row::<Interaction>(h.find(test_id))
        .map_or(FocusRequestToken::None, |i| i.focus_request())
}

/// Dispatches what `push` writes, at `N` consecutive times, as one host batch.
fn send<const N: usize>(
    h: &mut UiHarness,
    push: impl FnOnce(&mut EventBatchBuf, [TimestampUs; N]),
) {
    let times = std::array::from_fn(|_| TimestampUs(h.next_ts()));
    let mut batch = EventBatchBuf::new();
    push(&mut batch, times);
    let _ = h.dispatch_events(batch.as_validated());
    h.render();
}
