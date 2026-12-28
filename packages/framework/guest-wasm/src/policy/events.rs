//! Inbound `DirectEventHub` isolation filter (`OriginPolicyProxy::filter_event`) and
//! post-reply session/notification filtering (`OriginPolicyProxy::apply_post_reply`).

use std::borrow::Cow;

use nativeview_abi::{HostServiceId, NvModStatus, NV_DIRECT_EVENT_FLAG_RETAINED};
use nativeview_codec::{ByteReader, ByteSink, ByteWriter, NvDecode, NvEncode, DEFAULT_MAX_BYTES};
use nativeview_http::{
    NV_MOD_HTTP_EVENT_RESPONSE_HEAD, NV_MOD_HTTP_EVENT_STREAM_CHUNK,
    NV_MOD_HTTP_EVENT_STREAM_CLOSED,
};

use super::store::{Capability, PermissionDecision};
use super::{
    OriginPolicyProxy, PostReplyAction, ProxyAction, SVC_APP_SCENE, SVC_CAMERA, SVC_DESKTOP_MENU, SVC_HTTP,
    SVC_LINKING, SVC_MEDIA_PICKER, SVC_NETWORK, SVC_NOTIFICATIONS, SVC_PERMISSIONS, SVC_SYSTEM_ENV,
    SVC_VIDEO, SVC_WEBVIEW, SVC_WIDGETS,
};

/// Encoded empty `Vec<T>` (`u32` count = 0) returned fail-closed on notification filter errors.
const EMPTY_VEC_WIRE: [u8; 4] = [0, 0, 0, 0];

/// `NotificationEventKind::Dismissed` discriminant (`2`).
const NOTIFICATION_EVENT_DISMISSED: u8 = 2;

impl OriginPolicyProxy {
    /// Undoes what [`Self::evaluate_call`] prepared for a forwarded call that failed, was
    /// cancelled, or never started.
    pub fn abandon_call(&self, action: &PostReplyAction) {
        if let PostReplyAction::Route(route) = action {
            self.sessions.finish(route, false, &[]);
        }
        if matches!(action, PostReplyAction::RecordHttpStream) {
            self.http_streams.abandon();
        }
    }

    /// Hands over events that arrived before the reply telling the guest their stream id. Call it
    /// with the reply given to [`Self::apply_post_reply`], once the guest can read that reply.
    pub fn release_early_events(
        &self,
        action: &PostReplyAction,
        status: i32,
        payload: &[u8],
        mut deliver: impl FnMut(HostServiceId, u32, u32, Vec<u8>),
    ) {
        if matches!(action, PostReplyAction::RecordHttpStream)
            && status == NvModStatus::Ok.as_i32()
            && let Some(sid) = read_u64_head(payload)
        {
            self.http_streams.release(sid, |e| {
                deliver(HostServiceId(SVC_HTTP), e.event_id, e.flags, e.payload);
            });
        }
    }

    /// Applies [`PostReplyAction`] to a successful forwarded reply payload.
    pub fn apply_post_reply<'a>(
        &self,
        action: &PostReplyAction,
        status: i32,
        payload: &'a [u8],
    ) -> Cow<'a, [u8]> {
        if status != NvModStatus::Ok.as_i32() {
            if status == NvModStatus::NotFound.as_i32()
                && let PostReplyAction::CloseSession { service, sid } = action
            {
                self.close_session(*service, *sid);
            }
            self.abandon_call(action);
            return Cow::Borrowed(payload);
        }
        match action {
            PostReplyAction::None => Cow::Borrowed(payload),
            PostReplyAction::RecordCameraSession => {
                if let Some(sid) = read_u32_head(payload) {
                    self.record_camera_session(sid);
                }
                Cow::Borrowed(payload)
            }
            PostReplyAction::Route(route) => {
                self.sessions.finish(route, true, payload);
                Cow::Borrowed(payload)
            }
            PostReplyAction::CloseSession { service, sid } => {
                self.close_session(*service, *sid);
                Cow::Borrowed(payload)
            }
            PostReplyAction::RecordMediaPicker => {
                if let Some(pid) = read_u32_head(payload) {
                    self.record_media_picker(pid);
                }
                Cow::Borrowed(payload)
            }
            PostReplyAction::RecordHttpStream => {
                self.http_streams.claim(read_u64_head(payload).unwrap_or(0));
                Cow::Borrowed(payload)
            }
            PostReplyAction::FilterNotifications { method_id } => {
                self.filter_notification_reply(*method_id, payload)
            }
        }
    }

    /// Forwards `close_session(sid)` of an owned session. The guest keeps owning it until the
    /// host replies, so a close the host rejected cannot orphan a running session or its route.
    pub(crate) fn close_call<'a>(
        &self,
        service: u32,
        req: &'a [u8],
        owns: impl FnOnce(u32) -> bool,
    ) -> ProxyAction<'a> {
        let Ok(sid) = <[u8; 4]>::try_from(req).map(u32::from_le_bytes) else {
            return ProxyAction::Deny(NvModStatus::Codec);
        };
        if !owns(sid) {
            return ProxyAction::Deny(NvModStatus::PermissionDenied);
        }
        ProxyAction::Forward {
            req: Cow::Borrowed(req),
            post_reply: PostReplyAction::CloseSession { service, sid },
        }
    }

    fn close_session(&self, service: u32, sid: u32) {
        if service == SVC_CAMERA {
            self.remove_camera_session(sid);
        } else if service == SVC_MEDIA_PICKER {
            self.remove_media_picker(sid);
        } else {
            self.sessions.close(service, sid);
        }
    }

    fn filter_notification_reply<'a>(&self, method_id: u32, payload: &'a [u8]) -> Cow<'a, [u8]> {
        let fail_closed = || Cow::Owned(EMPTY_VEC_WIRE.to_vec());
        match method_id {
            // 8 = list_delivered -> Vec<String>
            8 => {
                let Ok(os_ids) = Vec::<String>::decode_exact(payload) else {
                    return fail_closed();
                };
                let filtered: Vec<String> = os_ids
                    .into_iter()
                    .filter_map(|os| self.lookup_guest_notification_id(&os))
                    .collect();
                match filtered.encode_to_vec() {
                    Ok(bytes) => Cow::Owned(bytes),
                    Err(_) => fail_closed(),
                }
            }
            // 7 = list_pending -> Vec<PendingNotificationInfo>
            7 => {
                let mut r = ByteReader::new(payload);
                let Ok(count) = r.read_u32() else {
                    return fail_closed();
                };
                let mut kept = Vec::new();
                for _ in 0..count {
                    let Ok(os_id) = r.read_str(DEFAULT_MAX_BYTES) else {
                        return fail_closed();
                    };
                    let Ok(title) = r.read_str(DEFAULT_MAX_BYTES) else {
                        return fail_closed();
                    };
                    let Ok(ch) = Option::<String>::decode(&mut r) else {
                        return fail_closed();
                    };
                    let Ok(fire) = Option::<i64>::decode(&mut r) else {
                        return fail_closed();
                    };
                    let Ok(repeats) = r.read_bool() else {
                        return fail_closed();
                    };
                    if let Some(guest_id) = self.lookup_guest_notification_id(os_id) {
                        let guest_ch = ch.and_then(|c| self.lookup_guest_channel_id(&c));
                        kept.push((guest_id, title.to_owned(), guest_ch, fire, repeats));
                    }
                }
                if r.finish().is_err() {
                    return fail_closed();
                }
                let mut w = ByteWriter::new();
                if w.put_u32(kept.len() as u32).is_err() {
                    return fail_closed();
                }
                for (id, title, ch, fire, repeats) in kept {
                    if w.put_str(&id).is_err()
                        || w.put_str(&title).is_err()
                        || ch.encode(&mut w).is_err()
                        || fire.encode(&mut w).is_err()
                        || w.put_bool(repeats).is_err()
                    {
                        return fail_closed();
                    }
                }
                Cow::Owned(w.into_bytes())
            }
            // Fail closed on any unexpected method (including 16, which is served locally).
            _ => fail_closed(),
        }
    }

    /// Filters an inbound `DirectEventHub` event before delivery to `nv_guest_direct_msg(1, ...)`.
    ///
    /// Returns `Some(payload)` (possibly rewritten, e.g. translating opaque OS notification IDs
    /// back into guest-local IDs) if this origin is authorized to observe the event, or `None`
    /// to drop it.
    #[must_use]
    pub fn filter_event<'a>(
        &self,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        payload: &'a [u8],
    ) -> Option<Cow<'a, [u8]>> {
        match service_id.0 {
            // Unrouted / host-global broadcast services are never delivered to untrusted guests.
            SVC_LINKING | SVC_DESKTOP_MENU | SVC_APP_SCENE | SVC_WIDGETS | SVC_PERMISSIONS => None,

            // Read-only theme & locale retained events are safe for all guests.
            SVC_SYSTEM_ENV => match event_id {
                1 | 2 => Some(Cow::Borrowed(payload)),
                _ => None,
            },

            // Network: only retained `changed` snapshots with a valid `NetworkStatus` payload.
            SVC_NETWORK => {
                if event_id != nativeview_network::NV_MOD_NETWORK_EVENT_CHANGED
                    || flags != NV_DIRECT_EVENT_FLAG_RETAINED
                {
                    return None;
                }
                nativeview_network::NetworkStatus::decode_exact(payload)
                    .ok()
                    .map(|_| Cow::Borrowed(payload))
            }

            // Notifications: deny remote push events (3, 4); map opaque OS ID -> guest ID on (1, 2)
            // and populate this origin's isolated `poll_events` queue.
            SVC_NOTIFICATIONS => {
                if (flags & NV_DIRECT_EVENT_FLAG_RETAINED) != 0 {
                    return None;
                }
                match event_id {
                    1 => {
                        let translated = self.filter_notification_clicked(payload)?;
                        self.push_polled_notification_event(translated.clone());
                        Some(Cow::Owned(translated))
                    }
                    2 => {
                        let (translated, guest_id) = self.filter_notification_dismissed(payload)?;
                        if let Some(rec) = encode_dismissed_event_record(&guest_id) {
                            self.push_polled_notification_event(rec);
                        }
                        Some(Cow::Owned(translated))
                    }
                    _ => None,
                }
            }

            // Camera: event 1 = device_list_changed, event 4 = thermal_state_changed (1-byte),
            // events 2, 3, 5..=8 carry leading `session_id: u32`.
            SVC_CAMERA => {
                if (flags & NV_DIRECT_EVENT_FLAG_RETAINED) != 0 {
                    return None;
                }
                if self.permissions.decision(&self.origin_id, Capability::Camera)
                    != PermissionDecision::Granted
                {
                    return None;
                }
                match event_id {
                    1 => Some(Cow::Borrowed(payload)),
                    4 if payload.len() == 1 => Some(Cow::Borrowed(payload)),
                    2 | 3 | 5..=8 => {
                        let sid = read_u32_head(payload)?;
                        self.owns_camera_session(sid).then_some(Cow::Borrowed(payload))
                    }
                    _ => None,
                }
            }

            // WebView: events 1..=4 carry leading `session_id: u32`.
            SVC_WEBVIEW => {
                if (flags & NV_DIRECT_EVENT_FLAG_RETAINED) != 0 {
                    return None;
                }
                let sid = read_u32_head(payload)?;
                if !self.owns_webview_session(sid) {
                    return None;
                }
                Some(Cow::Borrowed(payload))
            }

            // Video: events 1..=5 carry leading `session_id: u32`.
            SVC_VIDEO => {
                if (flags & NV_DIRECT_EVENT_FLAG_RETAINED) != 0 {
                    return None;
                }
                let sid = read_u32_head(payload)?;
                self.owns_video_session(sid).then_some(Cow::Borrowed(payload))
            }

            // Media picker: events 1..=3 carry leading `picker_id: u32`.
            SVC_MEDIA_PICKER => {
                if (flags & NV_DIRECT_EVENT_FLAG_RETAINED) != 0 {
                    return None;
                }
                let pid = read_u32_head(payload)?;
                self.owns_media_picker(pid).then_some(Cow::Borrowed(payload))
            }

            // HTTP: only stream lifecycle events (response_head, stream_chunk, stream_closed)
            // carrying an owned leading `stream_id: u64` are delivered to guests.
            SVC_HTTP => {
                if (flags & NV_DIRECT_EVENT_FLAG_RETAINED) != 0 {
                    return None;
                }
                match event_id {
                    NV_MOD_HTTP_EVENT_RESPONSE_HEAD
                    | NV_MOD_HTTP_EVENT_STREAM_CHUNK
                    | NV_MOD_HTTP_EVENT_STREAM_CLOSED => {
                        let sid = read_u64_head(payload)?;
                        self.http_streams
                            .admit(sid, event_id, flags, payload)
                            .then_some(Cow::Borrowed(payload))
                    }
                    _ => None,
                }
            }

            // Deny-by-default for any other service.
            _ => None,
        }
    }

    fn filter_notification_clicked(&self, payload: &[u8]) -> Option<Vec<u8>> {
        let mut r = ByteReader::new(payload);
        let kind = r.read_u8().ok()?;
        let os_id = r.read_str(DEFAULT_MAX_BYTES).ok()?;
        let rest = &payload[r.pos()..];
        let guest_id = self.lookup_guest_notification_id(os_id)?;
        let mut w = ByteWriter::with_capacity(payload.len());
        w.put_u8(kind).ok()?;
        w.put_str(&guest_id).ok()?;
        w.write_raw(rest);
        Some(w.into_bytes())
    }

    fn filter_notification_dismissed(&self, payload: &[u8]) -> Option<(Vec<u8>, String)> {
        let mut r = ByteReader::new(payload);
        let os_id = r.read_str(DEFAULT_MAX_BYTES).ok()?;
        r.finish().ok()?;
        let guest_id = self.lookup_guest_notification_id(os_id)?;
        let mut w = ByteWriter::with_capacity(4 + guest_id.len());
        w.put_str(&guest_id).ok()?;
        Some((w.into_bytes(), guest_id))
    }
}

fn encode_dismissed_event_record(guest_id: &str) -> Option<Vec<u8>> {
    let mut w = ByteWriter::with_capacity(24 + guest_id.len());
    w.put_u8(NOTIFICATION_EVENT_DISMISSED).ok()?;
    w.put_str(guest_id).ok()?;
    Option::<String>::None.encode(&mut w).ok()?;
    Option::<u32>::None.encode(&mut w).ok()?;
    Option::<String>::None.encode(&mut w).ok()?;
    Option::<String>::None.encode(&mut w).ok()?;
    w.put_u32(0).ok()?; // empty data Vec
    w.put_bool(false).ok()?; // is_remote
    w.put_bool(false).ok()?; // foreground
    Some(w.into_bytes())
}

#[inline]
pub(crate) fn read_u32_head(bytes: &[u8]) -> Option<u32> {
    let head = bytes.get(0..4)?;
    Some(u32::from_le_bytes([head[0], head[1], head[2], head[3]]))
}

#[inline]
pub(crate) fn read_u64_head(bytes: &[u8]) -> Option<u64> {
    let head = bytes.get(0..8)?;
    Some(u64::from_le_bytes([
        head[0], head[1], head[2], head[3], head[4], head[5], head[6], head[7],
    ]))
}
