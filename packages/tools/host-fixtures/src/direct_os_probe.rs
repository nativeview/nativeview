//! `nv_direct_os_probe_get_interface`: live `NV_IFACE_DIRECT_HOST` probe app exported by
//! `libnativeview_host_fixture_app` so foreign host suites (Dart/Flutter, Swift, JNI, C++) can exercise
//! every Direct-FFI OS module (`clipboard`, `filesystem`, `haptics`, `linking`, `secure-store`,
//! `system-env`) end-to-end across `libnv_runtime` v8, including async completion, explicit
//! cancellation, retained `DirectEventHub` snapshot replay, and `unregister_host_ops`.

#[path = "direct_os_probe_cmds.rs"]
mod cmds;

use std::sync::{Arc, Mutex};

use nativeview_abi::{
    BinWriter, EventBatchBuf, FrameId, HostServiceId, LocalAsyncTable, NodeId, NvDirectHostEnv,
    NvModStatus, NvPropsRef, SurfaceId, TimestampUs, ValidatedEvents,
};
use nativeview_engine::NvApp;
use nativeview_linking::spec::LinkingBackend as _;
use nativeview_linking::{
    DirectLinkingClient, EVENT_URL_RECEIVED, NV_MOD_LINKING_SERVICE_ID,
};
use nativeview_system_env::{
    decode_system_env_locale_changed, decode_system_env_theme_changed, TextDirection,
    EVENT_LOCALE_CHANGED, EVENT_THEME_CHANGED, NV_MOD_SYSTEM_ENV_SERVICE_ID,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum AsyncModuleKind {
    Clipboard,
    Filesystem,
}

pub(super) type PendingEventQueue = Arc<Mutex<Vec<(String, Vec<u8>)>>>;

pub(super) struct DirectOsProbeApp {
    pub(super) surface_id: SurfaceId,
    pub(super) direct_env: Option<NvDirectHostEnv>,
    pub(super) local_async: Arc<LocalAsyncTable>,
    pub(super) async_events: PendingEventQueue,
    pub(super) last_async: Option<(AsyncModuleKind, u64)>,
    pub(super) emitted: EventBatchBuf,
    pub(super) drained: EventBatchBuf,
}

impl DirectOsProbeApp {
    pub(super) fn push_event(&mut self, name: &str, payload: &[u8]) {
        self.emitted
            .push_custom(self.surface_id, NodeId::ROOT, TimestampUs(0), name, payload);
    }

    pub(super) fn flush_async_events(&mut self) -> bool {
        let queued: Vec<(String, Vec<u8>)> = {
            let mut guard = self.async_events.lock().unwrap_or_else(|e| e.into_inner());
            std::mem::take(&mut *guard)
        };
        let had = !queued.is_empty();
        for (name, payload) in queued {
            self.push_event(&name, &payload);
        }
        had
    }

    pub(super) fn push_status(&mut self, name: &str, status: NvModStatus) {
        let mut w = BinWriter::with_capacity(32);
        w.map(|m| {
            m.key("status").i64(i64::from(status.as_i32()));
        });
        let payload = w.finish().unwrap_or_default();
        self.push_event(name, &payload);
    }

    pub(super) fn push_async_started(&mut self, op: &str, req_id: u64) {
        let mut w = BinWriter::with_capacity(64);
        w.map(|m| {
            m.key("op").str(op);
            m.key("req_id").i64(req_id as i64);
        });
        let payload = w.finish().unwrap_or_default();
        self.push_event("async_started", &payload);
    }
}

pub(super) fn status_code(res: Result<(), NvModStatus>) -> i32 {
    match res {
        Ok(()) => NvModStatus::Ok.as_i32(),
        Err(st) => st.as_i32(),
    }
}

pub(super) fn status_code_val<T>(res: &Result<T, NvModStatus>) -> i32 {
    match res {
        Ok(_) => NvModStatus::Ok.as_i32(),
        Err(st) => st.as_i32(),
    }
}

pub(super) fn text_direction_u8(v: TextDirection) -> u8 {
    v as u8
}

impl NvApp for DirectOsProbeApp {
    fn create(surface_id: SurfaceId) -> Self {
        Self {
            surface_id,
            direct_env: None,
            local_async: Arc::new(LocalAsyncTable::new()),
            async_events: Arc::new(Mutex::new(Vec::new())),
            last_async: None,
            emitted: EventBatchBuf::default(),
            drained: EventBatchBuf::default(),
        }
    }

    fn render(&mut self, _frame_id: FrameId) -> &[u8] {
        &[]
    }

    fn dispatch_events(&mut self, _events: ValidatedEvents<'_>) -> bool {
        false
    }

    fn bind_direct_host(&mut self, env: Option<NvDirectHostEnv>) {
        if env.is_none() {
            self.local_async.clear();
            self.last_async = None;
        }
        self.direct_env = env;
    }

    fn dispatch_direct_completion(
        &mut self,
        local_req_id: u64,
        status: i32,
        payload: &[u8],
    ) -> bool {
        let ran = self.local_async.complete(local_req_id, status, payload);
        let flushed = self.flush_async_events();
        ran || flushed
    }

    fn dispatch_direct_event(
        &mut self,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        payload: &[u8],
    ) -> bool {
        if service_id == NV_MOD_SYSTEM_ENV_SERVICE_ID
            && event_id == EVENT_THEME_CHANGED
            && let Ok(ev) = decode_system_env_theme_changed(payload)
        {
            let t = ev.snapshot;
            let mut w = BinWriter::with_capacity(128);
            w.map(|m| {
                m.key("flags").i64(i64::from(flags));
                m.key("color_scheme").i64(i64::from(t.color_scheme.as_u8()));
                m.key("contrast").i64(i64::from(t.contrast.as_u8()));
                m.key("reduced_motion").bool(t.reduced_motion);
                m.key("reduced_transparency").bool(t.reduced_transparency);
                m.key("accent_rgba").i64(i64::from(t.accent_rgba));
                m.key("font_scale_x1000").i64(i64::from(t.font_scale_x1000));
                m.key("scale_factor_x100").i64(i64::from(t.scale_factor_x100));
            });
            let out = w.finish().unwrap_or_default();
            self.push_event("direct_theme", &out);
            return true;
        } else if service_id == NV_MOD_SYSTEM_ENV_SERVICE_ID
            && event_id == EVENT_LOCALE_CHANGED
            && let Ok(ev) = decode_system_env_locale_changed(payload)
        {
            let l = ev.locale;
            let mut w = BinWriter::with_capacity(160);
            w.map(|m| {
                m.key("flags").i64(i64::from(flags));
                m.key("tag").str(&l.tag);
                m.key("language").str(&l.language);
                m.key("region").str(&l.region);
                m.key("text_direction")
                    .i64(i64::from(text_direction_u8(l.text_direction)));
                m.key("uses_24h_clock").bool(l.uses_24h_clock);
                m.key("timezone").str(&l.timezone);
            });
            let out = w.finish().unwrap_or_default();
            self.push_event("direct_locale", &out);
            return true;
        } else if service_id == NV_MOD_LINKING_SERVICE_ID
            && event_id == EVENT_URL_RECEIVED
            && payload.is_empty()
        {
            // Payload-free wake-up: drain the host's queue (the single source of truth).
            let mut count = 0i64;
            let mut last = String::new();
            if let Some(env) = self.direct_env {
                // SAFETY: `env` is live for this synchronous owner-thread dispatch.
                let client = unsafe { DirectLinkingClient::from_env(env, Arc::clone(&self.local_async)) };
                while let Some(Ok(Some(url))) = client.as_ref().map(|c| c.take_pending_url()) {
                    count += 1;
                    last = url;
                }
            }
            let mut w = BinWriter::with_capacity(last.len().saturating_add(64));
            w.map(|m| {
                m.key("flags").i64(i64::from(flags));
                m.key("count").i64(count);
                m.key("url").str(&last);
            });
            let out = w.finish().unwrap_or_default();
            self.push_event("direct_url", &out);
            return true;
        }
        false
    }

    fn set_props(&mut self, props: NvPropsRef<'_>) -> bool {
        let Some(cmd) = props.get("cmd").and_then(|v| v.as_str()) else {
            return false;
        };
        match cmd {
            "ops_presence" => self.cmd_ops_presence(),
            "clipboard_sync" => self.cmd_clipboard_sync(props),
            "clipboard_read_async" => self.cmd_clipboard_read_async(),
            "filesystem_std_path" => self.cmd_filesystem_std_path(props),
            "filesystem_pick_files" => self.cmd_filesystem_pick_files(props),
            "filesystem_save_file" => self.cmd_filesystem_save_file(props),
            "cancel_last_async" => self.cmd_cancel_last_async(),
            "haptics_all" => self.cmd_haptics_all(),
            "linking_probe" => self.cmd_linking_probe(props),
            "secure_store_probe" => self.cmd_secure_store_probe(props),
            "system_env_probe" => self.cmd_system_env_probe(),
            _ => return false,
        }
        true
    }

    fn drain_emitted_events(&mut self) -> ValidatedEvents<'_> {
        self.flush_async_events();
        std::mem::swap(&mut self.drained, &mut self.emitted);
        self.emitted.clear();
        self.drained.as_validated()
    }
}

nativeview_engine::export_nv_app!(DirectOsProbeApp, symbol = nv_direct_os_probe_get_interface);
