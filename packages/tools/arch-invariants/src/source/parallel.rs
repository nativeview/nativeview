//! One fan-out for every per-file scan.

use std::num::NonZero;
use std::sync::atomic::{AtomicUsize, Ordering};

/// `f(item, scratch)` of every item on all cores, flattened in no particular order; `scratch` is
/// one reusable buffer per worker.
pub(crate) fn flat_map<'a, T: Sync, R: Send>(items: &'a [T], f: impl Fn(&'a T, &mut Vec<u8>) -> Vec<R> + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let workers = std::thread::available_parallelism().map_or(4, NonZero::get).min(items.len()).max(1);
    std::thread::scope(|s| {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                s.spawn(|| {
                    let (mut out, mut scratch) = (Vec::new(), Vec::new());
                    while let Some(item) = items.get(next.fetch_add(1, Ordering::Relaxed)) {
                        out.extend(f(item, &mut scratch));
                    }
                    out
                })
            })
            .collect();
        handles.into_iter().flat_map(|h| h.join().unwrap_or_else(|e| std::panic::resume_unwind(e))).collect()
    })
}
