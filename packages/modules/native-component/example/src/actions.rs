//! Pure state mutations for controls and host-emitted `RatingCard` events.

use nativeview_reactive::SharedSignalHandle;

use crate::rating_card::{RatingCardRateEvent, RatingCardVariant};
use crate::state::{ShowcaseState, ACCENT_PRESETS, TITLE_PRESETS};

/// Increments the rating up to `max_rating`.
pub fn increment_rating(state: &SharedSignalHandle<ShowcaseState>) {
    state.with_mut(|st| {
        st.rating = (st.rating + 1).clamp(0, st.max_rating);
        st.last_op = format!("Rating -> {}/{}", st.rating, st.max_rating);
    });
}

/// Decrements the rating down to `0`.
pub fn decrement_rating(state: &SharedSignalHandle<ShowcaseState>) {
    state.with_mut(|st| {
        st.rating = (st.rating - 1).clamp(0, st.max_rating);
        st.last_op = format!("Rating -> {}/{}", st.rating, st.max_rating);
    });
}

/// Toggles whether the host `RatingCard` accepts direct interaction.
pub fn toggle_interactive(state: &SharedSignalHandle<ShowcaseState>) {
    state.with_mut(|st| {
        st.interactive = !st.interactive;
        st.highlight_opacity = if st.interactive { 1.0 } else { 0.55 };
        st.last_op = format!("Interactive -> {}", st.interactive);
    });
}

/// Switches between `Compact` and `Detailed` variants.
pub fn toggle_variant(state: &SharedSignalHandle<ShowcaseState>) {
    state.with_mut(|st| {
        st.variant = match st.variant {
            RatingCardVariant::Detailed => RatingCardVariant::Compact,
            RatingCardVariant::Compact => RatingCardVariant::Detailed,
        };
        st.last_op = format!("Variant -> {}", st.variant.as_str());
    });
}

/// Cycles the card title through `TITLE_PRESETS`.
pub fn cycle_title(state: &SharedSignalHandle<ShowcaseState>) {
    state.with_mut(|st| {
        st.title_index = (st.title_index + 1) % TITLE_PRESETS.len();
        st.last_op = format!("Title -> {}", st.title());
    });
}

/// Selects one of the built-in accent color presets.
pub fn select_accent(state: &SharedSignalHandle<ShowcaseState>, index: usize) {
    state.with_mut(|st| {
        st.accent_index = index % ACCENT_PRESETS.len();
        st.last_op = format!("Accent -> {}", st.accent().label);
    });
}

/// Applies a typed `onRate` event emitted by a host factory.
pub fn apply_rate_event(state: &SharedSignalHandle<ShowcaseState>, event: RatingCardRateEvent) {
    state.with_mut(|st| {
        let clamped = event.rating.clamp(0, st.max_rating);
        st.rating = clamped;
        st.rate_event_count = st.rate_event_count.saturating_add(1);
        st.last_event = format!(
            "onRate(rating={}, prev={}, source={})",
            event.rating, event.previous_rating, event.source
        );
        st.last_op = format!("Host onRate ({})", event.source);
    });
}

/// Applies a payload-less `onReset` event emitted by a host factory.
pub fn apply_reset_event(state: &SharedSignalHandle<ShowcaseState>) {
    state.with_mut(|st| {
        st.rating = 0;
        st.reset_event_count = st.reset_event_count.saturating_add(1);
        st.last_event = "onReset()".to_owned();
        st.last_op = "Host onReset".to_owned();
    });
}
