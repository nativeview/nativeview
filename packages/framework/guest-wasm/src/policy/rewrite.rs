//! Core Direct-FFI policy dispatch (`OriginPolicyProxy::evaluate_call`) plus `gpu-canvas`,
//! `storage`, `secure-store`, `linking`, and `clipboard` isolation/rewriting.

use std::borrow::Cow;
use std::collections::HashMap;

use nativeview_abi::{BatchError, NvModStatus, NV_DIRECT_METHOD_SUBMIT_BATCH};
use nativeview_codec::{ByteReader, ByteSink, ByteWriter, DEFAULT_MAX_BYTES};
use nativeview_storage::spec::{
    StorageBatchIter, StorageBatchOpRef, StorageHybrid, NV_MOD_STORAGE_METHOD_DELETE,
    NV_MOD_STORAGE_METHOD_GET, NV_MOD_STORAGE_METHOD_PUT,
};

use super::events::read_u32_head;
use super::store::Capability;
use super::web_net::is_allowed_linking_url;
use super::{
    is_allowed_lottie_method, is_allowed_svg_method, OriginPolicyProxy, PostReplyAction,
    ProxyAction, SVC_AI, SVC_APP_SCENE, SVC_ASSETS, SVC_AUDIO, SVC_BIOMETRICS, SVC_CAMERA,
    SVC_CHARTS, SVC_CLIPBOARD, SVC_DESKTOP_MENU, SVC_DOCUMENT_EXTRACT, SVC_FILESYSTEM, SVC_FONTS,
    SVC_GESTURES,
    SVC_GPU_CANVAS, SVC_GRAPH_LAYOUT, SVC_HAPTICS, SVC_HTTP, SVC_I18N, SVC_ICONS, SVC_LINKING,
    SVC_LOTTIE, SVC_MATH, SVC_MDX, SVC_MEDIA_FIT, SVC_MEDIA_PICKER, SVC_MOTION, SVC_NETWORK,
    SVC_NOTIFICATIONS, SVC_PERMISSIONS, SVC_QUERY, SVC_ROUTER, SVC_SECURE_STORE, SVC_SHARE,
    SVC_SHORTCUTS, SVC_SPLASH, SVC_STORAGE, SVC_SVG, SVC_SYNC, SVC_SYSTEM_ENV, SVC_TV, SVC_VAULT,
    SVC_VIDEO, SVC_WEBVIEW, SVC_WEB_AUTH, SVC_WIDGETS,
};

/// Wire byte length of `CpuFrameDescriptor` (`#[nv_hybrid_struct(size = 32)]`).
const CPU_FRAME_DESCRIPTOR_BYTES: usize = 32;

impl OriginPolicyProxy {
    /// Evaluates policy for `(service_id, method_id, req)` and returns whether to deny, serve
    /// locally (isolated engine / per-origin queue), or forward (optionally with rewritten bytes).
    pub fn evaluate_call<'a>(
        &self,
        service_id: u32,
        method_id: u32,
        req: &'a [u8],
    ) -> ProxyAction<'a> {
        match service_id {
            SVC_AI
            | SVC_CHARTS
            | SVC_GESTURES
            | SVC_GRAPH_LAYOUT
            | SVC_HAPTICS
            | SVC_I18N
            | SVC_ICONS
            | SVC_MATH
            | SVC_MDX
            | SVC_MEDIA_FIT
            | SVC_MOTION
            | SVC_QUERY
            | SVC_ROUTER
            | SVC_SHORTCUTS
            | SVC_SPLASH
            | SVC_SYNC
            | SVC_SYSTEM_ENV
            | SVC_TV => ProxyAction::Forward {
                req: Cow::Borrowed(req),
                post_reply: PostReplyAction::None,
            },
            SVC_DOCUMENT_EXTRACT => self.handle_document_extract(method_id, req),
            SVC_NETWORK => self.handle_network(method_id, req),
            SVC_LOTTIE => self.handle_lottie(method_id, req),
            SVC_SVG => self.handle_svg(method_id, req),
            SVC_GPU_CANVAS => self.handle_gpu_canvas(method_id, req),
            SVC_FILESYSTEM => ProxyAction::Deny(NvModStatus::Unsupported),
            super::SVC_WEBSOCKET
            | super::SVC_UPDATER
            | SVC_ASSETS
            | SVC_AUDIO
            | SVC_BIOMETRICS
            | SVC_DESKTOP_MENU
            | SVC_FONTS
            | SVC_PERMISSIONS
            | SVC_VAULT
            | SVC_WIDGETS => ProxyAction::Deny(NvModStatus::PermissionDenied),
            SVC_STORAGE => self.handle_storage(method_id, req),
            SVC_SECURE_STORE => self.handle_secure_store(method_id, req),
            SVC_LINKING => self.handle_linking(method_id, req),
            SVC_CLIPBOARD => self.handle_clipboard(method_id, req),
            SVC_NOTIFICATIONS => self.handle_notifications(method_id, req),
            SVC_CAMERA => self.handle_camera(method_id, req),
            SVC_APP_SCENE => match self.admit_app_scene(method_id, req) {
                Ok(()) => ProxyAction::Forward {
                    req: Cow::Borrowed(req),
                    post_reply: PostReplyAction::None,
                },
                Err(status) => ProxyAction::Deny(status),
            },
            SVC_WEBVIEW => self.handle_webview(method_id, req),
            SVC_VIDEO => self.handle_video(method_id, req),
            SVC_SHARE => self.handle_share(method_id, req),
            SVC_WEB_AUTH => self.handle_web_auth(method_id, req),
            SVC_MEDIA_PICKER => self.handle_media_picker(method_id, req),
            SVC_HTTP => self.handle_http(method_id, req),
            // Deny-by-default for any unknown service_id.
            _ => ProxyAction::Deny(NvModStatus::PermissionDenied),
        }
    }

    fn handle_document_extract<'a>(&self, method_id: u32, req: &'a [u8]) -> ProxyAction<'a> {
        use nativeview_document_extract::spec::{
            NV_MOD_DOCUMENT_EXTRACT_METHOD_DETECT_KIND,
            NV_MOD_DOCUMENT_EXTRACT_METHOD_DETECT_MIME,
            NV_MOD_DOCUMENT_EXTRACT_METHOD_EXTRACT_BYTES,
            NV_MOD_DOCUMENT_EXTRACT_METHOD_EXTRACT_BYTES_ASYNC,
            NV_MOD_DOCUMENT_EXTRACT_METHOD_EXTRACT_FILE_ASYNC,
        };
        match method_id {
            NV_MOD_DOCUMENT_EXTRACT_METHOD_DETECT_KIND
            | NV_MOD_DOCUMENT_EXTRACT_METHOD_DETECT_MIME
            | NV_MOD_DOCUMENT_EXTRACT_METHOD_EXTRACT_BYTES
            | NV_MOD_DOCUMENT_EXTRACT_METHOD_EXTRACT_BYTES_ASYNC => ProxyAction::Forward {
                req: Cow::Borrowed(req),
                post_reply: PostReplyAction::None,
            },
            // Host filesystem extraction is forbidden for untrusted WASM guests.
            NV_MOD_DOCUMENT_EXTRACT_METHOD_EXTRACT_FILE_ASYNC => {
                ProxyAction::Deny(NvModStatus::PermissionDenied)
            }
            _ => ProxyAction::Deny(NvModStatus::InvalidArg),
        }
    }

    fn handle_network<'a>(&self, method_id: u32, req: &'a [u8]) -> ProxyAction<'a> {
        if method_id != nativeview_network::NV_MOD_NETWORK_METHOD_STATUS {
            return ProxyAction::Deny(NvModStatus::PermissionDenied);
        }
        if !req.is_empty() {
            return ProxyAction::Deny(NvModStatus::Codec);
        }
        ProxyAction::Forward {
            req: Cow::Borrowed(req),
            post_reply: PostReplyAction::None,
        }
    }

    fn handle_lottie<'a>(&self, method_id: u32, req: &'a [u8]) -> ProxyAction<'a> {
        if is_allowed_lottie_method(method_id) {
            ProxyAction::Forward {
                req: Cow::Borrowed(req),
                post_reply: PostReplyAction::None,
            }
        } else {
            ProxyAction::Deny(NvModStatus::PermissionDenied)
        }
    }

    fn handle_svg<'a>(&self, method_id: u32, req: &'a [u8]) -> ProxyAction<'a> {
        if is_allowed_svg_method(method_id) {
            ProxyAction::Forward {
                req: Cow::Borrowed(req),
                post_reply: PostReplyAction::None,
            }
        } else {
            ProxyAction::Deny(NvModStatus::PermissionDenied)
        }
    }

    fn handle_gpu_canvas<'a>(&self, method_id: u32, req: &'a [u8]) -> ProxyAction<'a> {
        match method_id {
            // 1 = capabilities()
            1 => ProxyAction::Forward {
                req: Cow::Borrowed(req),
                post_reply: PostReplyAction::None,
            },
            // 2 = publish_gpu_frame: raw OS GPU handles (IOSurface/DMA-BUF/D3D11/AHB) are strictly
            // forbidden for untrusted WASM guests.
            2 => ProxyAction::Deny(NvModStatus::PermissionDenied),
            // 3 = publish_cpu_frame(frame: CpuFrameDescriptor, pixels: Vec<u8>)
            3 => {
                if req.len() < CPU_FRAME_DESCRIPTOR_BYTES {
                    return ProxyAction::Deny(NvModStatus::Codec);
                }
                let Some(sid) = read_u32_head(req) else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                if !self.owns_surface_id(sid) {
                    return ProxyAction::Deny(NvModStatus::PermissionDenied);
                }
                ProxyAction::Forward {
                    req: Cow::Borrowed(req),
                    post_reply: PostReplyAction::None,
                }
            }
            // 4 = remove_surface(surface_id: u32)
            4 => {
                let mut r = ByteReader::new(req);
                let Ok(sid) = r.read_u32() else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                if r.finish().is_err() {
                    return ProxyAction::Deny(NvModStatus::Codec);
                }
                if !self.owns_surface_id(sid) {
                    return ProxyAction::Deny(NvModStatus::PermissionDenied);
                }
                ProxyAction::Forward {
                    req: Cow::Borrowed(req),
                    post_reply: PostReplyAction::None,
                }
            }
            _ => ProxyAction::Deny(NvModStatus::InvalidArg),
        }
    }

    fn handle_storage<'a>(&self, method_id: u32, req: &'a [u8]) -> ProxyAction<'a> {
        let mut engine = self.storage_engine.lock().unwrap_or_else(|e| e.into_inner());
        let mut quota = self
            .storage_bytes_used
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let max_bytes = self.storage_quota_bytes;

        match method_id {
            NV_MOD_STORAGE_METHOD_GET => {
                let mut r = ByteReader::new(req);
                let Ok(ns) = r.read_str(DEFAULT_MAX_BYTES) else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                let Ok(key) = r.read_bytes(DEFAULT_MAX_BYTES) else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                if r.finish().is_err() {
                    return ProxyAction::Deny(NvModStatus::Codec);
                }
                match engine.get(ns, key) {
                    Ok(opt) => {
                        let mut w = ByteWriter::new();
                        let enc = match opt {
                            Some(ref v) => w.put_bool(true).and_then(|()| w.put_bytes(v)),
                            None => w.put_bool(false),
                        };
                        match enc {
                            Ok(()) => ProxyAction::LocalReply {
                                status: NvModStatus::Ok,
                                payload: w.into_bytes(),
                            },
                            Err(_) => ProxyAction::Deny(NvModStatus::Codec),
                        }
                    }
                    Err(st) => ProxyAction::Deny(st),
                }
            }
            NV_MOD_STORAGE_METHOD_PUT => {
                let mut r = ByteReader::new(req);
                let Ok(ns) = r.read_str(DEFAULT_MAX_BYTES) else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                let Ok(key) = r.read_bytes(DEFAULT_MAX_BYTES) else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                let Ok(val) = r.read_bytes(DEFAULT_MAX_BYTES) else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                if r.finish().is_err() {
                    return ProxyAction::Deny(NvModStatus::Codec);
                }
                let prev_len = engine
                    .get(ns, key)
                    .ok()
                    .flatten()
                    .map_or(0, |v| key.len() + v.len());
                let new_entry = key.len().saturating_add(val.len());
                let projected = quota.saturating_sub(prev_len).saturating_add(new_entry);
                if projected > max_bytes {
                    return ProxyAction::Deny(NvModStatus::IoError);
                }
                match engine.put(ns, key, val) {
                    Ok(()) => {
                        *quota = projected;
                        ProxyAction::LocalReply {
                            status: NvModStatus::Ok,
                            payload: Vec::new(),
                        }
                    }
                    Err(st) => ProxyAction::Deny(st),
                }
            }
            NV_MOD_STORAGE_METHOD_DELETE => {
                let mut r = ByteReader::new(req);
                let Ok(ns) = r.read_str(DEFAULT_MAX_BYTES) else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                let Ok(key) = r.read_bytes(DEFAULT_MAX_BYTES) else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                if r.finish().is_err() {
                    return ProxyAction::Deny(NvModStatus::Codec);
                }
                let prev_len = engine
                    .get(ns, key)
                    .ok()
                    .flatten()
                    .map_or(0, |v| key.len() + v.len());
                match engine.delete(ns, key) {
                    Ok(existed) => {
                        if existed {
                            *quota = quota.saturating_sub(prev_len);
                        }
                        let mut w = ByteWriter::with_capacity(1);
                        let _ = w.put_bool(existed);
                        ProxyAction::LocalReply {
                            status: NvModStatus::Ok,
                            payload: w.into_bytes(),
                        }
                    }
                    Err(st) => ProxyAction::Deny(st),
                }
            }
            NV_DIRECT_METHOD_SUBMIT_BATCH => {
                let Ok(mut iter) = StorageBatchIter::parse(req) else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                let mut projected = *quota;
                let mut staged: HashMap<(&str, &[u8]), usize> = HashMap::new();
                for item in &mut iter {
                    match item {
                        Ok((_, StorageBatchOpRef::Put { namespace, key, value })) => {
                            let prev = match staged.get(&(namespace, key)) {
                                Some(&sz) => sz,
                                None => engine
                                    .get(namespace, key)
                                    .ok()
                                    .flatten()
                                    .map_or(0, |v| key.len().saturating_add(v.len())),
                            };
                            let new_sz = key.len().saturating_add(value.len());
                            projected = projected.saturating_sub(prev).saturating_add(new_sz);
                            if projected > max_bytes {
                                return ProxyAction::Deny(NvModStatus::IoError);
                            }
                            staged.insert((namespace, key), new_sz);
                        }
                        Ok((_, StorageBatchOpRef::Delete { namespace, key })) => {
                            let prev = match staged.get(&(namespace, key)) {
                                Some(&sz) => sz,
                                None => engine
                                    .get(namespace, key)
                                    .ok()
                                    .flatten()
                                    .map_or(0, |v| key.len().saturating_add(v.len())),
                            };
                            projected = projected.saturating_sub(prev);
                            staged.insert((namespace, key), 0);
                        }
                        Ok((_, StorageBatchOpRef::Get { .. })) => {}
                        Err((_, st)) => return ProxyAction::Deny(st),
                    }
                }
                let mut reply = Vec::new();
                match engine.execute_batch(req, &mut |bytes| {
                    reply.extend_from_slice(bytes);
                }) {
                    Ok(()) => {
                        *quota = projected;
                        ProxyAction::LocalReply {
                            status: NvModStatus::Ok,
                            payload: reply,
                        }
                    }
                    Err(BatchError::Protocol { status, .. }) => ProxyAction::Deny(status),
                    Err(BatchError::Op { error, .. }) => ProxyAction::Deny(error),
                    Err(BatchError::WrongBatch) => ProxyAction::Deny(NvModStatus::InvalidArg),
                }
            }
            _ => ProxyAction::Deny(NvModStatus::InvalidArg),
        }
    }

    fn handle_secure_store<'a>(&self, method_id: u32, req: &'a [u8]) -> ProxyAction<'a> {
        let mut r = ByteReader::new(req);
        let Ok(service) = r.read_str(DEFAULT_MAX_BYTES) else {
            return ProxyAction::Deny(NvModStatus::Codec);
        };
        let Ok(account) = r.read_str(DEFAULT_MAX_BYTES) else {
            return ProxyAction::Deny(NvModStatus::Codec);
        };
        let prefixed_service = format!("nv-guest:{}:{service}", self.origin_id.as_hex());
        let mut w = ByteWriter::new();
        if w.put_str(&prefixed_service).is_err() || w.put_str(account).is_err() {
            return ProxyAction::Deny(NvModStatus::Codec);
        }
        match method_id {
            1 => {
                if r.finish().is_err() {
                    return ProxyAction::Deny(NvModStatus::Codec);
                }
                ProxyAction::Forward {
                    req: Cow::Owned(w.into_bytes()),
                    post_reply: PostReplyAction::None,
                }
            }
            2 => {
                let Ok(secret) = r.read_bytes(DEFAULT_MAX_BYTES) else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                if r.finish().is_err() || w.put_bytes(secret).is_err() {
                    return ProxyAction::Deny(NvModStatus::Codec);
                }
                self.permissions
                    .record_secure_key(&self.origin_id, &prefixed_service, account);
                ProxyAction::Forward {
                    req: Cow::Owned(w.into_bytes()),
                    post_reply: PostReplyAction::None,
                }
            }
            3 => {
                if r.finish().is_err() {
                    return ProxyAction::Deny(NvModStatus::Codec);
                }
                self.permissions
                    .forget_secure_key(&self.origin_id, &prefixed_service, account);
                ProxyAction::Forward {
                    req: Cow::Owned(w.into_bytes()),
                    post_reply: PostReplyAction::None,
                }
            }
            _ => ProxyAction::Deny(NvModStatus::InvalidArg),
        }
    }

    fn handle_linking<'a>(&self, method_id: u32, req: &'a [u8]) -> ProxyAction<'a> {
        match method_id {
            1 | 2 => {
                let mut r = ByteReader::new(req);
                let Ok(url) = r.read_str(DEFAULT_MAX_BYTES) else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                if r.finish().is_err() {
                    return ProxyAction::Deny(NvModStatus::Codec);
                }
                if !is_allowed_linking_url(url) {
                    return ProxyAction::Deny(NvModStatus::PermissionDenied);
                }
                ProxyAction::Forward {
                    req: Cow::Borrowed(req),
                    post_reply: PostReplyAction::None,
                }
            }
            3 => {
                let next = self
                    .pending_urls
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .pop_front();
                let mut w = ByteWriter::new();
                let res = match next {
                    Some(u) => w.put_bool(true).and_then(|()| w.put_str(&u)),
                    None => w.put_bool(false),
                };
                match res {
                    Ok(()) => ProxyAction::LocalReply {
                        status: NvModStatus::Ok,
                        payload: w.into_bytes(),
                    },
                    Err(_) => ProxyAction::Deny(NvModStatus::Codec),
                }
            }
            _ => ProxyAction::Deny(NvModStatus::InvalidArg),
        }
    }

    fn handle_clipboard<'a>(&self, method_id: u32, req: &'a [u8]) -> ProxyAction<'a> {
        match method_id {
            16..=19 => ProxyAction::Deny(NvModStatus::PermissionDenied),
            1 | 5 | 7 | 10 | 12 | 14 => {
                if let Err(st) = self
                    .require_gesture()
                    .and_then(|()| self.require_capability(Capability::ClipboardRead))
                {
                    return ProxyAction::Deny(st);
                }
                ProxyAction::Forward {
                    req: Cow::Borrowed(req),
                    post_reply: PostReplyAction::None,
                }
            }
            2 | 4 | 6 | 8 | 11 | 13 | 15 => {
                if let Err(st) = self.require_gesture() {
                    return ProxyAction::Deny(st);
                }
                ProxyAction::Forward {
                    req: Cow::Borrowed(req),
                    post_reply: PostReplyAction::None,
                }
            }
            3 | 9 => ProxyAction::Forward {
                req: Cow::Borrowed(req),
                post_reply: PostReplyAction::None,
            },
            _ => ProxyAction::Deny(NvModStatus::InvalidArg),
        }
    }
}
