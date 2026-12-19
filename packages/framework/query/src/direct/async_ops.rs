//! Async EXT-2 `fetch` and `run_action` execution and cooperative cancellation for
//! [`super::DirectQueryEngine`] across both native (`nativeview-http`) and `wasm32`
//! (`nv_query_fetch`) transports.

#[cfg(not(target_arch = "wasm32"))]
use std::sync::Arc;

use nativeview_abi::NvModStatus;
use nativeview_rpc::{RawReply, TransportError};

#[cfg(not(target_arch = "wasm32"))]
use nativeview_http::direct::HttpAsyncBackend;

#[cfg(not(target_arch = "wasm32"))]
use super::http_bridge::{build_http_rpc_request, classify_direct_http_response};
#[cfg(target_arch = "wasm32")]
use super::http_bridge::classify_wasm_http_response;
use super::http_bridge::{map_action_reply_status, to_spec_snapshot};
use super::raw_api::unpack_handle;
#[cfg(target_arch = "wasm32")]
use super::wasm_fetch;
#[cfg(not(target_arch = "wasm32"))]
use super::InFlightCancel;
#[cfg(target_arch = "wasm32")]
use super::WasmInFlight;
use super::DirectQueryEngine;
use crate::spec::{QueryClientHandle, QuerySnapshot as SpecQuerySnapshot};

impl DirectQueryEngine {
    #[cfg(not(target_arch = "wasm32"))]
    fn finish_register_in_flight(&self, request_id: u64, http_req_id: Option<u64>) {
        let cancel_now = {
            let mut inner = self.lock_inner();
            if let Some(entry) = inner.in_flight.get_mut(&request_id) {
                if entry.cancelled {
                    let removed = inner.in_flight.remove(&request_id);
                    removed.and_then(|c| http_req_id.map(|hid| (c.http, hid)))
                } else {
                    entry.http_req_id = http_req_id;
                    if http_req_id.is_none() {
                        inner.in_flight.remove(&request_id);
                    }
                    None
                }
            } else {
                None
            }
        };
        if let Some((http, hid)) = cancel_now {
            http.cancel(hid);
        }
    }

    pub(super) fn fetch_impl(
        &self,
        request_id: u64,
        client: QueryClientHandle,
        handle: u64,
        done: impl FnOnce(Result<SpecQuerySnapshot, NvModStatus>) + Send + 'static,
    ) {
        let client_id = client.raw();
        let qhandle = unpack_handle(handle);

        #[cfg(not(target_arch = "wasm32"))]
        {
            let prep = {
                let mut inner = self.lock_inner();
                let Some(entry) = inner.clients.get(&client_id) else {
                    drop(inner);
                    done(Err(NvModStatus::NullHandle));
                    return;
                };
                if entry.rpc_cfg.base_url.is_empty() {
                    drop(inner);
                    done(Err(NvModStatus::InvalidArg));
                    return;
                }
                let Some((ticket, proc_id, args)) = entry.cache.begin_fetch_raw(qhandle) else {
                    let existing = entry.cache.read_raw(qhandle);
                    drop(inner);
                    match existing {
                        Some(raw) => done(Ok(to_spec_snapshot(raw))),
                        None => done(Err(NvModStatus::NotFound)),
                    }
                    return;
                };
                let Some(proc_name) = entry.proc_names.get(&proc_id).cloned() else {
                    entry.cache.cancel_fetch_ticket(ticket);
                    drop(inner);
                    done(Err(NvModStatus::NotFound));
                    return;
                };
                let req = build_http_rpc_request(&entry.rpc_cfg, &proc_name, &args);
                let http = Arc::clone(&entry.http);
                inner.in_flight.insert(
                    request_id,
                    InFlightCancel {
                        http: Arc::clone(&http),
                        http_req_id: None,
                        client_id,
                        ticket: Some(ticket),
                        cancelled: false,
                    },
                );
                (ticket, http, req)
            };
            self.emit_dirty_if_any(client_id);

            let (ticket, http, req) = prep;
            let engine_clone = self.clone();
            let http_req_id = http.send(
                req,
                Box::new(move |http_res| {
                    {
                        let mut inner = engine_clone.lock_inner();
                        inner.in_flight.remove(&request_id);
                    }
                    let reply_res: Result<RawReply, TransportError> = match http_res {
                        Ok(resp) => Ok(classify_direct_http_response(resp)),
                        Err(NvModStatus::Cancelled) => Err(TransportError::cancelled("fetch cancelled")),
                        Err(st) => Err(TransportError::new(format!(
                            "http transport status {}",
                            st.as_i32()
                        ))),
                    };
                    engine_clone.finish_fetch_reply(client_id, qhandle, ticket, reply_res, done);
                }),
            );
            self.finish_register_in_flight(request_id, http_req_id);
        }

        #[cfg(target_arch = "wasm32")]
        {
            let prep = {
                let mut inner = self.lock_inner();
                let Some(entry) = inner.clients.get(&client_id) else {
                    drop(inner);
                    done(Err(NvModStatus::NullHandle));
                    return;
                };
                if entry.base_url.is_empty() {
                    drop(inner);
                    done(Err(NvModStatus::InvalidArg));
                    return;
                }
                let Some((ticket, proc_id, args)) = entry.cache.begin_fetch_raw(qhandle) else {
                    let existing = entry.cache.read_raw(qhandle);
                    drop(inner);
                    match existing {
                        Some(raw) => done(Ok(to_spec_snapshot(raw))),
                        None => done(Err(NvModStatus::NotFound)),
                    }
                    return;
                };
                let Some(proc_name) = entry.proc_names.get(&proc_id).cloned() else {
                    entry.cache.cancel_fetch_ticket(ticket);
                    drop(inner);
                    done(Err(NvModStatus::NotFound));
                    return;
                };
                let url = wasm_fetch::build_rpc_url(&entry.base_url, &entry.rpc_prefix, &proc_name);
                let bearer = entry.bearer_token.clone();
                let timeout_ms = entry.timeout_ms;
                inner.in_flight.insert(
                    request_id,
                    WasmInFlight {
                        client_id,
                        ticket: Some(ticket),
                    },
                );
                (ticket, url, bearer, args, timeout_ms)
            };
            self.emit_dirty_if_any(client_id);

            let (ticket, url, bearer, args, timeout_ms) = prep;
            let engine_clone = self.clone();
            wasm_fetch::start_rpc(request_id, &url, bearer.as_deref(), &args, timeout_ms, move |res| {
                {
                    let mut inner = engine_clone.lock_inner();
                    inner.in_flight.remove(&request_id);
                }
                let reply_res: Result<RawReply, TransportError> = match res {
                    Ok(resp) => Ok(classify_wasm_http_response(resp)),
                    Err(NvModStatus::Cancelled) => Err(TransportError::cancelled("fetch cancelled")),
                    Err(st) => Err(TransportError::new(format!(
                        "http transport status {}",
                        st.as_i32()
                    ))),
                };
                engine_clone.finish_fetch_reply(client_id, qhandle, ticket, reply_res, done);
            });
        }
    }

    fn finish_fetch_reply(
        &self,
        client_id: u64,
        qhandle: crate::QueryHandle,
        ticket: crate::FetchTicket,
        reply_res: Result<RawReply, TransportError>,
        done: impl FnOnce(Result<SpecQuerySnapshot, NvModStatus>),
    ) {
        let snap = {
            let inner = self.lock_inner();
            let Some(entry) = inner.clients.get(&client_id) else {
                drop(inner);
                done(Err(NvModStatus::NullHandle));
                return;
            };
            entry.cache.complete_fetch_raw(ticket, reply_res);
            entry.cache.read_raw(qhandle).map(to_spec_snapshot)
        };
        self.emit_dirty_if_any(client_id);
        match snap {
            Some(s) => done(Ok(s)),
            None => done(Err(NvModStatus::NotFound)),
        }
    }

    pub(super) fn fetch_cancel_impl(&self, request_id: u64) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let cancel = {
                let mut inner_guard = self.lock_inner();
                let inner = &mut *inner_guard;
                let mut out = None;
                if let Some(c) = inner.in_flight.get_mut(&request_id) {
                    c.cancelled = true;
                    let cid = c.client_id;
                    let hid = c.http_req_id;
                    let http = Arc::clone(&c.http);
                    if let Some(ticket) = c.ticket.take()
                        && let Some(client) = inner.clients.get(&cid)
                    {
                        client.cache.cancel_fetch_ticket(ticket);
                    }
                    if hid.is_some() {
                        inner.in_flight.remove(&request_id);
                    }
                    out = Some((http, hid, cid));
                }
                out
            };
            if let Some((http, hid, cid)) = cancel {
                if let Some(id) = hid {
                    http.cancel(id);
                }
                self.emit_dirty_if_any(cid);
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            let cid = {
                let mut inner = self.lock_inner();
                if let Some(mut c) = inner.in_flight.remove(&request_id) {
                    if let Some(ticket) = c.ticket.take()
                        && let Some(client) = inner.clients.get(&c.client_id)
                    {
                        client.cache.cancel_fetch_ticket(ticket);
                    }
                    Some(c.client_id)
                } else {
                    None
                }
            };
            wasm_fetch::cancel_rpc(request_id);
            if let Some(cid) = cid {
                self.emit_dirty_if_any(cid);
            }
        }
    }

    pub(super) fn run_action_impl(
        &self,
        request_id: u64,
        client: QueryClientHandle,
        proc_name: &str,
        arg_bytes: &[u8],
        done: impl FnOnce(Result<Vec<u8>, NvModStatus>) + Send + 'static,
    ) {
        if proc_name.is_empty() {
            done(Err(NvModStatus::InvalidArg));
            return;
        }
        let client_id = client.raw();

        #[cfg(not(target_arch = "wasm32"))]
        {
            let (http, req) = {
                let mut inner = self.lock_inner();
                let Some(entry) = inner.clients.get(&client_id) else {
                    drop(inner);
                    done(Err(NvModStatus::NullHandle));
                    return;
                };
                if entry.rpc_cfg.base_url.is_empty() {
                    drop(inner);
                    done(Err(NvModStatus::InvalidArg));
                    return;
                }
                let http = Arc::clone(&entry.http);
                let req = build_http_rpc_request(&entry.rpc_cfg, proc_name, arg_bytes);
                inner.in_flight.insert(
                    request_id,
                    InFlightCancel {
                        http: Arc::clone(&http),
                        http_req_id: None,
                        client_id,
                        ticket: None,
                        cancelled: false,
                    },
                );
                (http, req)
            };
            let engine_clone = self.clone();
            let http_req_id = http.send(
                req,
                Box::new(move |http_res| {
                    {
                        let mut inner = engine_clone.lock_inner();
                        inner.in_flight.remove(&request_id);
                    }
                    match http_res {
                        Ok(resp) => {
                            let reply = classify_direct_http_response(resp);
                            engine_clone.finish_action_reply(client_id, reply, done);
                        }
                        Err(st) => done(Err(st)),
                    }
                }),
            );
            self.finish_register_in_flight(request_id, http_req_id);
        }

        #[cfg(target_arch = "wasm32")]
        {
            let (url, bearer, timeout_ms) = {
                let mut inner = self.lock_inner();
                let Some(entry) = inner.clients.get(&client_id) else {
                    drop(inner);
                    done(Err(NvModStatus::NullHandle));
                    return;
                };
                if entry.base_url.is_empty() {
                    drop(inner);
                    done(Err(NvModStatus::InvalidArg));
                    return;
                }
                let url = wasm_fetch::build_rpc_url(&entry.base_url, &entry.rpc_prefix, proc_name);
                let bearer = entry.bearer_token.clone();
                let timeout_ms = entry.timeout_ms;
                inner.in_flight.insert(
                    request_id,
                    WasmInFlight {
                        client_id,
                        ticket: None,
                    },
                );
                (url, bearer, timeout_ms)
            };
            let engine_clone = self.clone();
            wasm_fetch::start_rpc(request_id, &url, bearer.as_deref(), arg_bytes, timeout_ms, move |res| {
                {
                    let mut inner = engine_clone.lock_inner();
                    inner.in_flight.remove(&request_id);
                }
                match res {
                    Ok(resp) => {
                        let reply = classify_wasm_http_response(resp);
                        engine_clone.finish_action_reply(client_id, reply, done);
                    }
                    Err(st) => done(Err(st)),
                }
            });
        }
    }

    fn finish_action_reply(
        &self,
        client_id: u64,
        reply: RawReply,
        done: impl FnOnce(Result<Vec<u8>, NvModStatus>),
    ) {
        {
            let inner = self.lock_inner();
            if let Some(entry) = inner.clients.get(&client_id) {
                if reply.invalidate_all {
                    let _ = entry.cache.invalidate_all();
                } else if !reply.invalidated_tags.is_empty() {
                    let _ = entry.cache.invalidate_tags(&reply.invalidated_tags);
                }
            }
        }
        self.emit_dirty_if_any(client_id);
        match map_action_reply_status(reply.kind, reply.http_status) {
            Ok(()) => done(Ok(reply.body.to_vec())),
            Err(st) => done(Err(st)),
        }
    }

    pub(super) fn run_action_cancel_impl(&self, request_id: u64) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let cancel = {
                let mut inner = self.lock_inner();
                if let Some(c) = inner.in_flight.get_mut(&request_id) {
                    c.cancelled = true;
                    if let Some(hid) = c.http_req_id {
                        let http = Arc::clone(&c.http);
                        inner.in_flight.remove(&request_id);
                        Some((http, hid))
                    } else {
                        None
                    }
                } else {
                    None
                }
            };
            if let Some((http, hid)) = cancel {
                http.cancel(hid);
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            let mut inner = self.lock_inner();
            inner.in_flight.remove(&request_id);
            drop(inner);
            wasm_fetch::cancel_rpc(request_id);
        }
    }
}
