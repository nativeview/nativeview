//! Ownership moves from a pending call to its returned session only on success.
//! Reload, cancellation, stale replies and a dropped callback all revoke the route.
use nativeview_abi::NvModStatus;
use nativeview_http::SsrfPolicy;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};

use super::super::{OriginPolicyProxy, PostReplyAction, SVC_VIDEO, SVC_WEBVIEW};
use super::{IDLE, Listener, Quota, media::Source, resolve};

/// Sessions a guest may own or have pending, including players without a source.
const MAX_SESSIONS: usize = 64;
/// Sessions that hold a loopback listener (WebViews and players with a source).
const MAX_LISTENERS: usize = 16;
/// Players with a source. Each may keep a 16 MiB snapshot.
const MAX_VIDEO_ROUTES: usize = 8;

enum Kind {
    Browser,
    Media(Source),
    /// A player created without a source owns a session but no listener.
    Empty,
}

#[derive(Default)]
struct Registry {
    next: u64,
    pending: HashMap<u64, (u32, Option<u32>, Option<Listener>)>,
    live: HashMap<(u32, u32), Option<Listener>>,
}

impl Registry {
    /// Listeners of `service` (all services when `None`), not counting the one `replace`
    /// retires once its replacement succeeds.
    fn listeners(&self, service: Option<u32>, replace: Option<(u32, u32)>) -> usize {
        let matches = |svc: u32| service.is_none_or(|s| s == svc);
        let pending = self
            .pending
            .values()
            .filter(|(svc, _, l)| l.is_some() && matches(*svc))
            .count();
        let live = self
            .live
            .iter()
            .filter(|(key, l)| l.is_some() && matches(key.0) && Some(**key) != replace)
            .count();
        pending + live
    }
}

#[derive(Default)]
pub(in crate::policy) struct Sessions {
    registry: Arc<Mutex<Registry>>,
    quota: Arc<Quota>,
}

/// A prepared host call. Clones refer to the same single-use reservation.
#[derive(Clone)]
pub struct PendingRoute(Arc<Reservation>);

struct Reservation {
    registry: Weak<Mutex<Registry>>,
    key: u64,
}

impl PartialEq for PendingRoute {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for PendingRoute {}

impl std::fmt::Debug for PendingRoute {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("PendingRoute").field(&self.0.key).finish()
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        if let Some(registry) = self.registry.upgrade() {
            let removed = registry
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .pending
                .remove(&self.key);
            drop(removed);
        }
    }
}

impl Sessions {
    fn lock(&self) -> std::sync::MutexGuard<'_, Registry> {
        self.registry.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(in crate::policy) fn clear(&self) {
        let mut registry = self.lock();
        let removed = (
            std::mem::take(&mut registry.pending),
            std::mem::take(&mut registry.live),
        );
        drop(registry);
        drop(removed);
    }

    pub(in crate::policy) fn owns(&self, service: u32, sid: u32) -> bool {
        self.lock().live.contains_key(&(service, sid))
    }

    pub(in crate::policy) fn close(&self, service: u32, sid: u32) {
        let mut registry = self.lock();
        let live = registry.live.remove(&(service, sid));
        let pending: Vec<_> = registry
            .pending
            .extract_if(|_, (svc, id, _)| *svc == service && *id == Some(sid))
            .collect();
        drop(registry);
        drop((live, pending));
    }

    pub(in crate::policy) fn finish(&self, route: &PendingRoute, success: bool, payload: &[u8]) {
        if !route.0.registry.ptr_eq(&Arc::downgrade(&self.registry)) {
            return;
        }
        let mut registry = self.lock();
        let Some((service, replace, mut retired)) = registry.pending.remove(&route.0.key) else {
            return;
        };
        if success {
            if let Some(id) = replace {
                if let Some(slot) = registry.live.get_mut(&(service, id)) {
                    std::mem::swap(slot, &mut retired);
                }
            } else if let Ok(bytes) = <[u8; 4]>::try_from(payload) {
                let sid = u32::from_le_bytes(bytes);
                if sid != 0 {
                    retired = registry.live.insert((service, sid), retired).flatten();
                }
            }
        }
        drop(registry);
        drop(retired);
    }
}

impl OriginPolicyProxy {
    fn prepare_route(
        &self,
        service: u32,
        replace: Option<u32>,
        kind: Kind,
    ) -> Result<(String, PostReplyAction), NvModStatus> {
        let sessions = &self.sessions;
        let mut registry = sessions.lock();
        if let Some(id) = replace
            && !registry.live.contains_key(&(service, id))
        {
            return Err(NvModStatus::PermissionDenied);
        }
        // Keep a guest from exhausting host file descriptors and threads with routes.
        let retiring = replace.map(|id| (service, id));
        if registry.pending.len() + registry.live.len() >= MAX_SESSIONS
            || (!matches!(kind, Kind::Empty)
                && registry.listeners(None, retiring) >= MAX_LISTENERS)
            || (matches!(kind, Kind::Media(_))
                && registry.listeners(Some(SVC_VIDEO), retiring) >= MAX_VIDEO_ROUTES)
        {
            return Err(NvModStatus::PermissionDenied);
        }
        let dev = nativeview_http::parse_url(
            &self.canonical_origin,
            nativeview_http::MAX_URL_BYTES as usize,
        )
        .ok()
        .filter(|url| self.allow_local_dev && nativeview_http::is_loopback_host(&url.host));
        let quota = sessions.quota.clone();
        let (listener, uri) = match kind {
            Kind::Browser => Listener::browser(self.origin_id.as_hex(), dev, resolve, quota, IDLE)
                .map(|(listener, uri)| (Some(listener), uri)),
            Kind::Media(source) => {
                let policy = match &source {
                    Source::Url(url) if dev.is_some() && self.is_same_origin_url(url) => {
                        SsrfPolicy::AllowLoopback
                    }
                    _ => SsrfPolicy::BlockNonGlobal,
                };
                let spill = self.permissions.origin_tmp_dir(&self.origin_id);
                Listener::media(source, policy, quota, spill)
                    .map(|(listener, uri)| (Some(listener), uri))
            }
            Kind::Empty => Ok((None, String::new())),
        }
        .map_err(|_| NvModStatus::InternalError)?;
        registry.next = registry.next.wrapping_add(1);
        let key = registry.next;
        registry.pending.insert(key, (service, replace, listener));
        let route = PendingRoute(Arc::new(Reservation {
            registry: Arc::downgrade(&sessions.registry),
            key,
        }));
        Ok((uri, PostReplyAction::Route(route)))
    }

    pub(in crate::policy) fn browser_route(
        &self,
    ) -> Result<(String, PostReplyAction), NvModStatus> {
        self.prepare_route(SVC_WEBVIEW, None, Kind::Browser)
    }

    /// Reserves a session for a player created without a source.
    pub(in crate::policy) fn empty_video_route(&self) -> Result<PostReplyAction, NvModStatus> {
        self.prepare_route(SVC_VIDEO, None, Kind::Empty)
            .map(|(_, action)| action)
    }

    pub(in crate::policy) fn video_route(
        &self,
        uri: &str,
        replace: Option<u32>,
    ) -> Result<(String, PostReplyAction), NvModStatus> {
        let source = if self.is_allowed_http_url(uri) {
            Source::Url(uri.to_owned())
        } else if crate::sanitize::starts_with_ascii_ci(uri, "file://") {
            Source::File(open_media(&self.media_file_path(uri)?)?)
        } else {
            return Err(NvModStatus::PermissionDenied);
        };
        self.prepare_route(SVC_VIDEO, replace, Kind::Media(source))
    }
}

/// Opens a canonical sandbox path without following a link swapped in after validation.
fn open_media(path: &str) -> Result<std::fs::File, NvModStatus> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut options, libc::O_NOFOLLOW);
    // FILE_FLAG_OPEN_REPARSE_POINT opens a reparse point itself, which is never a regular file.
    #[cfg(windows)]
    std::os::windows::fs::OpenOptionsExt::custom_flags(&mut options, 0x0020_0000);
    let file = options.open(path).map_err(|_| NvModStatus::PermissionDenied)?;
    if !file.metadata().is_ok_and(|m| m.is_file()) {
        return Err(NvModStatus::PermissionDenied);
    }
    Ok(file)
}
