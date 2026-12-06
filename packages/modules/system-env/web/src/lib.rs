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

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use std::sync::Arc;

use nativeview_abi::OwnedHostOps;
use nativeview_system_env::NvModSystemEnvHostOps;

nativeview_system_env::export_system_env_web_host!(nativeview_system_env::spec, "/js/host.js");

#[cfg(target_arch = "wasm32")]
mod observe;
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
    #[cfg(target_arch = "wasm32")]
    {
        nativeview_system_env::box_system_env_host_ops(env)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        nativeview_system_env::box_system_env_backend_host_ops(env)
    }
}

// ServiceSlots bridge: forwards the in-process `nativeview_system_env::SystemEnvBackend` to the
// generated backend. Delete once the generator emits it.
#[cfg(target_arch = "wasm32")]
impl nativeview_system_env::SystemEnvBackend for WebSystemEnvHost {
    fn get_theme(&self) -> Result<nativeview_system_env::ThemeSnapshot, nativeview_host_services::ServiceError> {
        nativeview_system_env::spec::SystemEnvBackend::get_theme(self).map(Into::into).map_err(Into::into)
    }

    fn get_locale(&self) -> Result<nativeview_system_env::LocaleSnapshot, nativeview_host_services::ServiceError> {
        nativeview_system_env::spec::SystemEnvBackend::get_locale(self).map_err(Into::into)
    }
}
