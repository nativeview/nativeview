//! The time stamps of input events.

use std::cell::Cell;
use std::time::{SystemTime, UNIX_EPOCH};

thread_local! {
    static INPUT_TIME_US: Cell<Option<u64>> = const { Cell::new(None) };
}

/// Stamps the input this thread handles with `us` instead of the wall clock, until it is called
/// with `None`. For tests of gestures whose result depends on their speed: how long a machine takes
/// to render between two moves must not change the velocity of a flick.
#[doc(hidden)]
pub fn set_input_time_us(us: Option<u64>) {
    INPUT_TIME_US.set(us);
}

#[inline]
pub(crate) fn now_us() -> u64 {
    if let Some(us) = INPUT_TIME_US.get() {
        return us;
    }
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_micros() as u64)
        .unwrap_or(0)
}
