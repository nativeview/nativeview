//! Per-origin isolation, opaque ID/channel/tag rewriting, attachment sanitization, and local
//! `poll_events` queue serving for the `notifications` (`0x0015`) Direct-FFI module.

use std::borrow::Cow;

use nativeview_abi::NvModStatus;
use nativeview_codec::{ByteReader, ByteSink, ByteWriter, NvDecode, NvEncode, DEFAULT_MAX_BYTES};

use super::store::Capability;
use super::web_net::is_allowed_linking_url;
use super::{OriginPolicyProxy, PostReplyAction, ProxyAction};

impl OriginPolicyProxy {
    pub(crate) fn handle_notifications<'a>(&self, method_id: u32, req: &'a [u8]) -> ProxyAction<'a> {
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
            7 | 8 => {
                if let Err(st) = self.require_capability(Capability::Notifications) {
                    return ProxyAction::Deny(st);
                }
                ProxyAction::Forward {
                    req: Cow::Borrowed(req),
                    post_reply: PostReplyAction::FilterNotifications { method_id },
                }
            }
            // 16 = poll_events: serve exclusively from this origin's per-origin event queue
            // populated by `filter_event` — never drain the host's global queue.
            16 => {
                if let Err(st) = self.require_capability(Capability::Notifications) {
                    return ProxyAction::Deny(st);
                }
                if !req.is_empty() {
                    return ProxyAction::Deny(NvModStatus::Codec);
                }
                let events = self.drain_polled_notification_events();
                let mut w = ByteWriter::new();
                if w.put_u32(events.len() as u32).is_err() {
                    return ProxyAction::Deny(NvModStatus::Codec);
                }
                for ev in events {
                    w.write_raw(&ev);
                }
                ProxyAction::LocalReply {
                    status: NvModStatus::Ok,
                    payload: w.into_bytes(),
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
        let attach_count = r.read_u32().map_err(|_| NvModStatus::Codec)? as usize;
        let mut rewritten_attachments = Vec::with_capacity(attach_count);
        for _ in 0..attach_count {
            let uri = r.read_str(DEFAULT_MAX_BYTES).map_err(|_| NvModStatus::Codec)?;
            let kind = r.read_u8().map_err(|_| NvModStatus::Codec)?;
            let mime = Option::<String>::decode(&mut r).map_err(|_| NvModStatus::Codec)?;
            let clean_uri = self.sanitize_attachment_uri(uri)?;
            rewritten_attachments.push((clean_uri, kind, mime));
        }
        let data_start = r.pos();
        let data_count = r.read_u32().map_err(|_| NvModStatus::Codec)? as usize;
        for _ in 0..data_count {
            let _ = r.read_str(DEFAULT_MAX_BYTES).map_err(|_| NvModStatus::Codec)?;
            let _ = r.read_str(DEFAULT_MAX_BYTES).map_err(|_| NvModStatus::Codec)?;
        }
        let data_slice = &req[data_start..r.pos()];
        r.finish().map_err(|_| NvModStatus::Codec)?;

        let os_id = self.get_or_create_os_notification_id(guest_id);
        let os_channel = channel_id.map(|ch| self.get_or_create_os_channel_id(&ch));
        let scoped_tag = tag.map(|t| format!("nvt-{}-{t}", &self.origin_id.as_hex()[..16]));

        let mut w = ByteWriter::with_capacity(req.len() + 96);
        w.put_str(&os_id).map_err(|_| NvModStatus::Codec)?;
        w.put_str(title).map_err(|_| NvModStatus::Codec)?;
        w.put_str(body).map_err(|_| NvModStatus::Codec)?;
        subtitle.encode(&mut w).map_err(|_| NvModStatus::Codec)?;
        scoped_tag.encode(&mut w).map_err(|_| NvModStatus::Codec)?;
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
        w.put_u32(rewritten_attachments.len() as u32)
            .map_err(|_| NvModStatus::Codec)?;
        for (clean_uri, kind, mime) in rewritten_attachments {
            w.put_str(&clean_uri).map_err(|_| NvModStatus::Codec)?;
            w.put_u8(kind).map_err(|_| NvModStatus::Codec)?;
            mime.encode(&mut w).map_err(|_| NvModStatus::Codec)?;
        }
        w.write_raw(data_slice);
        Ok(w.into_bytes())
    }

    fn rewrite_notification_channel(&self, req: &[u8]) -> Result<Vec<u8>, NvModStatus> {
        let mut r = ByteReader::new(req);
        let guest_ch = r.read_str(DEFAULT_MAX_BYTES).map_err(|_| NvModStatus::Codec)?;
        let name = r.read_str(DEFAULT_MAX_BYTES).map_err(|_| NvModStatus::Codec)?;
        let description = Option::<String>::decode(&mut r).map_err(|_| NvModStatus::Codec)?;
        let urgency = r.read_u8().map_err(|_| NvModStatus::Codec)?;
        let silent = r.read_bool().map_err(|_| NvModStatus::Codec)?;
        let vibration = r.read_bool().map_err(|_| NvModStatus::Codec)?;
        let _show_badge = r.read_bool().map_err(|_| NvModStatus::Codec)?;
        let group_id = Option::<String>::decode(&mut r).map_err(|_| NvModStatus::Codec)?;
        r.finish().map_err(|_| NvModStatus::Codec)?;

        let os_ch = self.get_or_create_os_channel_id(guest_ch);
        let scoped_group = group_id.map(|g| format!("nvcg-{}-{g}", &self.origin_id.as_hex()[..16]));
        let mut w = ByteWriter::with_capacity(req.len() + 64);
        w.put_str(&os_ch).map_err(|_| NvModStatus::Codec)?;
        w.put_str(name).map_err(|_| NvModStatus::Codec)?;
        description.encode(&mut w).map_err(|_| NvModStatus::Codec)?;
        w.put_u8(urgency).map_err(|_| NvModStatus::Codec)?;
        w.put_bool(silent).map_err(|_| NvModStatus::Codec)?;
        w.put_bool(vibration).map_err(|_| NvModStatus::Codec)?;
        w.put_bool(false).map_err(|_| NvModStatus::Codec)?;
        scoped_group.encode(&mut w).map_err(|_| NvModStatus::Codec)?;
        Ok(w.into_bytes())
    }
}
