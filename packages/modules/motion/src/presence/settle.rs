//! Exit completion: motion backends report a settled exit with [`settle_exit`]; whoever started
//! the exit (normally [`crate::Presence`]) registered a listener with [`on_exit_settled`].
//!
//! The registry is a static of the image that links `nativeview-motion`. A report reaches its
//! listener from any thread (the native `SurfaceRuntime` tick thread, a Skia frame hook, or a
//! browser promise callback).
//!
//! Native hosts load the declarative tick hook from `libnv_motion`, a different image than the
//! app's Rust view code, so the hook's registry is not the one `Presence` listens on. A hook
//! installed through `nv_motion_install_declarative_hook` therefore reports exits as a Direct-FFI
//! push event ([`EXIT_SETTLED_SERVICE`] / [`EXIT_SETTLED_EVENT`], payload
//! [`encode_exit_settled`]) into the runtime's process-wide event hub, and `Presence` feeds every
//! delivered event to [`settle_exit`] through [`settle_exit_event`].

use std::sync::Mutex;

use nativeview_abi::hash::HashMap;
use nativeview_abi::{HostServiceId, Key64};

use super::resource::ExitToken;

type Listener = Box<dyn FnOnce() + Send>;

static LISTENERS: Mutex<Option<HashMap<ExitToken, Listener>>> = Mutex::new(None);

fn with_listeners<R>(f: impl FnOnce(&mut HashMap<ExitToken, Listener>) -> R) -> R {
    let mut guard = LISTENERS.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(HashMap::default))
}

/// Direct-FFI service of the settled-exit push event (high bit set, so it never collides with a
/// hybrid module's small `interface_id`).
pub const EXIT_SETTLED_SERVICE: HostServiceId =
    HostServiceId((Key64::of("nv.motion.presence").0 >> 32) as u32 | 0x8000_0000);
const _: () = assert!(EXIT_SETTLED_SERVICE.0 >= 0x8000_0000);

/// Event id of the settled-exit push event in [`EXIT_SETTLED_SERVICE`].
pub const EXIT_SETTLED_EVENT: u32 = 1;

/// Payload of the settled-exit push event: the token, little-endian.
#[inline]
pub const fn encode_exit_settled(token: ExitToken) -> [u8; 8] {
    token.get().to_le_bytes()
}

/// Reports the exit carried by a settled-exit push event `payload` (malformed payloads are
/// ignored).
pub fn settle_exit_event(payload: &[u8]) {
    let token = <[u8; 8]>::try_from(payload).ok().and_then(|b| ExitToken::from_raw(u64::from_le_bytes(b)));
    if let Some(token) = token {
        settle_exit(token);
    }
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
