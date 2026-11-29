//! Lean owner-scoped `NVE_IFACE_HOST = 5` binding (`SkiaSlotHostBinding`) and RAII
//! `DirectHostRegistry` registrations (`DirectOpsRegistrations`) for [`SkiaHostServices`].

use std::any::{Any, TypeId};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use nve_abi::{
    NveBufferSlice, NveHostCallbacks, NveHostStatus, OwnedHostOps, SurfaceId, SurfaceToken,
    METHOD_WINDOW_REQUEST_FRAME, METHOD_WINDOW_SET_INSPECTOR, SERVICE_WINDOW,
};
use nve_interop::{WindowCommand, WindowHandleId};
use nve_clipboard::{box_clipboard_backend_host_ops, ClipboardBackend, NveModClipboardHostOps};
use nve_desktop_menu::{
    box_desktop_menu_backend_host_ops, ContextMenuRequest, DesktopMenuBackend,
    DesktopMenuCapabilities, MenuItemPatch, MenuItemSpec, NveModDesktopMenuHostOps, TrayIconSpec,
};
use nve_filesystem::{
    box_filesystem_backend_host_ops, FilePickerOptions, FilesystemBackend, NveModFilesystemHostOps,
    SaveFileOptions, StandardPathKind,
};
use nve_haptics::{
    box_haptics_backend_host_ops, HapticsBackend, ImpactStyle, NotificationHaptic,
    NveModHapticsHostOps,
};
use nve_host_services::{
    dispatch_ffi_channel_publish, dispatch_ffi_invoke, CompletionSink, HostEvent,
    HostServiceProvider, InvokeResult, ServiceError, ServiceSlots, TypedEventBus,
};
use nve_linking::{box_linking_backend_host_ops, LinkingBackend, NveModLinkingHostOps};
use nve_secure_store::{
    box_secure_store_backend_host_ops, NveModSecureStoreHostOps, SecureStoreBackend,
};
use nve_system_env::{
    box_system_env_backend_host_ops, LocaleSnapshot, NveModSystemEnvHostOps, SystemEnvBackend,
    ThemeSnapshot,
};

use super::{SkiaHostServices, WindowCommandSink, WindowServiceBackend};

static NEXT_SLOT_OWNER_TAG: AtomicU64 = AtomicU64::new(1);

pub(super) fn scale_to_x100(scale_factor: f32) -> u16 {
    if scale_factor.is_finite() && scale_factor > 0.0 {
        (scale_factor * 100.0).round().clamp(1.0, f32::from(u16::MAX)) as u16
    } else {
        100
    }
}

pub(super) fn resolve_surface_token(surface_id: SurfaceId, token: SurfaceToken) -> SurfaceToken {
    if !token.is_null() {
        token
    } else if !surface_id.is_null() {
        SurfaceToken::new(surface_id, 0)
    } else {
        SurfaceToken::NULL
    }
}

/// Direct in-process [`SystemEnvBackend`] separating shared OS theme state from per-window
/// `scale_factor_x100` so multi-monitor windows never clobber sibling DPI scales.
pub(super) struct SkiaSystemEnvBackend {
    pub(super) theme: Mutex<ThemeSnapshot>,
    pub(super) surface_scales: Mutex<BTreeMap<SurfaceId, u16>>,
    pub(super) locale: Mutex<LocaleSnapshot>,
    pub(super) live_source: Option<Arc<dyn SystemEnvBackend>>,
}

impl SystemEnvBackend for SkiaSystemEnvBackend {
    fn get_theme(&self) -> Result<ThemeSnapshot, ServiceError> {
        Ok(*self.theme.lock().unwrap_or_else(|e| e.into_inner()))
    }

    fn get_locale(&self) -> Result<LocaleSnapshot, ServiceError> {
        Ok(self
            .locale
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone())
    }
}

/// Shared direct window-command queue & sink exposed via [`WindowServiceBackend`].
pub(super) struct SkiaWindowBackend {
    pub(super) window_sink: Mutex<Option<WindowCommandSink>>,
    pub(super) queued_commands: Mutex<VecDeque<WindowCommand>>,
    pub(super) pending_close_responses: Mutex<BTreeSet<WindowHandleId>>,
}

impl SkiaWindowBackend {
    pub(super) fn new() -> Self {
        Self {
            window_sink: Mutex::new(None),
            queued_commands: Mutex::new(VecDeque::new()),
            pending_close_responses: Mutex::new(BTreeSet::new()),
        }
    }

    #[cfg(test)]
    pub(super) fn submit_iter(&self, commands: impl IntoIterator<Item = WindowCommand>) -> usize {
        let sink = self
            .window_sink
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let mut count = 0usize;
        for cmd in commands {
            if let WindowCommand::RespondCloseRequest { handle, .. } = &cmd {
                self.pending_close_responses
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(*handle);
            }
            if let Some(sink) = &sink {
                sink(cmd);
            } else {
                self.queued_commands
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push_back(cmd);
            }
            count += 1;
        }
        count
    }
}

impl WindowServiceBackend for SkiaWindowBackend {
    #[cfg(test)]
    fn submit_commands(&self, commands: &[WindowCommand]) -> usize {
        self.submit_iter(commands.iter().cloned())
    }
}

struct DynClipboard(Arc<dyn ClipboardBackend>);
impl ClipboardBackend for DynClipboard {
    fn read_text(&self) -> Result<Option<String>, ServiceError> { self.0.read_text() }
    fn write_text(&self, text: &str) -> Result<(), ServiceError> { self.0.write_text(text) }
    fn has_text(&self) -> Result<bool, ServiceError> { self.0.has_text() }
    fn clear(&self) -> Result<(), ServiceError> { self.0.clear() }
}

struct DynFilesystem(Arc<dyn FilesystemBackend>);
impl FilesystemBackend for DynFilesystem {
    fn pick_files(&self, opts: &FilePickerOptions) -> Result<Vec<String>, ServiceError> {
        self.0.pick_files(opts)
    }
    fn save_file(&self, opts: &SaveFileOptions) -> Result<Option<String>, ServiceError> {
        self.0.save_file(opts)
    }
    fn standard_path(&self, kind: StandardPathKind) -> Result<String, ServiceError> {
        self.0.standard_path(kind)
    }
}

struct DynSecureStore(Arc<dyn SecureStoreBackend>);
impl SecureStoreBackend for DynSecureStore {
    fn get(&self, service: &str, key: &str) -> Result<Option<Vec<u8>>, ServiceError> {
        self.0.get(service, key)
    }
    fn set(&self, service: &str, key: &str, value: &[u8]) -> Result<(), ServiceError> {
        self.0.set(service, key, value)
    }
    fn delete(&self, service: &str, key: &str) -> Result<bool, ServiceError> {
        self.0.delete(service, key)
    }
}

struct DynLinking(Arc<dyn LinkingBackend>);
impl LinkingBackend for DynLinking {
    fn open_url(&self, url: &str) -> Result<(), ServiceError> { self.0.open_url(url) }
    fn can_open_url(&self, url: &str) -> Result<bool, ServiceError> { self.0.can_open_url(url) }
    fn initial_url(&self) -> Result<Option<String>, ServiceError> { self.0.initial_url() }
    fn take_pending_url(&self) -> Result<Option<String>, ServiceError> { self.0.take_pending_url() }
}

struct DynSystemEnv(Arc<dyn SystemEnvBackend>);
impl SystemEnvBackend for DynSystemEnv {
    fn get_theme(&self) -> Result<ThemeSnapshot, ServiceError> { self.0.get_theme() }
    fn get_locale(&self) -> Result<LocaleSnapshot, ServiceError> { self.0.get_locale() }
}

struct DynHaptics(Arc<dyn HapticsBackend>);
impl HapticsBackend for DynHaptics {
    fn impact(&self, style: ImpactStyle) -> Result<(), ServiceError> { self.0.impact(style) }
    fn notification(&self, kind: NotificationHaptic) -> Result<(), ServiceError> {
        self.0.notification(kind)
    }
    fn selection(&self) -> Result<(), ServiceError> { self.0.selection() }
    fn execute_batch(&self, cmds: &[u8]) -> Result<(), nve_abi::BatchError<ServiceError>> {
        self.0.execute_batch(cmds)
    }
}

struct DynDesktopMenu(Arc<dyn DesktopMenuBackend>);
impl DesktopMenuBackend for DynDesktopMenu {
    fn capabilities(&self) -> Result<DesktopMenuCapabilities, ServiceError> {
        self.0.capabilities()
    }
    fn set_app_menu(&self, items: Vec<MenuItemSpec>) -> Result<(), ServiceError> {
        self.0.set_app_menu(items)
    }
    fn set_window_menu(
        &self,
        window_id: u64,
        items: Vec<MenuItemSpec>,
    ) -> Result<(), ServiceError> {
        self.0.set_window_menu(window_id, items)
    }
    fn update_item(&self, patch: MenuItemPatch) -> Result<(), ServiceError> {
        self.0.update_item(patch)
    }
    fn show_context_menu(&self, req: ContextMenuRequest) -> Result<(), ServiceError> {
        self.0.show_context_menu(req)
    }
    fn set_tray_icon(&self, spec: TrayIconSpec) -> Result<(), ServiceError> {
        self.0.set_tray_icon(spec)
    }
    fn remove_tray_icon(&self, tray_id: u32) -> Result<(), ServiceError> {
        self.0.remove_tray_icon(tray_id)
    }
}

fn register_owned<T>(ops: OwnedHostOps<T>) -> OwnedHostOps<T> {
    let _ = ops.register_global();
    ops
}

/// Owns the Direct-First C-ABI `NveMod<Name>HostOps` tables registered in
/// [`nve_abi::DirectHostRegistry::global`] for a [`SkiaHostServices`] instance and unregisters
/// them safely (`unregister_global` / refcount-drained) on `Drop`.
pub(super) struct DirectOpsRegistrations {
    clipboard: Option<OwnedHostOps<NveModClipboardHostOps>>,
    filesystem: Option<OwnedHostOps<NveModFilesystemHostOps>>,
    secure_store: Option<OwnedHostOps<NveModSecureStoreHostOps>>,
    linking: Option<OwnedHostOps<NveModLinkingHostOps>>,
    system_env: Option<OwnedHostOps<NveModSystemEnvHostOps>>,
    haptics: Option<OwnedHostOps<NveModHapticsHostOps>>,
    desktop_menu: Option<OwnedHostOps<NveModDesktopMenuHostOps>>,
}

impl DirectOpsRegistrations {
    pub(super) fn empty() -> Self {
        Self {
            clipboard: None,
            filesystem: None,
            secure_store: None,
            linking: None,
            system_env: None,
            haptics: None,
            desktop_menu: None,
        }
    }

    pub(super) fn register_from_slots(slots: &ServiceSlots) -> Self {
        let clipboard = slots
            .get_arc::<dyn ClipboardBackend>()
            .map(|b| register_owned(box_clipboard_backend_host_ops(Arc::new(DynClipboard(b)))));
        let filesystem = slots
            .get_arc::<dyn FilesystemBackend>()
            .map(|b| register_owned(box_filesystem_backend_host_ops(Arc::new(DynFilesystem(b)))));
        let secure_store = slots
            .get_arc::<dyn SecureStoreBackend>()
            .map(|b| register_owned(box_secure_store_backend_host_ops(Arc::new(DynSecureStore(b)))));
        let linking = slots
            .get_arc::<dyn LinkingBackend>()
            .map(|b| register_owned(box_linking_backend_host_ops(Arc::new(DynLinking(b)))));
        let system_env = slots
            .get_arc::<dyn SystemEnvBackend>()
            .map(|b| register_owned(box_system_env_backend_host_ops(Arc::new(DynSystemEnv(b)))));
        let haptics = slots
            .get_arc::<dyn HapticsBackend>()
            .map(|b| register_owned(box_haptics_backend_host_ops(Arc::new(DynHaptics(b)))));
        let desktop_menu = slots.get_arc::<dyn DesktopMenuBackend>().map(|b| {
            register_owned(box_desktop_menu_backend_host_ops(Arc::new(DynDesktopMenu(b))))
        });
        Self {
            clipboard,
            filesystem,
            secure_store,
            linking,
            system_env,
            haptics,
            desktop_menu,
        }
    }
}

impl Drop for DirectOpsRegistrations {
    fn drop(&mut self) {
        if let Some(ops) = &self.clipboard { ops.unregister_global(); }
        if let Some(ops) = &self.filesystem { ops.unregister_global(); }
        if let Some(ops) = &self.secure_store { ops.unregister_global(); }
        if let Some(ops) = &self.linking { ops.unregister_global(); }
        if let Some(ops) = &self.system_env { ops.unregister_global(); }
        if let Some(ops) = &self.haptics { ops.unregister_global(); }
        if let Some(ops) = &self.desktop_menu { ops.unregister_global(); }
    }
}

/// Per-window / per-generation lean `NVE_IFACE_HOST = 5` binding tagging all `Pending` calls
/// with a unique `owner_tag` so sibling windows and reloads remain strictly isolated.
pub struct SkiaSlotHostBinding {
    host: Arc<SkiaHostServices>,
    owner_tag: u64,
}

impl SkiaSlotHostBinding {
    pub(super) fn new(host: Arc<SkiaHostServices>) -> Arc<Self> {
        let owner_tag = NEXT_SLOT_OWNER_TAG.fetch_add(1, Ordering::Relaxed).max(1);
        Arc::new(Self { host, owner_tag })
    }

    #[inline]
    pub fn owner_tag(&self) -> u64 {
        self.owner_tag
    }

    pub fn callbacks(self: &Arc<Self>) -> NveHostCallbacks {
        NveHostCallbacks {
            host_ctx: Arc::as_ptr(self) as *mut c_void,
            invoke: Some(skia_slot_invoke),
            channel_publish: Some(skia_slot_channel_publish),
        }
    }
}

impl HostServiceProvider for SkiaSlotHostBinding {
    fn invoke_raw_with_id(
        &self,
        service_id: u32,
        method_id: u32,
        request_id: u64,
        request: &[u8],
    ) -> Result<InvokeResult, ServiceError> {
        self.host.invoke_raw_with_id_for_owner(
            self.owner_tag,
            service_id,
            method_id,
            request_id,
            request,
        )
    }

    fn channel_publish(
        &self,
        channel_id: u32,
        retain: bool,
        payload: &[u8],
    ) -> Result<(), ServiceError> {
        self.host.channel_publish(channel_id, retain, payload)
    }

    fn poll_host_events(&self) -> Vec<HostEvent> {
        self.host.poll_host_events()
    }
}

#[cfg(test)]
pub(super) fn direct_service_callbacks(svc: &Arc<SkiaHostServices>) -> NveHostCallbacks {
    NveHostCallbacks {
        host_ctx: Arc::as_ptr(svc) as *mut c_void,
        invoke: Some(skia_host_invoke),
        channel_publish: Some(skia_host_channel_publish),
    }
}

#[cfg(test)]
unsafe extern "C" fn skia_host_invoke(
    host_ctx: *mut c_void,
    service_id: u32,
    method_id: u32,
    request_id: u64,
    request: NveBufferSlice,
    out_buf: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> i32 {
    if host_ctx.is_null() {
        return NveHostStatus::InvalidArg.as_i32();
    }
    // SAFETY: `host_ctx` is a pinned `Arc<SkiaHostServices>` pointer from `SkiaHostServices::callbacks`.
    unsafe {
        dispatch_ffi_invoke::<SkiaHostServices>(
            host_ctx,
            service_id,
            method_id,
            request_id,
            request,
            out_buf,
            out_cap,
            out_len,
        )
    }
}

#[cfg(test)]
unsafe extern "C" fn skia_host_channel_publish(
    host_ctx: *mut c_void,
    channel_id: u32,
    flags: u32,
    payload: NveBufferSlice,
) -> i32 {
    // SAFETY: `host_ctx` is a pinned `Arc<SkiaHostServices>` pointer from `SkiaHostServices::callbacks`.
    unsafe { dispatch_ffi_channel_publish::<SkiaHostServices>(host_ctx, channel_id, flags, payload) }
}

unsafe extern "C" fn skia_slot_invoke(
    host_ctx: *mut c_void,
    service_id: u32,
    method_id: u32,
    request_id: u64,
    request: NveBufferSlice,
    out_buf: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> i32 {
    if host_ctx.is_null() {
        return NveHostStatus::InvalidArg.as_i32();
    }
    // SAFETY: `host_ctx` is a pinned `Arc<SkiaSlotHostBinding>` pointer from `SkiaSlotHostBinding::callbacks`.
    unsafe {
        dispatch_ffi_invoke::<SkiaSlotHostBinding>(
            host_ctx,
            service_id,
            method_id,
            request_id,
            request,
            out_buf,
            out_cap,
            out_len,
        )
    }
}

unsafe extern "C" fn skia_slot_channel_publish(
    host_ctx: *mut c_void,
    channel_id: u32,
    flags: u32,
    payload: NveBufferSlice,
) -> i32 {
    // SAFETY: `host_ctx` is a pinned `Arc<SkiaSlotHostBinding>` pointer from `SkiaSlotHostBinding::callbacks`.
    unsafe {
        dispatch_ffi_channel_publish::<SkiaSlotHostBinding>(host_ctx, channel_id, flags, payload)
    }
}

impl HostServiceProvider for SkiaHostServices {
    fn invoke_raw_with_id(
        &self,
        service_id: u32,
        method_id: u32,
        request_id: u64,
        request: &[u8],
    ) -> Result<InvokeResult, ServiceError> {
        self.invoke_raw_with_id_for_owner(0, service_id, method_id, request_id, request)
    }

    fn invoke_raw_with_id_for_owner(
        &self,
        owner_tag: u64,
        service_id: u32,
        method_id: u32,
        request_id: u64,
        request: &[u8],
    ) -> Result<InvokeResult, ServiceError> {
        if service_id == SERVICE_WINDOW {
            if method_id == METHOD_WINDOW_REQUEST_FRAME {
                self.request_frame_wake();
                return Ok(InvokeResult::Ready(Vec::new().into()));
            }
            if method_id == METHOD_WINDOW_SET_INSPECTOR {
                if request.len() > 1 {
                    return Err(ServiceError::InvalidArg(
                        "METHOD_WINDOW_SET_INSPECTOR expects 0 or 1 byte".to_owned(),
                    ));
                }
                let bits = request.first().copied();
                let sink = self
                    .inspector_sink
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone();
                if let Some(sink) = sink {
                    sink(owner_tag, bits);
                } else {
                    *self
                        .pending_inspector
                        .lock()
                        .unwrap_or_else(|e| e.into_inner()) = Some((owner_tag, bits));
                }
                return Ok(InvokeResult::Ready(Vec::new().into()));
            }
            return Err(ServiceError::Unsupported);
        }
        self.inner
            .invoke_raw_with_id_for_owner(owner_tag, service_id, method_id, request_id, request)
    }

    fn channel_publish(
        &self,
        channel_id: u32,
        retain: bool,
        payload: &[u8],
    ) -> Result<(), ServiceError> {
        self.inner.channel_publish(channel_id, retain, payload)
    }

    fn poll_host_events(&self) -> Vec<HostEvent> {
        self.inner.poll_host_events()
    }

    fn typed_event_bus(&self) -> Option<&TypedEventBus> {
        Some(&self.typed_events)
    }

    fn host_completion_sink(&self) -> Option<&CompletionSink> {
        self.inner.host_completion_sink()
    }

    fn typed_service(
        &self,
        service_id: u32,
        method_id: u32,
        type_id: TypeId,
    ) -> Option<Arc<dyn Any + Send + Sync>> {
        if service_id == SERVICE_WINDOW {
            return (self.window_backend_typed.0 == type_id)
                .then(|| Arc::clone(&self.window_backend_typed.1));
        }
        self.inner.typed_service(service_id, method_id, type_id)
    }

    fn take_async_response(&self, request_id: u64) -> Option<Result<Vec<u8>, ServiceError>> {
        self.inner.take_async_response(request_id)
    }

    fn cancel_pending(&self) -> usize {
        self.inner.cancel_pending()
    }

    fn discard_pending(&self) -> usize {
        self.inner.discard_pending()
    }

    fn discard_pending_for_owner(&self, owner_tag: u64) -> usize {
        self.inner.discard_pending_for_owner(owner_tag)
    }
}
