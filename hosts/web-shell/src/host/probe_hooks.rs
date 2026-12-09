//! Dev-probe (`dev-probes`) wiring that binds `hosts/web-shell`'s active `SurfaceHostGuard`
//! table to `nativeview_web_probes::services::HostServicesProbeHooks`.

use std::cell::Cell;

use nativeview_abi::{NvDirectHostEnv, SurfaceId};
use nativeview_backend_web_runtime::WebDirectEvent;
use nativeview_host_services::ServiceSlots;
use nativeview_system_env::{EVENT_THEME_CHANGED, NV_MOD_SYSTEM_ENV_SERVICE_ID, ThemeSnapshot};
use nativeview_web_probes::services::HostServicesProbeHooks;

use super::wasm_drain::with_active_host_guard;

#[derive(Default)]
pub(crate) struct DeliveredThemeTracker(Cell<(u32, Option<ThemeSnapshot>)>);

impl DeliveredThemeTracker {
    pub(crate) fn get(&self) -> (u32, Option<ThemeSnapshot>) {
        self.0.get()
    }

    pub(crate) fn record(&self, evs: &[WebDirectEvent]) {
        for ev in evs
            .iter()
            .filter(|ev| ev.service_id == NV_MOD_SYSTEM_ENV_SERVICE_ID && ev.event_id == EVENT_THEME_CHANGED)
        {
            let (n, _) = self.0.get();
            self.0.set((n + 1, ThemeSnapshot::from_repr_c_bytes(&ev.payload).ok()));
        }
    }
}

fn delivered_theme(sid: SurfaceId) -> Option<(u32, Option<ThemeSnapshot>)> {
    with_active_host_guard(sid, |g| g.backend().delivered_theme())
}

fn direct_env(sid: SurfaceId) -> Option<NvDirectHostEnv> {
    with_active_host_guard(sid, |g| g.backend().services().direct_env())
}

fn with_service_slots(sid: SurfaceId, f: &mut dyn FnMut(&ServiceSlots)) {
    let _ = with_active_host_guard(sid, |g| f(g.backend().services().service_slots()));
}

pub(crate) fn register_host_services_probe_hooks() {
    nativeview_web_probes::register_host_services_probe_hooks(HostServicesProbeHooks {
        delivered_theme,
        direct_env,
        with_service_slots,
    });
}
