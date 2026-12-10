//! Exit completion: motion backends report a settled exit with [`settle_exit`]; whoever started
//! the exit (normally [`crate::Presence`]) registered a listener with [`on_exit_settled`].
//!
//! The registry is a static of the image that links `nativeview-motion`. A report reaches its
//! listener from any thread (the native `SurfaceRuntime` tick thread, a Skia frame hook, or a
//! browser promise callback). Native hosts run the declarative tick hook from the app's own image
//! (`install_tick_hooks`), so the hook and `Presence` share this registry.

use std::sync::Mutex;

use nativeview_abi::hash::HashMap;

use super::resource::ExitToken;

type Listener = Box<dyn FnOnce() + Send>;

static LISTENERS: Mutex<Option<HashMap<ExitToken, Listener>>> = Mutex::new(None);

fn with_listeners<R>(f: impl FnOnce(&mut HashMap<ExitToken, Listener>) -> R) -> R {
    let mut guard = LISTENERS.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(HashMap::default))
}

/// Registers `listener`, called once when a backend reports `token`'s exit as settled.
/// Replaces an earlier listener for the same token.
pub fn on_exit_settled(token: ExitToken, listener: impl FnOnce() + Send + 'static) {
    with_listeners(|map| map.insert(token, Box::new(listener)));
}

/// Drops `token`'s listener without calling it (the exit was cancelled).
pub fn forget_exit(token: ExitToken) {
    // Drop the listener outside the lock: its captures may run arbitrary `Drop` code.
    let removed = with_listeners(|map| map.remove(&token));
    drop(removed);
}

/// Reports that `token`'s exit animation settled. Calls its listener (outside the registry lock);
/// later reports and reports for cancelled exits do nothing.
pub fn settle_exit(token: ExitToken) {
    let listener = with_listeners(|map| map.remove(&token));
    if let Some(listener) = listener {
        listener();
    }
}

/// Whether `token` still waits for a backend report.
pub fn is_exit_pending(token: ExitToken) -> bool {
    with_listeners(|map| map.contains_key(&token))
}
