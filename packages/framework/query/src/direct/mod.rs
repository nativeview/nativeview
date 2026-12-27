//! Direct-FFI stateful Rust service implementing [`crate::spec::QueryHybrid`] over
//! [`crate::QueryClient`], byte-erased `raw_api`, built-in `nativeview-http` off-thread transport
//! (EXT-2 + EXT-6), and EXT-3 `slots_changed` push events.
//!
//! Locks are never held across network I/O or `push_query_slots_changed` emissions so re-entrant
//! event listeners can safely read snapshots without deadlocking.

mod async_ops;
mod http_bridge;
pub(crate) mod raw_api;
#[cfg(target_arch = "wasm32")]
pub mod wasm_fetch;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use nativeview_abi::NvModStatus;
use nativeview_rpc::{CborCodec, ProcId, Tag64};

#[cfg(not(target_arch = "wasm32"))]
use nativeview_http::{
    direct::{DirectHttpEngine, HttpAsyncBackend},
    rpc_transport::HttpRpcConfig,
};

#[cfg(not(target_arch = "wasm32"))]
use self::http_bridge::build_http_engine_and_rpc_cfg;
use self::http_bridge::{map_options, to_spec_snapshot, DummyTransport};
use self::raw_api::{pack_handle, unpack_handle};
use crate::spec::{
    push_query_slots_changed, QueryClientConfig as SpecClientConfig, QueryClientHandle,
    QueryDirtyEvent, QueryHybrid, QueryOptions as SpecQueryOptions,
    QuerySnapshot as SpecQuerySnapshot,
};
#[cfg(target_arch = "wasm32")]
use crate::types::ManualClock;
#[cfg(not(target_arch = "wasm32"))]
use crate::types::SystemClock;
use crate::types::{
    FetchTicket, QueryClientConfig as CoreClientConfig, QueryOptions as CoreQueryOptions, Shared,
};
use crate::QueryClient;

struct QueryClientEntry {
    cache: QueryClient<DummyTransport, CborCodec>,
    proc_names: HashMap<ProcId, String>,
    #[cfg(not(target_arch = "wasm32"))]
    http: Arc<DirectHttpEngine>,
    #[cfg(not(target_arch = "wasm32"))]
    rpc_cfg: HttpRpcConfig,
    #[cfg(target_arch = "wasm32")]
    base_url: String,
    #[cfg(target_arch = "wasm32")]
    rpc_prefix: String,
    #[cfg(target_arch = "wasm32")]
    bearer_token: Option<String>,
    #[cfg(target_arch = "wasm32")]
    timeout_ms: u32,
}

#[cfg(not(target_arch = "wasm32"))]
struct InFlightCancel {
    http: Arc<DirectHttpEngine>,
    http_req_id: Option<u64>,
    client_id: u64,
    ticket: Option<FetchTicket>,
    cancelled: bool,
}

#[cfg(target_arch = "wasm32")]
struct WasmInFlight {
    client_id: u64,
    ticket: Option<FetchTicket>,
}

struct QueryEngineInner {
    next_id: u64,
    clients: HashMap<u64, QueryClientEntry>,
    #[cfg(not(target_arch = "wasm32"))]
    in_flight: HashMap<u64, InFlightCancel>,
    #[cfg(target_arch = "wasm32")]
    in_flight: HashMap<u64, WasmInFlight>,
}

impl Default for QueryEngineInner {
    fn default() -> Self {
        Self {
            next_id: 1,
            clients: HashMap::new(),
            in_flight: HashMap::new(),
        }
    }
}

/// Thread-safe Direct-FFI query & mutation cache engine with built-in HTTP RPC transport and push
/// invalidation events.
#[derive(Clone, Default)]
pub struct DirectQueryEngine {
    inner: Arc<Mutex<QueryEngineInner>>,
}

impl DirectQueryEngine {
    /// Creates a new empty [`DirectQueryEngine`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn lock_inner(&self) -> std::sync::MutexGuard<'_, QueryEngineInner> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn emit_dirty_if_any(&self, client_id: u64) {
        let handles = {
            let inner = self.lock_inner();
            match inner.clients.get(&client_id) {
                Some(entry) => entry.cache.drain_dirty_packed_handles(),
                None => Vec::new(),
            }
        };
        if !handles.is_empty() {
            let _ = push_query_slots_changed(QueryDirtyEvent {
                client_id,
                query_handles: handles,
            });
        }
    }
}

impl QueryHybrid for DirectQueryEngine {
    fn create_client(&mut self, config: SpecClientConfig) -> Result<QueryClientHandle, NvModStatus> {
        let default_opts = CoreQueryOptions {
            stale_time_ms: u32::try_from(config.default_stale_time_ms).unwrap_or(u32::MAX),
            gc_time_ms: if config.default_gc_time_ms == 0 {
                CoreQueryOptions::default().gc_time_ms
            } else {
                u32::try_from(config.default_gc_time_ms).unwrap_or(u32::MAX)
            },
            ..CoreQueryOptions::default()
        };
        let core_cfg = CoreClientConfig {
            default_options: default_opts,
            ..CoreClientConfig::default()
        };

        #[cfg(not(target_arch = "wasm32"))]
        let clock: Shared<dyn crate::Clock> = Shared::new(SystemClock::new());
        #[cfg(target_arch = "wasm32")]
        let clock: Shared<dyn crate::Clock> = Shared::new(ManualClock::new(1_000));

        let cache = QueryClient::with_clock(DummyTransport, CborCodec::default(), clock, core_cfg);

        #[cfg(not(target_arch = "wasm32"))]
        let (http, rpc_cfg) = build_http_engine_and_rpc_cfg(&config)?;
        #[cfg(target_arch = "wasm32")]
        let _ = config.allow_loopback;

        let mut inner = self.lock_inner();
        let id = inner.next_id;
        inner.next_id = inner.next_id.checked_add(1).ok_or(NvModStatus::InternalError)?;
        inner.clients.insert(
            id,
            QueryClientEntry {
                cache,
                proc_names: HashMap::new(),
                #[cfg(not(target_arch = "wasm32"))]
                http,
                #[cfg(not(target_arch = "wasm32"))]
                rpc_cfg,
                #[cfg(target_arch = "wasm32")]
                base_url: config.base_url,
                #[cfg(target_arch = "wasm32")]
                rpc_prefix: config.rpc_prefix,
                #[cfg(target_arch = "wasm32")]
                bearer_token: config.bearer_token,
                #[cfg(target_arch = "wasm32")]
                timeout_ms: config.timeout_ms,
            },
        );
        Ok(QueryClientHandle(id))
    }

    fn destroy_client(&mut self, client: QueryClientHandle) -> Result<(), NvModStatus> {
        let mut inner = self.lock_inner();
        if inner.clients.remove(&client.raw()).is_some() {
            Ok(())
        } else {
            Err(NvModStatus::NullHandle)
        }
    }

    fn live_client_count(&mut self) -> u32 {
        let inner = self.lock_inner();
        u32::try_from(inner.clients.len()).unwrap_or(u32::MAX)
    }

    fn subscribe(
        &mut self,
        client: QueryClientHandle,
        proc_name: &str,
        arg_bytes: &[u8],
        tags: Vec<String>,
        opts: SpecQueryOptions,
    ) -> Result<u64, NvModStatus> {
        if proc_name.is_empty() {
            return Err(NvModStatus::InvalidArg);
        }
        let proc_id = ProcId::of(proc_name);
        let tag_ids: Vec<Tag64> = tags.iter().map(|t| Tag64::of(t)).collect();
        let mut inner = self.lock_inner();
        let entry = inner.clients.get_mut(&client.raw()).ok_or(NvModStatus::NullHandle)?;
        entry
            .proc_names
            .entry(proc_id)
            .or_insert_with(|| proc_name.to_owned());
        let core_opts = map_options(&opts, entry.cache.config().default_options);
        let qh = entry
            .cache
            .subscribe_raw(proc_id, Bytes::copy_from_slice(arg_bytes), &tag_ids, core_opts);
        Ok(pack_handle(qh))
    }

    fn unsubscribe(&mut self, client: QueryClientHandle, handle: u64) -> Result<(), NvModStatus> {
        self.unsubscribe_with_enabled(client, handle, true)
    }

    fn unsubscribe_with_enabled(
        &mut self,
        client: QueryClientHandle,
        handle: u64,
        was_enabled: bool,
    ) -> Result<(), NvModStatus> {
        let inner = self.lock_inner();
        let entry = inner.clients.get(&client.raw()).ok_or(NvModStatus::NullHandle)?;
        entry
            .cache
            .unsubscribe_with_enabled(unpack_handle(handle), was_enabled);
        Ok(())
    }

    fn adjust_slot_enabled(
        &mut self,
        client: QueryClientHandle,
        handle: u64,
        was_enabled: bool,
        now_enabled: bool,
    ) -> Result<(), NvModStatus> {
        let inner = self.lock_inner();
        let entry = inner.clients.get(&client.raw()).ok_or(NvModStatus::NullHandle)?;
        entry
            .cache
            .adjust_slot_enabled(unpack_handle(handle), was_enabled, now_enabled);
        Ok(())
    }

    fn read(&mut self, client: QueryClientHandle, handle: u64) -> Result<SpecQuerySnapshot, NvModStatus> {
        let inner = self.lock_inner();
        let entry = inner.clients.get(&client.raw()).ok_or(NvModStatus::NullHandle)?;
        let raw = entry
            .cache
            .read_raw(unpack_handle(handle))
            .ok_or(NvModStatus::NotFound)?;
        Ok(to_spec_snapshot(raw))
    }

    fn is_stale(&mut self, client: QueryClientHandle, handle: u64) -> Result<bool, NvModStatus> {
        let inner = self.lock_inner();
        let entry = inner.clients.get(&client.raw()).ok_or(NvModStatus::NullHandle)?;
        entry
            .cache
            .is_stale_raw(unpack_handle(handle))
            .ok_or(NvModStatus::NotFound)
    }

    fn live_slot_count(&mut self, client: QueryClientHandle) -> Result<u32, NvModStatus> {
        let inner = self.lock_inner();
        let entry = inner.clients.get(&client.raw()).ok_or(NvModStatus::NullHandle)?;
        Ok(u32::try_from(entry.cache.live_slot_count()).unwrap_or(u32::MAX))
    }

    fn fetch(
        &mut self,
        request_id: u64,
        client: QueryClientHandle,
        handle: u64,
        done: impl FnOnce(Result<SpecQuerySnapshot, NvModStatus>) + Send + 'static,
    ) {
        self.fetch_impl(request_id, client, handle, done);
    }

    fn fetch_cancel(&mut self, request_id: u64) {
        self.fetch_cancel_impl(request_id);
    }

    fn run_action(
        &mut self,
        request_id: u64,
        client: QueryClientHandle,
        proc_name: &str,
        arg_bytes: &[u8],
        done: impl FnOnce(Result<Vec<u8>, NvModStatus>) + Send + 'static,
    ) {
        self.run_action_impl(request_id, client, proc_name, arg_bytes, done);
    }

    fn run_action_cancel(&mut self, request_id: u64) {
        self.run_action_cancel_impl(request_id);
    }

    fn set_query_data(
        &mut self,
        client: QueryClientHandle,
        proc_name: &str,
        arg_bytes: &[u8],
        data_bytes: &[u8],
    ) -> Result<(), NvModStatus> {
        if proc_name.is_empty() {
            return Err(NvModStatus::InvalidArg);
        }
        let client_id = client.raw();
        let proc_id = ProcId::of(proc_name);
        {
            let mut inner = self.lock_inner();
            let entry = inner.clients.get_mut(&client_id).ok_or(NvModStatus::NullHandle)?;
            entry
                .proc_names
                .entry(proc_id)
                .or_insert_with(|| proc_name.to_owned());
            let _ = entry.cache.set_query_data_raw(
                proc_id,
                Bytes::copy_from_slice(arg_bytes),
                Bytes::copy_from_slice(data_bytes),
            );
        }
        self.emit_dirty_if_any(client_id);
        Ok(())
    }

    fn invalidate_tag(&mut self, client: QueryClientHandle, tag: &str) -> Result<u32, NvModStatus> {
        if tag.is_empty() {
            return Err(NvModStatus::InvalidArg);
        }
        let client_id = client.raw();
        let count = {
            let inner = self.lock_inner();
            let entry = inner.clients.get(&client_id).ok_or(NvModStatus::NullHandle)?;
            let active = entry.cache.invalidate_tags(&[Tag64::of(tag)]);
            u32::try_from(active.len()).unwrap_or(u32::MAX)
        };
        self.emit_dirty_if_any(client_id);
        Ok(count)
    }

    fn invalidate_all(&mut self, client: QueryClientHandle) -> Result<u32, NvModStatus> {
        let client_id = client.raw();
        let count = {
            let inner = self.lock_inner();
            let entry = inner.clients.get(&client_id).ok_or(NvModStatus::NullHandle)?;
            let active = entry.cache.invalidate_all();
            u32::try_from(active.len()).unwrap_or(u32::MAX)
        };
        self.emit_dirty_if_any(client_id);
        Ok(count)
    }

    fn clear(&mut self, client: QueryClientHandle) -> Result<(), NvModStatus> {
        let client_id = client.raw();
        #[cfg(not(target_arch = "wasm32"))]
        let to_cancel: Vec<(Arc<DirectHttpEngine>, u64)> = {
            let mut inner = self.lock_inner();
            let entry = inner.clients.get(&client_id).ok_or(NvModStatus::NullHandle)?;
            entry.cache.clear();
            let mut cancels = Vec::new();
            let mut remove_ids = Vec::new();
            for (&req_id, inflight) in &mut inner.in_flight {
                if inflight.client_id == client_id {
                    inflight.cancelled = true;
                    if let Some(hid) = inflight.http_req_id.take() {
                        cancels.push((Arc::clone(&inflight.http), hid));
                        remove_ids.push(req_id);
                    }
                }
            }
            for req_id in remove_ids {
                inner.in_flight.remove(&req_id);
            }
            cancels
        };
        #[cfg(not(target_arch = "wasm32"))]
        for (http, hid) in to_cancel {
            http.cancel(hid);
        }
        #[cfg(target_arch = "wasm32")]
        {
            let mut inner = self.lock_inner();
            let entry = inner.clients.get(&client_id).ok_or(NvModStatus::NullHandle)?;
            entry.cache.clear();
            inner.in_flight.retain(|_, v| v.client_id != client_id);
        }
        self.emit_dirty_if_any(client_id);
        Ok(())
    }

    fn dehydrate(&mut self, client: QueryClientHandle) -> Result<Vec<u8>, NvModStatus> {
        let inner = self.lock_inner();
        let entry = inner.clients.get(&client.raw()).ok_or(NvModStatus::NullHandle)?;
        entry.cache.dehydrate_bytes().map_err(|_| NvModStatus::Codec)
    }

    fn hydrate(&mut self, client: QueryClientHandle, nv0q_bytes: &[u8]) -> Result<u32, NvModStatus> {
        let client_id = client.raw();
        let count = {
            let inner = self.lock_inner();
            let entry = inner.clients.get(&client_id).ok_or(NvModStatus::NullHandle)?;
            let n = entry
                .cache
                .hydrate_bytes(nv0q_bytes)
                .map_err(|_| NvModStatus::Codec)?;
            u32::try_from(n).unwrap_or(u32::MAX)
        };
        self.emit_dirty_if_any(client_id);
        Ok(count)
    }

    fn on_focus(&mut self, client: QueryClientHandle) -> Result<Vec<u64>, NvModStatus> {
        let inner = self.lock_inner();
        let entry = inner.clients.get(&client.raw()).ok_or(NvModStatus::NullHandle)?;
        Ok(entry
            .cache
            .on_window_focus()
            .into_iter()
            .map(pack_handle)
            .collect())
    }

    fn on_reconnect(&mut self, client: QueryClientHandle) -> Result<Vec<u64>, NvModStatus> {
        let inner = self.lock_inner();
        let entry = inner.clients.get(&client.raw()).ok_or(NvModStatus::NullHandle)?;
        Ok(entry
            .cache
            .on_network_online()
            .into_iter()
            .map(pack_handle)
            .collect())
    }
}
