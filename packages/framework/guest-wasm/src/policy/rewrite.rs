//! Core Direct-FFI policy dispatch (`OriginPolicyProxy::evaluate_call`) plus `storage`,
//! `secure-store`, `linking`, `clipboard`, and `notifications` isolation/rewriting.

use std::borrow::Cow;

use nativeview_abi::{BatchError, NvModStatus, NV_DIRECT_METHOD_SUBMIT_BATCH};
use nativeview_codec::{ByteReader, ByteSink, ByteWriter, NvDecode, NvEncode, DEFAULT_MAX_BYTES};
use nativeview_storage::spec::{
    StorageBatchIter, StorageBatchOpRef, StorageHybrid, NV_MOD_STORAGE_METHOD_DELETE,
    NV_MOD_STORAGE_METHOD_GET, NV_MOD_STORAGE_METHOD_PUT,
};

use super::store::Capability;
use super::web_net::is_allowed_linking_url;
use super::{
    OriginPolicyProxy, PostReplyAction, ProxyAction, SVC_APP_SCENE, SVC_CAMERA, SVC_CLIPBOARD,
    SVC_DESKTOP_MENU, SVC_FILESYSTEM, SVC_GPU_CANVAS, SVC_HAPTICS, SVC_HTTP, SVC_LINKING,
    SVC_MEDIA_PICKER, SVC_NOTIFICATIONS, SVC_SECURE_STORE, SVC_SHARE, SVC_SPLASH, SVC_STORAGE,
    SVC_SYSTEM_ENV, SVC_VIDEO, SVC_WEBVIEW, SVC_WEB_AUTH, SVC_WIDGETS,
};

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
            SVC_HAPTICS | SVC_SPLASH | SVC_GPU_CANVAS | SVC_SYSTEM_ENV => ProxyAction::Forward {
                req: Cow::Borrowed(req),
                post_reply: PostReplyAction::None,
            },
            SVC_FILESYSTEM => ProxyAction::Deny(NvModStatus::Unsupported),
            SVC_DESKTOP_MENU | SVC_WIDGETS => ProxyAction::Deny(NvModStatus::PermissionDenied),
            SVC_STORAGE => self.handle_storage(method_id, req),
            SVC_SECURE_STORE => self.handle_secure_store(method_id, req),
            SVC_LINKING => self.handle_linking(method_id, req),
            SVC_CLIPBOARD => self.handle_clipboard(method_id, req),
            SVC_NOTIFICATIONS => self.handle_notifications(method_id, req),
            SVC_CAMERA => self.handle_camera(method_id, req),
            SVC_APP_SCENE => self.handle_app_scene(method_id, req),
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
                let mut delta_add = 0usize;
                for item in &mut iter {
                    match item {
                        Ok((_, StorageBatchOpRef::Put { key, value, .. })) => {
                            delta_add = delta_add
                                .saturating_add(key.len())
                                .saturating_add(value.len());
                            if quota.saturating_add(delta_add) > max_bytes {
                                return ProxyAction::Deny(NvModStatus::IoError);
                            }
                        }
                        Ok(_) => {}
                        Err((_, st)) => return ProxyAction::Deny(st),
                    }
                }
                let mut reply = Vec::new();
                match engine.execute_batch(req, &mut |bytes| {
                    reply.extend_from_slice(bytes);
                }) {
                    Ok(()) => {
                        *quota = quota.saturating_add(delta_add);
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

    fn handle_notifications<'a>(&self, method_id: u32, req: &'a [u8]) -> ProxyAction<'a> {
        match method_id {
            11..=15 | 17 => ProxyAction::Deny(NvModStatus::PermissionDenied),
            1 | 2 => ProxyAction::Forward {
                req: Cow::Borrowed(req),
                post_reply: PostReplyAction::None,
            },
            3 => {
                if let Err(st) = self.require_capability(Capability::Notifications) {
                    return ProxyAction::Deny(st);
                }
                ProxyAction::Forward {
                    req: Cow::Borrowed(req),
                    post_reply: PostReplyAction::None,
                }
            }
            4 => {
                if let Err(st) = self.require_capability(Capability::Notifications) {
                    return ProxyAction::Deny(st);
                }
                match self.rewrite_notification_schedule(req) {
                    Ok(rewritten) => ProxyAction::Forward {
                        req: Cow::Owned(rewritten),
                        post_reply: PostReplyAction::None,
                    },
                    Err(st) => ProxyAction::Deny(st),
                }
            }
            5 => {
                if let Err(st) = self.require_capability(Capability::Notifications) {
                    return ProxyAction::Deny(st);
                }
                let mut r = ByteReader::new(req);
                let Ok(guest_id) = r.read_str(DEFAULT_MAX_BYTES) else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                if r.finish().is_err() {
                    return ProxyAction::Deny(NvModStatus::Codec);
                }
                let Some(os_id) = self.lookup_os_notification_id(guest_id) else {
                    return ProxyAction::LocalReply {
                        status: NvModStatus::Ok,
                        payload: Vec::new(),
                    };
                };
                let mut w = ByteWriter::new();
                if w.put_str(&os_id).is_err() {
                    return ProxyAction::Deny(NvModStatus::Codec);
                }
                ProxyAction::Forward {
                    req: Cow::Owned(w.into_bytes()),
                    post_reply: PostReplyAction::None,
                }
            }
            6 => {
                if let Err(st) = self.require_capability(Capability::Notifications) {
                    return ProxyAction::Deny(st);
                }
                ProxyAction::CancelNotifications {
                    os_ids: self.take_all_os_notification_ids(),
                }
            }
            7 | 8 | 16 => {
                if let Err(st) = self.require_capability(Capability::Notifications) {
                    return ProxyAction::Deny(st);
                }
                ProxyAction::Forward {
                    req: Cow::Borrowed(req),
                    post_reply: PostReplyAction::FilterNotifications { method_id },
                }
            }
            9 => {
                if let Err(st) = self.require_capability(Capability::Notifications) {
                    return ProxyAction::Deny(st);
                }
                match self.rewrite_notification_channel(req) {
                    Ok(rewritten) => ProxyAction::Forward {
                        req: Cow::Owned(rewritten),
                        post_reply: PostReplyAction::None,
                    },
                    Err(st) => ProxyAction::Deny(st),
                }
            }
            10 => {
                if let Err(st) = self.require_capability(Capability::Notifications) {
                    return ProxyAction::Deny(st);
                }
                let mut r = ByteReader::new(req);
                let Ok(guest_ch) = r.read_str(DEFAULT_MAX_BYTES) else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                if r.finish().is_err() {
                    return ProxyAction::Deny(NvModStatus::Codec);
                }
                let Some(os_ch) = self.lookup_os_channel_id(guest_ch) else {
                    return ProxyAction::LocalReply {
                        status: NvModStatus::Ok,
                        payload: Vec::new(),
                    };
                };
                let mut w = ByteWriter::new();
                if w.put_str(&os_ch).is_err() {
                    return ProxyAction::Deny(NvModStatus::Codec);
                }
                ProxyAction::Forward {
                    req: Cow::Owned(w.into_bytes()),
                    post_reply: PostReplyAction::None,
                }
            }
            _ => ProxyAction::Deny(NvModStatus::InvalidArg),
        }
    }

    fn rewrite_notification_schedule(&self, req: &[u8]) -> Result<Vec<u8>, NvModStatus> {
        let mut r = ByteReader::new(req);
        let guest_id = r.read_str(DEFAULT_MAX_BYTES).map_err(|_| NvModStatus::Codec)?;
        let title = r.read_str(DEFAULT_MAX_BYTES).map_err(|_| NvModStatus::Codec)?;
        let body = r.read_str(DEFAULT_MAX_BYTES).map_err(|_| NvModStatus::Codec)?;
        let subtitle = Option::<String>::decode(&mut r).map_err(|_| NvModStatus::Codec)?;
        let tag = Option::<String>::decode(&mut r).map_err(|_| NvModStatus::Codec)?;
        let channel_id = Option::<String>::decode(&mut r).map_err(|_| NvModStatus::Codec)?;
        let urgency = r.read_u8().map_err(|_| NvModStatus::Codec)?;
        let silent = r.read_bool().map_err(|_| NvModStatus::Codec)?;
        let _badge = Option::<u32>::decode(&mut r).map_err(|_| NvModStatus::Codec)?;
        let url = Option::<String>::decode(&mut r).map_err(|_| NvModStatus::Codec)?;
        if let Some(ref u) = url
            && !is_allowed_linking_url(u)
        {
            return Err(NvModStatus::PermissionDenied);
        }
        let has_trigger = r.read_bool().map_err(|_| NvModStatus::Codec)?;
        let trigger_raw = if has_trigger {
            let start = r.pos();
            let _ = r.read_u8().map_err(|_| NvModStatus::Codec)?;
            let _ = r.read_i64().map_err(|_| NvModStatus::Codec)?;
            let _ = r.read_u8().map_err(|_| NvModStatus::Codec)?;
            let _ = r.read_u8().map_err(|_| NvModStatus::Codec)?;
            let _ = r.read_u8().map_err(|_| NvModStatus::Codec)?;
            let _ = r.read_bool().map_err(|_| NvModStatus::Codec)?;
            let _ = r.read_bool().map_err(|_| NvModStatus::Codec)?;
            Some(&req[start..r.pos()])
        } else {
            None
        };
        let actions_start = r.pos();
        let action_count = r.read_u32().map_err(|_| NvModStatus::Codec)? as usize;
        for _ in 0..action_count {
            let _ = r.read_str(DEFAULT_MAX_BYTES).map_err(|_| NvModStatus::Codec)?;
            let _ = r.read_str(DEFAULT_MAX_BYTES).map_err(|_| NvModStatus::Codec)?;
            let _ = r.read_u8().map_err(|_| NvModStatus::Codec)?;
            let _ = r.read_bool().map_err(|_| NvModStatus::Codec)?;
            let _ = r.read_bool().map_err(|_| NvModStatus::Codec)?;
            let _ = Option::<String>::decode(&mut r).map_err(|_| NvModStatus::Codec)?;
            let _ = Option::<String>::decode(&mut r).map_err(|_| NvModStatus::Codec)?;
        }
        let actions_slice = &req[actions_start..r.pos()];
        let attach_start = r.pos();
        let attach_count = r.read_u32().map_err(|_| NvModStatus::Codec)? as usize;
        for _ in 0..attach_count {
            let uri = r.read_str(DEFAULT_MAX_BYTES).map_err(|_| NvModStatus::Codec)?;
            let _ = r.read_u8().map_err(|_| NvModStatus::Codec)?;
            let _ = Option::<String>::decode(&mut r).map_err(|_| NvModStatus::Codec)?;
            if !self.is_allowed_attachment_uri(uri) {
                return Err(NvModStatus::PermissionDenied);
            }
        }
        let attach_slice = &req[attach_start..r.pos()];
        let data_slice = &req[r.pos()..];

        let os_id = self.get_or_create_os_notification_id(guest_id);
        let os_channel = channel_id.map(|ch| self.get_or_create_os_channel_id(&ch));

        let mut w = ByteWriter::with_capacity(req.len() + 64);
        w.put_str(&os_id).map_err(|_| NvModStatus::Codec)?;
        w.put_str(title).map_err(|_| NvModStatus::Codec)?;
        w.put_str(body).map_err(|_| NvModStatus::Codec)?;
        subtitle.encode(&mut w).map_err(|_| NvModStatus::Codec)?;
        tag.encode(&mut w).map_err(|_| NvModStatus::Codec)?;
        os_channel.encode(&mut w).map_err(|_| NvModStatus::Codec)?;
        w.put_u8(urgency).map_err(|_| NvModStatus::Codec)?;
        w.put_bool(silent).map_err(|_| NvModStatus::Codec)?;
        Option::<u32>::None.encode(&mut w).map_err(|_| NvModStatus::Codec)?;
        url.encode(&mut w).map_err(|_| NvModStatus::Codec)?;
        w.put_bool(has_trigger).map_err(|_| NvModStatus::Codec)?;
        if let Some(tr) = trigger_raw {
            w.write_raw(tr);
        }
        w.write_raw(actions_slice);
        w.write_raw(attach_slice);
        w.write_raw(data_slice);
        Ok(w.into_bytes())
    }

    fn rewrite_notification_channel(&self, req: &[u8]) -> Result<Vec<u8>, NvModStatus> {
        let mut r = ByteReader::new(req);
        let guest_ch = r.read_str(DEFAULT_MAX_BYTES).map_err(|_| NvModStatus::Codec)?;
        let rest = &req[r.pos()..];
        let os_ch = self.get_or_create_os_channel_id(guest_ch);
        let mut w = ByteWriter::with_capacity(req.len() + 32);
        w.put_str(&os_ch).map_err(|_| NvModStatus::Codec)?;
        w.write_raw(rest);
        Ok(w.into_bytes())
    }
}
