//! Browser leaf of `nativeview-system-env` (`NV_MOD_SYSTEM_ENV_SERVICE_ID`): the generated
//! `export_system_env_web_host!` binding (ADR-018) over `js/host.js`, which reads `matchMedia`,
//! `devicePixelRatio`, a font-size probe, `navigator.language` and `Intl`, and watches them for
//! the retained `theme_changed` / `locale_changed` events.
//!
//! [`WebSystemEnv`] is `WebSystemEnvHost` on `wasm32` and the shared in-memory
//! [`nativeview_system_env::MemorySystemEnv`] elsewhere (native tests of web hosts), so hosts name
//! one type and box it with [`web_system_env_host_ops`]. Event receivers subscribe with
//! `WebSystemEnvHost::subscribe(sink)` (Direct-FFI sinks) or [`observe`] (typed callbacks); every
//! live subscription gets each event of the one JS host.


use std::sync::Arc;

use nativeview_abi::OwnedHostOps;
use nativeview_system_env::NvModSystemEnvHostOps;

nativeview_system_env::export_system_env_web_host!(nativeview_system_env::spec, "/js/host.js");

#[cfg(target_arch = "wasm32")]
mod observe;
#[cfg(target_arch = "wasm32")]
mod media;
#[cfg(target_arch = "wasm32")]
pub use media::{match_media, MediaProbe, MediaSubscription};
#[cfg(target_arch = "wasm32")]
pub use observe::{observe, SystemEnvObservation};

/// The browser system-env backend of this target.
#[cfg(target_arch = "wasm32")]
pub type WebSystemEnv = WebSystemEnvHost;
/// The browser system-env backend of this target.
#[cfg(not(target_arch = "wasm32"))]
pub type WebSystemEnv = nativeview_system_env::MemorySystemEnv;

/// Boxes [`WebSystemEnv`] into the Direct-FFI `NvModSystemEnvHostOps` table.
pub fn web_system_env_host_ops(env: Arc<WebSystemEnv>) -> OwnedHostOps<NvModSystemEnvHostOps> {
    nativeview_system_env::box_system_env_host_ops(env)
}
