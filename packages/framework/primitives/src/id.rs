//! Deterministic per-instance ID generation for WAI-ARIA relationships (`aria-controls`,
//! `aria-labelledby`, `aria-describedby`).

use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// Returns a stable, unique ID string for the current component instance.
///
/// Uses `explicit` when provided and non-empty; otherwise allocates a monotonic `<prefix>-<n>`.
#[inline]
pub fn use_instance_id(prefix: &str, explicit: Option<&str>) -> String {
    if let Some(id) = explicit
        && !id.is_empty()
    {
        return id.to_owned();
    }
    let n = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    format!("{prefix}-{n}")
}
