//! Direct-FFI query and desktop preset mutation helpers for `SystemEnvShowcaseApp`.

use nativeview_app::DirectHostHandle;
use nativeview_reactive::LocalSignal;
use nativeview_system_env::spec::SystemEnvBackend as _;
use nativeview_system_env::{DirectSystemEnvClient, MemorySystemEnv};

use crate::state::{LocalePreset, SystemEnvShowcaseState, ThemePreset};

/// Queries both `get_theme()` and `get_locale()` over Direct-FFI and writes the live readout into `state`.
pub fn refresh_from_direct_host(
    host: &DirectHostHandle,
    state: LocalSignal<SystemEnvShowcaseState>,
    op_label: &str,
) {
    let Some(client) = host.client::<DirectSystemEnvClient>() else {
        let mut next = state.peek();
        next.last_op = op_label.to_owned();
        next.status_line = "Status: SystemEnv Direct-FFI host not bound".to_owned();
        next.has_error = true;
        state.set(next);
        return;
    };

    let theme_res = client.get_theme();
    let locale_res = client.get_locale();
    let mut next = state.peek();
    next.last_op = op_label.to_owned();
    match (theme_res, locale_res) {
        (Ok(raw_theme), Ok(locale)) => {
            next.raw_theme = Some(raw_theme);
            next.locale = Some(locale);
            next.status_line = "Status: OK".to_owned();
            next.has_error = false;
        }
        (Err(status), _) => {
            next.status_line = format!("Status: get_theme failed ({status:?})");
            next.has_error = true;
        }
        (_, Err(status)) => {
            next.status_line = format!("Status: get_locale failed ({status:?})");
            next.has_error = true;
        }
    }
    state.set(next);
}

/// Applies a desktop preview [`ThemePreset`] to `memory` and re-reads live state via `DirectSystemEnvClient`.
pub fn apply_theme_preset(
    memory: &MemorySystemEnv,
    host: &DirectHostHandle,
    state: LocalSignal<SystemEnvShowcaseState>,
    preset: ThemePreset,
) {
    memory.set_theme(preset.snapshot);
    refresh_from_direct_host(host, state, preset.label);
}

/// Applies a desktop preview [`LocalePreset`] to `memory` and re-reads live state via `DirectSystemEnvClient`.
pub fn apply_locale_preset(
    memory: &MemorySystemEnv,
    host: &DirectHostHandle,
    state: LocalSignal<SystemEnvShowcaseState>,
    preset: LocalePreset,
) {
    memory.set_locale(preset.to_snapshot());
    refresh_from_direct_host(host, state, preset.label);
}
