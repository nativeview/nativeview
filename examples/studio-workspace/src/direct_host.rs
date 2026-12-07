//! Unified Direct-First FFI (`NV_IFACE_DIRECT_HOST = 6`) host facade and zero-render root
//! bridge for **Aether Studio Workspace**.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use nativeview_abi::HostServiceId;
use nativeview_app::{DirectHostHandle, use_direct_event, use_direct_host};
use nativeview_clipboard::spec::ClipboardBackend as DirectClipboardOps;
use nativeview_clipboard::{ClipboardService, DirectClipboardClient};
use nativeview_desktop_menu::{
    ContextMenuRequest, DesktopMenuBackend, DesktopMenuCapabilities, DesktopMenuEvent,
    DesktopMenuService, DirectDesktopMenuClient, EVENT_MENU_ACTION, MenuItemPatch, MenuItemSpec,
    NV_MOD_DESKTOP_MENU_SERVICE_ID,
};
use nativeview_haptics::{
    DirectHapticsClient, HapticsBackend, HapticsService, ImpactStyle, NotificationHaptic,
};
use nativeview_host_services::{ServiceError, ServiceSlots};
use nativeview_linking::spec::LinkingBackend as DirectLinkingOps;
use nativeview_linking::{
    DirectLinkingClient, EVENT_URL_RECEIVED, LinkingService, MAX_PENDING_URLS,
    NV_MOD_LINKING_SERVICE_ID, validate_linking_url,
};
use nativeview_reactive::{ScopeId, create_effect, provide_context_in_scope, try_use_context};
#[cfg(feature = "secure-store")]
use nativeview_secure_store::{DirectSecureStoreClient, SecureStoreBackend, SecureStoreService};
use nativeview_system_env::spec::SystemEnvBackend as DirectSystemEnvOps;
use nativeview_system_env::{
    DirectSystemEnvClient, EVENT_LOCALE_CHANGED, EVENT_THEME_CHANGED,
    NV_MOD_SYSTEM_ENV_SERVICE_ID, SystemEnvService, ThemeSnapshot,
    decode_system_env_locale_changed, decode_system_env_theme_changed,
};
use nativeview_view::{View, component};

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
use crate::ui::palette::PaletteHostEffect;

/// Canonical external documentation URL opened via `nativeview-linking` (`Open NV Docs`).
pub const STUDIO_EXTERNAL_DOCS_URL: &str = "https://github.com/nativeview/nativeview";

/// OS Keychain / Credential Manager namespace for Studio sync credentials.
pub const STUDIO_KEYCHAIN_SERVICE: &str = "io.github.nativeview.studio";
/// OS Keychain / Credential Manager account key for the optional sync bearer token.
pub const STUDIO_KEYCHAIN_ACCOUNT: &str = "sync.bearer_token";

/// Transient Keychain readiness state (never persisted to `WorkspaceSnapshot` or `NodeStore`).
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

/// Runs `$call` against the Direct-FFI client when the module is bound, else against the
/// `ServiceSlots` backend (`$b` names whichever is resolved), mapping both error types into
/// [`ServiceError`] (`Unsupported` when neither exists). Expands to a `Result<_, ServiceError>`.
macro_rules! direct_or_slots {
    ($host:expr, $slots:expr, $client:ty => value $service:ty, |$b:ident| $call:expr) => {
        match direct_client!($host, $client) {
            Some($b) => ($call).map_err(ServiceError::from),
            None => match $slots.and_then(|s: &ServiceSlots| s.get::<$service>()) {
                Some($b) => ($call).map_err(ServiceError::from),
                None => Err(ServiceError::Unsupported),
            },
        }
    };
    ($host:expr, $slots:expr, $client:ty => $backend:path, |$b:ident| $call:expr) => {
        match direct_client!($host, $client) {
            Some($b) => ($call).map_err(ServiceError::from),
            None => match $slots.and_then(|s: &ServiceSlots| s.get::<dyn $backend>()) {
                Some($b) => ($call).map_err(ServiceError::from),
                None => Err(ServiceError::Unsupported),
            },
        }
    };
}

// ---- Unified Direct-FFI + ServiceSlots Capability Ops ----

pub fn copy_text(
    host: Option<&DirectHostHandle>,
    slots: Option<&ServiceSlots>,
    text: &str,
) -> Result<(), ServiceError> {
    direct_or_slots!(host, slots, DirectClipboardClient => value ClipboardService, |b| b.write_text(text))
}

pub fn read_clipboard_text(
    host: Option<&DirectHostHandle>,
    slots: Option<&ServiceSlots>,
) -> Result<Option<String>, ServiceError> {
    direct_or_slots!(host, slots, DirectClipboardClient => value ClipboardService, |b| b.read_text())
}

pub fn fetch_system_env(
    host: Option<&DirectHostHandle>,
    slots: Option<&ServiceSlots>,
) -> Result<StudioSystemEnv, ServiceError> {
    // Direct returns the generated wire snapshot, `ServiceSlots` the domain one: normalize both.
    fn theme(t: impl Into<ThemeSnapshot>) -> ThemeSnapshot {
        t.into()
    }
    direct_or_slots!(host, slots, DirectSystemEnvClient => value SystemEnvService, |b| {
        Ok::<_, ServiceError>(StudioSystemEnv {
            theme: theme(b.get_theme()?),
            locale: b.get_locale()?,
        })
    })
}

pub fn desktop_menu_capabilities(
    host: Option<&DirectHostHandle>,
    slots: Option<&ServiceSlots>,
) -> DesktopMenuCapabilities {
    direct_or_slots!(host, slots, DirectDesktopMenuClient => value DesktopMenuService, |b| b.capabilities())
        .unwrap_or_default()
}

pub fn install_desktop_menu(
    host: Option<&DirectHostHandle>,
    slots: Option<&ServiceSlots>,
    surface_id: u32,
    items: Vec<MenuItemSpec>,
) -> bool {
    let caps = desktop_menu_capabilities(host, slots);
    if !caps.has_app_menu_bar && !caps.has_window_menu_bar {
        return false;
    }
    direct_or_slots!(host, slots, DirectDesktopMenuClient => value DesktopMenuService, |b| {
        if caps.has_app_menu_bar {
            b.set_app_menu(items)
        } else {
            b.set_window_menu(surface_id, items)
        }
    })
    .is_ok()
}

pub fn update_desktop_menu_item(
    host: Option<&DirectHostHandle>,
    slots: Option<&ServiceSlots>,
    patch: MenuItemPatch,
) -> bool {
    direct_or_slots!(host, slots, DirectDesktopMenuClient => value DesktopMenuService, |b| b.update_item(patch))
        .is_ok()
}

pub fn show_desktop_context_menu(
    host: Option<&DirectHostHandle>,
    slots: Option<&ServiceSlots>,
    req: ContextMenuRequest,
) -> bool {
    if !desktop_menu_capabilities(host, slots).has_native_context_menu {
        return false;
    }
    direct_or_slots!(host, slots, DirectDesktopMenuClient => value DesktopMenuService, |b| b.show_context_menu(req))
        .is_ok()
}

/// Accepts only `http(s)://<authority>` (non-empty authority without whitespace) and `mailto:`.
fn validate_safe_external_url(url: &str) -> Result<&str, ServiceError> {
    let url = validate_linking_url(url)?;
    let (scheme, rest) = url.split_once(':').unwrap_or_default();
    if scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http") {
        let authority = rest
            .strip_prefix("//")
            .map(|r| r.split(['/', '?', '#']).next().unwrap_or_default())
            .filter(|a| !a.is_empty());
        if authority.is_none() {
            return Err(ServiceError::InvalidArg(format!(
                "missing or invalid authority after {scheme}:"
            )));
        }
    } else if !scheme.eq_ignore_ascii_case("mailto") {
        return Err(ServiceError::InvalidArg(format!(
            "blocked external URL scheme: {scheme}"
        )));
    }
    Ok(url)
}

/// Opens an external URL after strict scheme validation (`https://`/`http://`/`mailto:` only).
pub fn open_external_url(
    host: Option<&DirectHostHandle>,
    slots: Option<&ServiceSlots>,
    url: &str,
) -> Result<(), ServiceError> {
    let clean = validate_safe_external_url(url)?;
    direct_or_slots!(host, slots, DirectLinkingClient => value LinkingService, |b| b.open_url(clean))
}

/// Atomically pops the oldest queued deep-link URL from Direct-FFI or `ServiceSlots`.
pub fn take_pending_url(
    host: Option<&DirectHostHandle>,
    slots: Option<&ServiceSlots>,
) -> Result<Option<String>, ServiceError> {
    direct_or_slots!(host, slots, DirectLinkingClient => value LinkingService, |b| b.take_pending_url())
}

/// Drains the host's deep-link queue in FIFO order, bounded to [`MAX_PENDING_URLS`] (one queue's
/// capacity, so a single drain empties it). Called on bind and on every payload-free
/// `url_received` wake-up: the queue is the single source of truth, so coalesced wake-ups and
/// links queued while unbound or unmounted route exactly once.
pub fn drain_pending_urls(host: Option<&DirectHostHandle>, slots: Option<&ServiceSlots>) -> Vec<String> {
    let mut urls = Vec::new();
    while urls.len() < MAX_PENDING_URLS {
        match take_pending_url(host, slots) {
            Ok(Some(url)) => urls.push(url),
            Ok(None) | Err(ServiceError::Unsupported) => break,
            Err(e) => {
                eprintln!("[nativeview-studio-workspace] Warning: take_pending_url failed: {e}");
                break;
            }
        }
    }
    urls
}

#[inline]
pub fn haptic_selection(host: Option<&DirectHostHandle>, slots: Option<&ServiceSlots>) {
    let _ = direct_or_slots!(host, slots, DirectHapticsClient => value HapticsService, |b| b.selection());
}

#[inline]
pub fn haptic_impact(
    host: Option<&DirectHostHandle>,
    slots: Option<&ServiceSlots>,
    style: ImpactStyle,
) {
    let _ = direct_or_slots!(host, slots, DirectHapticsClient => value HapticsService, |b| b.impact(style));
}

#[inline]
pub fn haptic_notification(
    host: Option<&DirectHostHandle>,
    slots: Option<&ServiceSlots>,
    kind: NotificationHaptic,
) {
    let _ = direct_or_slots!(host, slots, DirectHapticsClient => value HapticsService, |b| b.notification(kind));
}

/// Fires a compound `#[batchable]` stack-first haptic (`selection + Success`, 0 heap allocs).
#[inline]
pub fn haptic_confirm_batch(host: Option<&DirectHostHandle>, slots: Option<&ServiceSlots>) {
    if let Some(c) = direct_client!(host, DirectHapticsClient) {
        let _ = c.batch(|b| {
            b.selection();
            b.notification(NotificationHaptic::Success);
        });
    } else if let Some(b) = slots.and_then(|s| s.get::<HapticsService>()) {
        let _ = b.selection();
        let _ = b.notification(NotificationHaptic::Success);
    }
}

// ---- Optional `secure-store` Capability (Patch F) ----

/// `ServiceSlots` usable for secrets: none while a Direct host is bound, so a host without
/// `nativeview-secure-store` reports `Unsupported` instead of silently using an in-memory fake.
#[cfg(feature = "secure-store")]
fn secret_slots<'a>(
    host: Option<&DirectHostHandle>,
    slots: Option<&'a ServiceSlots>,
) -> Option<&'a ServiceSlots> {
    slots.filter(|_| host.and_then(DirectHostHandle::peek_env).is_none())
}

/// Probes Keychain presence WITHOUT calling `get(...)` (zero startup `SecItemCopyMatching`).
pub fn secure_store_available(host: Option<&DirectHostHandle>, slots: Option<&ServiceSlots>) -> bool {
    #[cfg(feature = "secure-store")]
    {
        direct_client!(host, DirectSecureStoreClient).is_some()
            || secret_slots(host, slots).is_some_and(|s| s.get::<SecureStoreService>().is_some())
    }
    #[cfg(not(feature = "secure-store"))]
    {
        let _ = (host, slots);
        false
    }
}

pub fn secure_store_get(
    host: Option<&DirectHostHandle>,
    slots: Option<&ServiceSlots>,
) -> Result<Option<Vec<u8>>, ServiceError> {
    #[cfg(feature = "secure-store")]
    {
        direct_or_slots!(host, secret_slots(host, slots), DirectSecureStoreClient => value SecureStoreService, |b| {
            b.get(STUDIO_KEYCHAIN_SERVICE, STUDIO_KEYCHAIN_ACCOUNT)
        })
    }
    #[cfg(not(feature = "secure-store"))]
    {
        let _ = (host, slots);
        Err(ServiceError::Unsupported)
    }
}

pub fn secure_store_set(
    host: Option<&DirectHostHandle>,
    slots: Option<&ServiceSlots>,
    secret: &[u8],
) -> Result<(), ServiceError> {
    #[cfg(feature = "secure-store")]
    {
        direct_or_slots!(host, secret_slots(host, slots), DirectSecureStoreClient => value SecureStoreService, |b| {
            b.set(STUDIO_KEYCHAIN_SERVICE, STUDIO_KEYCHAIN_ACCOUNT, secret)
        })
    }
    #[cfg(not(feature = "secure-store"))]
    {
        let _ = (host, slots, secret);
        Err(ServiceError::Unsupported)
    }
}

pub fn secure_store_delete(
    host: Option<&DirectHostHandle>,
    slots: Option<&ServiceSlots>,
) -> Result<bool, ServiceError> {
    #[cfg(feature = "secure-store")]
    {
        direct_or_slots!(host, secret_slots(host, slots), DirectSecureStoreClient => value SecureStoreService, |b| {
            b.delete(STUDIO_KEYCHAIN_SERVICE, STUDIO_KEYCHAIN_ACCOUNT)
        })
    }
    #[cfg(not(feature = "secure-store"))]
    {
        let _ = (host, slots);
        Err(ServiceError::Unsupported)
    }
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
    (service_id.0 == NV_MOD_SYSTEM_ENV_SERVICE_ID.0
        && (event_id == EVENT_THEME_CHANGED || event_id == EVENT_LOCALE_CHANGED))
        || (service_id.0 == NV_MOD_DESKTOP_MENU_SERVICE_ID.0 && event_id == EVENT_MENU_ACTION)
        || (service_id.0 == NV_MOD_LINKING_SERVICE_ID.0 && event_id == EVENT_URL_RECEIVED)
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
    if service_id == NV_MOD_SYSTEM_ENV_SERVICE_ID {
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
    } else if service_id == NV_MOD_DESKTOP_MENU_SERVICE_ID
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
    } else if service_id == NV_MOD_LINKING_SERVICE_ID && event_id == EVENT_URL_RECEIVED {
        for url in drain_pending_urls(host, slots) {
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
                    store.update(|st| st.set_status_notice("Opened NV Docs"));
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

/// Per-surface record (root-scope context of the surface's `VirtualDom`) of the Direct binding
/// revision whose queued launch deep links (`take_pending_url()`) were already drained, so the
/// module's synchronous bind and [`StudioDirectHostBridge`] never drain them twice on bind.
/// `None` while unbound.
#[derive(Clone, Default)]
pub(crate) struct LaunchUrlSync(Rc<Cell<Option<u64>>>);

impl LaunchUrlSync {
    /// The current surface's record, provided at its root on first use (call inside any scope of
    /// the surface; a rebuilt surface starts with a fresh record).
    pub(crate) fn from_root() -> Self {
        try_use_context::<Self>().unwrap_or_else(|| {
            let v = Self::default();
            provide_context_in_scope(ScopeId::ROOT, v.clone());
            v
        })
    }

    /// Records `rev` (or the unbound state) as already synced.
    pub(crate) fn record(&self, rev: Option<u64>) {
        self.0.set(rev);
    }

    /// Marks `rev` synced, returning `true` only if it was NOT already synced.
    fn mark(&self, rev: u64) -> bool {
        self.0.replace(Some(rev)) != Some(rev)
    }
}

/// Drops app state scoped to the previous Direct host binding (call inside the root scope after
/// an unbind/rebind): resets the filesystem op controller locally (the core already cancelled the
/// previous env's slab slots) and clears the volatile sync bearer token.
pub(crate) fn release_host_bound_state() {
    #[cfg(feature = "filesystem")]
    if let Some(ctrl) = FsOpController::from_root() {
        ctrl.reset();
    }
    if let Some(sync_ctrl) = crate::collab::try_use_studio_sync() {
        sync_ctrl.set_auth_token(None);
    }
}

/// Zero-render root hook component subscribing to `NV_IFACE_DIRECT_HOST = 6` events and
/// coordinating `binding_revision()` cleanup without subscribing `StudioShell` or views.
#[component]
pub(crate) fn StudioDirectHostBridge() -> impl View {
    let store = use_studio();
    let host = use_direct_host();
    let services = store.services();

    #[cfg(feature = "filesystem")]
    provide_context_in_scope(ScopeId::ROOT, FsOpController::new());
    let url_sync = LaunchUrlSync::from_root();

    let last_rev = Rc::new(Cell::new(None::<u64>));
    let host_for_rev = host.clone();
    create_effect(move || {
        let current_rev = host_for_rev.binding_revision();
        let prev_rev = last_rev.replace(Some(current_rev));
        if prev_rev != Some(current_rev) {
            if prev_rev.is_some() {
                release_host_bound_state();
            }
            if host_for_rev.peek_env().is_none() {
                url_sync.record(None);
            } else if url_sync.mark(current_rev) {
                let pending = drain_pending_urls(Some(&host_for_rev), Some(services.slots()));
                if !pending.is_empty() {
                    store.update(|st| {
                        for url in &pending {
                            let _ = apply_launch_url(st, url);
                        }
                    });
                }
            }
        }
    });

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
        (NV_MOD_SYSTEM_ENV_SERVICE_ID, EVENT_THEME_CHANGED),
        (NV_MOD_SYSTEM_ENV_SERVICE_ID, EVENT_LOCALE_CHANGED),
        (NV_MOD_DESKTOP_MENU_SERVICE_ID, EVENT_MENU_ACTION),
        (NV_MOD_LINKING_SERVICE_ID, EVENT_URL_RECEIVED),
    ] {
        let d = dispatch.clone();
        use_direct_event(svc, ev_id, move |payload| d(svc, ev_id, payload));
    }
}
