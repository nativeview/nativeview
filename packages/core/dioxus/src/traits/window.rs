//! Zero-allocation decoding and surgical [`ReactiveTraitStore`] dispatch for canonical
//! `SERVICE_WINDOW` inset push events (`KeyboardInsets`, `SafeAreaInsets`).

pub use nativeview_interop::traits::{
    decode_keyboard_insets_payload, decode_safe_area_insets_payload, WindowTraitDispatch,
};
use nativeview_interop::traits::{dispatch_window_inset_records, SafeAreaInsets, WindowInsetSink};
use nativeview_tables::keyboard::KeyboardInsets;

use crate::traits::ReactiveTraitStore;

impl WindowInsetSink for ReactiveTraitStore {
    #[inline]
    fn set_keyboard_insets(&self, insets: KeyboardInsets) -> bool {
        self.set::<KeyboardInsets>(insets)
    }

    #[inline]
    fn set_safe_area_insets(&self, insets: SafeAreaInsets) -> bool {
        self.set::<SafeAreaInsets>(insets)
    }
}

/// Scans `batch` with zero heap allocations, updating `traits` directly for canonical
/// `SERVICE_WINDOW` inset push records. Caller must execute inside `ScopeId::ROOT`.
#[inline]
pub(crate) fn apply_window_inset_records(
    batch: &[u8],
    traits: &ReactiveTraitStore,
) -> Option<WindowTraitDispatch> {
    dispatch_window_inset_records(batch, traits)
}
