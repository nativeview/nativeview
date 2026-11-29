//! Unified Direct-First FFI (`NVE_IFACE_DIRECT_HOST = 6`) host facade and zero-render root
//! bridge for **Aether Studio Workspace**.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use dioxus_core::{Element, use_hook};
#[cfg(feature = "filesystem")]
use dioxus_core::{provide_root_context, use_drop};
use nve_abi::HostServiceId;
use nve_clipboard::generated::ClipboardBackend as DirectClipboardOps;
use nve_clipboard::{ClipboardBackend, DirectClipboardClient};
use nve_desktop_menu::generated::DesktopMenuBackend as DirectDesktopMenuOps;
use nve_desktop_menu::{
    ContextMenuRequest, DesktopMenuBackend, DesktopMenuCapabilities, DesktopMenuEvent,
    DirectDesktopMenuClient, EVENT_MENU_ACTION, MenuItemPatch, MenuItemSpec,
    NVE_MOD_DESKTOP_MENU_SERVICE_ID,
};
use nve_dioxus::prelude::*;
use nve_dioxus::{DirectHostHandle, use_direct_event, use_direct_host};
use nve_haptics::generated::HapticsBackend as DirectHapticsOps;
use nve_haptics::{DirectHapticsClient, HapticsBackend, ImpactStyle, NotificationHaptic};
use nve_host_services::{ServiceError, ServiceSlots};
use nve_linking::generated::LinkingBackend as DirectLinkingOps;
use nve_linking::{
    DirectLinkingClient, EVENT_URL_RECEIVED, LinkingBackend, MAX_PENDING_URLS,
    NVE_MOD_LINKING_SERVICE_ID, decode_url_received_payload, validate_url,
};
#[cfg(feature = "secure-store")]
use nve_secure_store::generated::SecureStoreBackend as DirectSecureStoreOps;
#[cfg(feature = "secure-store")]
use nve_secure_store::{DirectSecureStoreClient, SecureStoreBackend};
use nve_system_env::generated::SystemEnvBackend as DirectSystemEnvOps;
use nve_system_env::{
    DirectSystemEnvClient, EVENT_LOCALE_CHANGED, EVENT_THEME_CHANGED,
    NVE_MOD_SYSTEM_ENV_SERVICE_ID, SystemEnvBackend, ThemeSnapshot,
    decode_system_env_locale_changed, decode_system_env_theme_changed,
};

#[cfg(feature = "filesystem")]
pub use crate::direct_host_fs::{
    MAX_IMPORT_MARKDOWN_BYTES, filesystem_available, parse_markdown_blocks,
    read_markdown_file_bounded, write_markdown_file,
};
#[cfg(feature = "filesystem")]
pub(crate) use crate::direct_host_fs::{FsOpController, FsOpOwner};
use crate::menu::{apply_studio_menu_action, menu_item_host_effect};
use crate::sdk::{StudioHostServices, StudioSystemEnv};
use crate::state::WorkspaceState;
use crate::ui::store::{StudioStore, use_studio};
use crate::ui_palette::PaletteHostEffect;

/// Canonical external documentation URL opened via `nve-linking` (`Open NVE Docs`).
pub const STUDIO_EXTERNAL_DOCS_URL: &str = "https://github.com/samuelscheit/native-view-engine";

/// OS Keychain / Credential Manager namespace for Studio sync credentials.
#[cfg(feature = "secure-store")]
pub const STUDIO_KEYCHAIN_SERVICE: &str = "dev.nve.studio";
/// OS Keychain / Credential Manager account key for the optional sync bearer token.
#[cfg(feature = "secure-store")]
pub const STUDIO_KEYCHAIN_ACCOUNT: &str = "sync.bearer_token";

/// Transient Keychain readiness state (never persisted to `WorkspaceSnapshot` or `NodeStore`).
#[cfg(feature = "secure-store")]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum KeychainStatus {
    #[default]
    Unavailable,
    AvailableUnloaded,
    Empty,
    Stored { byte_len: usize },
}

/// Resolves a Direct-FFI client from `host.peek_env()` (non-subscribing) without duplicating safety boilerplate.
macro_rules! direct_client {
    ($host:expr, $client:ty) => {
        $host.and_then(|h| {
            let env = h.peek_env()?;
            // SAFETY: `env` stays live until the host calls `bind_direct_host(None)`.
            unsafe { <$client>::from_env(env, Arc::clone(h.local_async())) }
        })
    };
}

// ---- Unified Direct-FFI + ServiceSlots Capability Ops ----

pub fn copy_text(
    host: Option<&DirectHostHandle>,
    slots: Option<&ServiceSlots>,
    text: &str,
) -> Result<(), ServiceError> {
    if let Some(c) = direct_client!(host, DirectClipboardClient) {
        return c.write_text(text).map_err(ServiceError::from);
    }
    slots
        .and_then(|s| s.get::<dyn ClipboardBackend>())
        .ok_or(ServiceError::Unsupported)?
        .write_text(text)
}

pub fn read_clipboard_text(
    host: Option<&DirectHostHandle>,
    slots: Option<&ServiceSlots>,
) -> Result<Option<String>, ServiceError> {
    if let Some(c) = direct_client!(host, DirectClipboardClient) {
        return c.read_text().map_err(ServiceError::from);
    }
    slots
        .and_then(|s| s.get::<dyn ClipboardBackend>())
        .ok_or(ServiceError::Unsupported)?
        .read_text()
}

pub fn fetch_system_env(
    host: Option<&DirectHostHandle>,
    slots: Option<&ServiceSlots>,
) -> Result<StudioSystemEnv, ServiceError> {
    if let Some(c) = direct_client!(host, DirectSystemEnvClient) {
        return Ok(StudioSystemEnv {
            theme: ThemeSnapshot::from(c.get_theme().map_err(ServiceError::from)?),
            locale: c.get_locale().map_err(ServiceError::from)?,
        });
    }
    let b = slots
        .and_then(|s| s.get::<dyn SystemEnvBackend>())
        .ok_or(ServiceError::Unsupported)?;
    Ok(StudioSystemEnv {
        theme: b.get_theme()?,
        locale: b.get_locale()?,
    })
}

pub fn desktop_menu_capabilities(
    host: Option<&DirectHostHandle>,
    slots: Option<&ServiceSlots>,
) -> DesktopMenuCapabilities {
    if let Some(c) = direct_client!(host, DirectDesktopMenuClient)
        && let Ok(caps) = c.capabilities()
    {
        return caps;
    }
    slots
        .and_then(|s| s.get::<dyn DesktopMenuBackend>())
        .and_then(|b| b.capabilities().ok())
        .unwrap_or_default()
}

pub fn install_desktop_menu(
    host: Option<&DirectHostHandle>,
    slots: Option<&ServiceSlots>,
    window_id: u64,
    items: Vec<MenuItemSpec>,
) -> bool {
    let caps = desktop_menu_capabilities(host, slots);
    if !caps.has_app_menu_bar && !caps.has_window_menu_bar {
        return false;
    }
    if let Some(c) = direct_client!(host, DirectDesktopMenuClient) {
        return if caps.has_app_menu_bar {
            c.set_app_menu(items)
        } else {
            c.set_window_menu(window_id, items)
        }
        .is_ok();
    }
    slots
        .and_then(|s| s.get::<dyn DesktopMenuBackend>())
        .is_some_and(|b| {
            if caps.has_app_menu_bar {
                b.set_app_menu(items)
            } else {
                b.set_window_menu(window_id, items)
            }
            .is_ok()
        })
}

pub fn update_desktop_menu_item(
    host: Option<&DirectHostHandle>,
    slots: Option<&ServiceSlots>,
    patch: MenuItemPatch,
) -> bool {
    if let Some(c) = direct_client!(host, DirectDesktopMenuClient) {
        return c.update_item(patch).is_ok();
    }
    slots
        .and_then(|s| s.get::<dyn DesktopMenuBackend>())
        .is_some_and(|b| b.update_item(patch).is_ok())
}

pub fn show_desktop_context_menu(
    host: Option<&DirectHostHandle>,
    slots: Option<&ServiceSlots>,
    req: ContextMenuRequest,
) -> bool {
    if !desktop_menu_capabilities(host, slots).has_native_context_menu {
        return false;
    }
    if let Some(c) = direct_client!(host, DirectDesktopMenuClient) {
        return c.show_context_menu(req).is_ok();
    }
    slots
        .and_then(|s| s.get::<dyn DesktopMenuBackend>())
        .is_some_and(|b| b.show_context_menu(req).is_ok())
}

fn validate_safe_external_url(url: &str) -> Result<&str, ServiceError> {
    let trimmed = url.trim();
    validate_url(trimmed)?;
    let Some((scheme, rest)) = trimmed.split_once(':') else {
        return Err(ServiceError::InvalidArg("missing external URL scheme".into()));
    };
    if scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http") {
        if rest.starts_with("//") && rest.len() > 2 {
            Ok(trimmed)
        } else {
            Err(ServiceError::InvalidArg(format!(
                "missing authority after {scheme}:"
            )))
        }
    } else if scheme.eq_ignore_ascii_case("mailto") && !rest.is_empty() {
        Ok(trimmed)
    } else {
        Err(ServiceError::InvalidArg(format!(
            "blocked external URL scheme: {scheme}"
        )))
    }
}

/// Opens an external URL after strict scheme validation (`https://`/`http://`/`mailto:` only).
pub fn open_external_url(
    host: Option<&DirectHostHandle>,
    slots: Option<&ServiceSlots>,
    url: &str,
) -> Result<(), ServiceError> {
    let clean = validate_safe_external_url(url)?;
    if let Some(c) = direct_client!(host, DirectLinkingClient) {
        return c.open_url(clean).map_err(ServiceError::from);
    }
    slots
        .and_then(|s| s.get::<dyn LinkingBackend>())
        .ok_or(ServiceError::Unsupported)?
        .open_url(clean)
}

/// Atomically pops the oldest queued deep-link URL from Direct-FFI or `ServiceSlots`.
pub fn take_pending_url(
    host: Option<&DirectHostHandle>,
    slots: Option<&ServiceSlots>,
) -> Result<Option<String>, ServiceError> {
    if let Some(c) = direct_client!(host, DirectLinkingClient) {
        return c.take_pending_url().map_err(ServiceError::from);
    }
    slots
        .and_then(|s| s.get::<dyn LinkingBackend>())
        .ok_or(ServiceError::Unsupported)?
        .take_pending_url()
}

/// Drains up to [`MAX_PENDING_URLS`] queued deep-link URLs in FIFO order (one host queue's
/// capacity, so a single drain empties it). `Err` only when the very first pop fails, i.e. the
/// backend has no pending queue at all.
pub fn drain_pending_urls(
    host: Option<&DirectHostHandle>,
    slots: Option<&ServiceSlots>,
) -> Result<Vec<String>, ServiceError> {
    let mut urls = Vec::new();
    for _ in 0..MAX_PENDING_URLS {
        match take_pending_url(host, slots) {
            Ok(Some(url)) => urls.push(url),
            Ok(None) => break,
            Err(e) if urls.is_empty() => return Err(e),
            Err(_) => break,
        }
    }
    Ok(urls)
}

/// Resolves a `url_received` wake-up into the URLs to route. Hosts enqueue every incoming URL
/// before emitting the event, so the queue is the single source of truth (loss-free across
/// unbound/unmounted windows, no duplicates when several events coalesce into one drain); only a
/// backend without a queue falls back to the event payload.
fn received_urls(
    host: Option<&DirectHostHandle>,
    slots: Option<&ServiceSlots>,
    payload: &[u8],
) -> Vec<String> {
    drain_pending_urls(host, slots)
        .unwrap_or_else(|_| decode_url_received_payload(payload).ok().into_iter().collect())
}

#[inline]
pub fn haptic_selection(host: Option<&DirectHostHandle>, slots: Option<&ServiceSlots>) {
    if let Some(c) = direct_client!(host, DirectHapticsClient) {
        let _ = c.selection();
    } else if let Some(b) = slots.and_then(|s| s.get::<dyn HapticsBackend>()) {
        let _ = b.selection();
    }
}

#[inline]
pub fn haptic_impact(
    host: Option<&DirectHostHandle>,
    slots: Option<&ServiceSlots>,
    style: ImpactStyle,
) {
    if let Some(c) = direct_client!(host, DirectHapticsClient) {
        let _ = c.impact(style);
    } else if let Some(b) = slots.and_then(|s| s.get::<dyn HapticsBackend>()) {
        let _ = b.impact(style);
    }
}

#[inline]
pub fn haptic_notification(
    host: Option<&DirectHostHandle>,
    slots: Option<&ServiceSlots>,
    kind: NotificationHaptic,
) {
    if let Some(c) = direct_client!(host, DirectHapticsClient) {
        let _ = c.notification(kind);
    } else if let Some(b) = slots.and_then(|s| s.get::<dyn HapticsBackend>()) {
        let _ = b.notification(kind);
    }
}

/// Fires a compound `#[batchable]` stack-first haptic (`selection + Success`, 0 heap allocs).
#[inline]
pub fn haptic_confirm_batch(host: Option<&DirectHostHandle>, slots: Option<&ServiceSlots>) {
    if let Some(c) = direct_client!(host, DirectHapticsClient) {
        let _ = c.batch(|b| {
            b.selection();
            b.notification(NotificationHaptic::Success);
        });
    } else if let Some(b) = slots.and_then(|s| s.get::<dyn HapticsBackend>()) {
        let _ = b.selection();
        let _ = b.notification(NotificationHaptic::Success);
    }
}

// ---- Optional `secure-store` Capability (Patch F) ----

/// Probes Keychain presence WITHOUT calling `get(...)` (zero startup `SecItemCopyMatching`).
#[cfg(feature = "secure-store")]
pub fn secure_store_available(host: Option<&DirectHostHandle>, slots: Option<&ServiceSlots>) -> bool {
    if host.and_then(DirectHostHandle::peek_env).is_some() {
        return direct_client!(host, DirectSecureStoreClient).is_some();
    }
    slots
        .and_then(|s| s.get::<dyn SecureStoreBackend>())
        .is_some()
}

#[cfg(feature = "secure-store")]
pub fn secure_store_get(
    host: Option<&DirectHostHandle>,
    slots: Option<&ServiceSlots>,
) -> Result<Option<Vec<u8>>, ServiceError> {
    if host.and_then(DirectHostHandle::peek_env).is_some() {
        return direct_client!(host, DirectSecureStoreClient)
            .ok_or(ServiceError::Unsupported)?
            .get(STUDIO_KEYCHAIN_SERVICE, STUDIO_KEYCHAIN_ACCOUNT)
            .map_err(ServiceError::from);
    }
    slots
        .and_then(|s| s.get::<dyn SecureStoreBackend>())
        .ok_or(ServiceError::Unsupported)?
        .get(STUDIO_KEYCHAIN_SERVICE, STUDIO_KEYCHAIN_ACCOUNT)
}

#[cfg(feature = "secure-store")]
pub fn secure_store_set(
    host: Option<&DirectHostHandle>,
    slots: Option<&ServiceSlots>,
    secret: &[u8],
) -> Result<(), ServiceError> {
    if host.and_then(DirectHostHandle::peek_env).is_some() {
        return direct_client!(host, DirectSecureStoreClient)
            .ok_or(ServiceError::Unsupported)?
            .set(STUDIO_KEYCHAIN_SERVICE, STUDIO_KEYCHAIN_ACCOUNT, secret)
            .map_err(ServiceError::from);
    }
    slots
        .and_then(|s| s.get::<dyn SecureStoreBackend>())
        .ok_or(ServiceError::Unsupported)?
        .set(STUDIO_KEYCHAIN_SERVICE, STUDIO_KEYCHAIN_ACCOUNT, secret)
}

#[cfg(feature = "secure-store")]
pub fn secure_store_delete(
    host: Option<&DirectHostHandle>,
    slots: Option<&ServiceSlots>,
) -> Result<bool, ServiceError> {
    if host.and_then(DirectHostHandle::peek_env).is_some() {
        return direct_client!(host, DirectSecureStoreClient)
            .ok_or(ServiceError::Unsupported)?
            .delete(STUDIO_KEYCHAIN_SERVICE, STUDIO_KEYCHAIN_ACCOUNT)
            .map_err(ServiceError::from);
    }
    slots
        .and_then(|s| s.get::<dyn SecureStoreBackend>())
        .ok_or(ServiceError::Unsupported)?
        .delete(STUDIO_KEYCHAIN_SERVICE, STUDIO_KEYCHAIN_ACCOUNT)
}

// ---- Shared Direct-FFI Event Applier & Zero-Render Root Bridge ----

#[derive(Debug, Default)]
pub(crate) struct DirectEventOutcome {
    pub mutated: bool,
    pub host_effect: Option<PaletteHostEffect>,
    pub updated_theme: Option<ThemeSnapshot>,
    pub haptic_select: bool,
}

#[inline]
pub(crate) const fn is_studio_builtin_direct_event(
    service_id: HostServiceId,
    event_id: u32,
) -> bool {
    (service_id.0 == NVE_MOD_SYSTEM_ENV_SERVICE_ID.0
        && (event_id == EVENT_THEME_CHANGED || event_id == EVENT_LOCALE_CHANGED))
        || (service_id.0 == NVE_MOD_DESKTOP_MENU_SERVICE_ID.0 && event_id == EVENT_MENU_ACTION)
        || (service_id.0 == NVE_MOD_LINKING_SERVICE_ID.0 && event_id == EVENT_URL_RECEIVED)
}

/// Applies a queued launch URL silently (Patch G): ignores unmatched URLs and no-op routes.
pub(crate) fn apply_launch_url(state: &mut WorkspaceState, url: &str) -> bool {
    state.navigate_uri(url)
}

pub(crate) fn apply_direct_event_to_state(
    state: &mut WorkspaceState,
    host: Option<&DirectHostHandle>,
    slots: Option<&ServiceSlots>,
    service_id: HostServiceId,
    event_id: u32,
    payload: &[u8],
) -> DirectEventOutcome {
    let mut out = DirectEventOutcome::default();
    if service_id == NVE_MOD_SYSTEM_ENV_SERVICE_ID {
        if event_id == EVENT_THEME_CHANGED
            && let Ok(ev) = decode_system_env_theme_changed(payload)
        {
            let theme = ThemeSnapshot::from(ev.snapshot);
            let mut next = state.system_env.clone();
            next.theme = theme;
            out.mutated = state.apply_system_env(next);
            out.updated_theme = Some(theme);
        } else if event_id == EVENT_LOCALE_CHANGED
            && let Ok(ev) = decode_system_env_locale_changed(payload)
        {
            let mut next = state.system_env.clone();
            next.locale = ev.locale;
            out.mutated = state.apply_system_env(next);
        }
    } else if service_id == NVE_MOD_DESKTOP_MENU_SERVICE_ID
        && event_id == EVENT_MENU_ACTION
        && let Some(DesktopMenuEvent::MenuAction { item_id, .. }) =
            DesktopMenuEvent::read_direct(event_id, payload)
    {
        if let Some(effect) = menu_item_host_effect(item_id) {
            out.host_effect = Some(effect);
        } else {
            out.mutated = apply_studio_menu_action(state, item_id);
            out.haptic_select = out.mutated;
        }
    } else if service_id == NVE_MOD_LINKING_SERVICE_ID && event_id == EVENT_URL_RECEIVED {
        for url in received_urls(host, slots, payload) {
            if state.navigate_uri(&url) {
                let path = state.current_route_path();
                state.set_status_notice(format!("Link -> {path}"));
                out.mutated = true;
                out.haptic_select = true;
            }
        }
    }
    out
}

pub(crate) fn run_palette_host_effect(
    effect: PaletteHostEffect,
    store: &StudioStore,
    host: Option<&DirectHostHandle>,
    services: &StudioHostServices,
) {
    match effect {
        PaletteHostEffect::OpenExternalUrl(url) => {
            match open_external_url(host, Some(services.slots()), url) {
                Ok(()) => {
                    store.update(|st| st.set_status_notice("Opened NVE Docs"));
                    haptic_selection(host, Some(services.slots()));
                }
                Err(ServiceError::Unsupported) => {
                    store.update(|st| st.set_status_notice("External URL opener unavailable"));
                }
                Err(_) => store.update(|st| st.set_status_notice("Blocked unsafe or invalid URL")),
            }
        }
        #[cfg(feature = "filesystem")]
        PaletteHostEffect::ImportMarkdown => {
            if let Some(ctrl) = FsOpController::from_root() {
                let _ = ctrl.start_import_markdown(FsOpOwner::Bridge, store, host, services);
            }
        }
        #[cfg(feature = "filesystem")]
        PaletteHostEffect::SaveMarkdown => {
            if let Some(ctrl) = FsOpController::from_root() {
                let _ = ctrl.start_save_markdown(FsOpOwner::Bridge, store, host, services);
            }
        }
    }
}

/// Zero-render root hook component subscribing to `NVE_IFACE_DIRECT_HOST = 6` events and
/// coordinating `binding_revision()` cleanup without subscribing `StudioShell` or views.
#[component]
pub(crate) fn StudioDirectHostBridge() -> Element {
    let store = use_studio();
    let host = use_direct_host();
    let services = store.services();

    #[cfg(feature = "filesystem")]
    let fs_ctrl = use_hook(|| provide_root_context(FsOpController::new()));

    let last_rev = use_hook(|| Rc::new(Cell::new(None::<u64>)));
    let current_rev = host.binding_revision();
    if last_rev.get() != Some(current_rev) {
        let prev = last_rev.replace(Some(current_rev));
        if prev.is_some() {
            #[cfg(feature = "filesystem")]
            fs_ctrl.cancel_all(&host);
            if let Some(sync_ctrl) = crate::collab::try_use_studio_sync() {
                sync_ctrl.set_auth_token(None);
            }
        }
        if host.peek_env().is_none() {
            services.record_direct_rev_synced(u64::MAX);
        } else if services.mark_direct_rev_synced(current_rev) {
            let pending = drain_pending_urls(Some(&host), Some(services.slots())).unwrap_or_default();
            if !pending.is_empty() {
                store.update(|st| {
                    for url in &pending {
                        let _ = apply_launch_url(st, url);
                    }
                });
            }
        }
    }

    #[cfg(feature = "filesystem")]
    {
        let (drop_ctrl, drop_host) = (fs_ctrl.clone(), host.clone());
        use_drop(move || drop_ctrl.cancel_all(&drop_host));
    }

    let dispatch = move |svc: HostServiceId, ev_id: u32, payload: &[u8]| {
        let services = store.services();
        let outcome = store.update(|st| {
            apply_direct_event_to_state(st, Some(&host), Some(services.slots()), svc, ev_id, payload)
        });
        if let Some(effect) = outcome.host_effect {
            run_palette_host_effect(effect, &store, Some(&host), &services);
        } else if outcome.haptic_select {
            haptic_selection(Some(&host), Some(services.slots()));
        }
    };

    for (svc, ev_id) in [
        (NVE_MOD_SYSTEM_ENV_SERVICE_ID, EVENT_THEME_CHANGED),
        (NVE_MOD_SYSTEM_ENV_SERVICE_ID, EVENT_LOCALE_CHANGED),
        (NVE_MOD_DESKTOP_MENU_SERVICE_ID, EVENT_MENU_ACTION),
        (NVE_MOD_LINKING_SERVICE_ID, EVENT_URL_RECEIVED),
    ] {
        let d = dispatch.clone();
        use_direct_event(svc, ev_id, move |payload| d(svc, ev_id, payload));
    }

    rsx! {}
}
