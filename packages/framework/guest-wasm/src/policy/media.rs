//! Per-origin sandboxing and session ownership rules for `camera`, `video`, `media-picker`,
//! and `share` Direct-FFI modules.

use std::borrow::Cow;
use std::path::{Path, PathBuf};

use nativeview_abi::NvModStatus;
use nativeview_codec::{ByteReader, ByteSink, ByteWriter, NvDecode, NvEncode, DEFAULT_MAX_BYTES};

use super::events::read_u32_head;
use super::store::Capability;
use super::web_net::is_allowed_linking_url;
use super::{OriginPolicyProxy, PostReplyAction, ProxyAction};

impl OriginPolicyProxy {
    pub(crate) fn handle_camera<'a>(&self, method_id: u32, req: &'a [u8]) -> ProxyAction<'a> {
        if method_id == 1 {
            return ProxyAction::Forward {
                req: Cow::Borrowed(req),
                post_reply: PostReplyAction::None,
            };
        }
        if let Err(st) = self.require_capability(Capability::Camera) {
            return ProxyAction::Deny(st);
        }
        match method_id {
            2 | 3 => {
                let mut r = ByteReader::new(req);
                if let Ok(include_audio) = r.read_bool()
                    && include_audio
                    && let Err(st) = self.require_capability(Capability::Microphone)
                {
                    return ProxyAction::Deny(st);
                }
                ProxyAction::Forward {
                    req: Cow::Borrowed(req),
                    post_reply: PostReplyAction::None,
                }
            }
            4 | 5 | 30 => ProxyAction::Forward {
                req: Cow::Borrowed(req),
                post_reply: PostReplyAction::None,
            },
            6 => ProxyAction::Forward {
                req: Cow::Borrowed(req),
                post_reply: PostReplyAction::RecordCameraSession,
            },
            9 => {
                let Some(sid) = read_u32_head(req) else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                if !self.owns_camera_session(sid) {
                    return ProxyAction::Deny(NvModStatus::PermissionDenied);
                }
                self.remove_camera_session(sid);
                ProxyAction::Forward {
                    req: Cow::Borrowed(req),
                    post_reply: PostReplyAction::None,
                }
            }
            19 => self.rewrite_camera_photo(req),
            20 => self.rewrite_camera_snapshot(req),
            21 => self.rewrite_camera_recording(req),
            28 => {
                let mut r = ByteReader::new(req);
                let Ok(sid) = r.read_u32() else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                if !self.owns_camera_session(sid) {
                    return ProxyAction::Deny(NvModStatus::PermissionDenied);
                }
                let Ok(url_opt) = Option::<String>::decode(&mut r) else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                if let Some(ref u) = url_opt
                    && !self.is_allowed_media_url(u)
                {
                    return ProxyAction::Deny(NvModStatus::PermissionDenied);
                }
                ProxyAction::Forward {
                    req: Cow::Borrowed(req),
                    post_reply: PostReplyAction::None,
                }
            }
            7 | 8 | 10..=18 | 22..=27 | 29 => {
                let Some(sid) = read_u32_head(req) else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                if !self.owns_camera_session(sid) {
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

    fn rewrite_camera_photo<'a>(&self, req: &'a [u8]) -> ProxyAction<'a> {
        let mut r = ByteReader::new(req);
        let Ok(sid) = r.read_u32() else {
            return ProxyAction::Deny(NvModStatus::Codec);
        };
        if !self.owns_camera_session(sid) {
            return ProxyAction::Deny(NvModStatus::PermissionDenied);
        }
        let Ok(flash) = r.read_u8() else {
            return ProxyAction::Deny(NvModStatus::Codec);
        };
        let Ok(quality) = r.read_u8() else {
            return ProxyAction::Deny(NvModStatus::Codec);
        };
        let Ok(hdr) = r.read_bool() else {
            return ProxyAction::Deny(NvModStatus::Codec);
        };
        let Ok(shutter) = r.read_bool() else {
            return ProxyAction::Deny(NvModStatus::Codec);
        };
        let Ok(out_path) = Option::<String>::decode(&mut r) else {
            return ProxyAction::Deny(NvModStatus::Codec);
        };
        let Ok(format) = r.read_u8() else {
            return ProxyAction::Deny(NvModStatus::Codec);
        };
        let Ok(exif) = r.read_bool() else {
            return ProxyAction::Deny(NvModStatus::Codec);
        };
        if r.finish().is_err() {
            return ProxyAction::Deny(NvModStatus::Codec);
        }
        let Ok(sandboxed) = self.sandbox_tmp_output_path(out_path.as_deref(), "photo.jpg") else {
            return ProxyAction::Deny(NvModStatus::PermissionDenied);
        };
        let mut w = ByteWriter::with_capacity(req.len() + 64);
        let enc = w
            .put_u32(sid)
            .and_then(|()| w.put_u8(flash))
            .and_then(|()| w.put_u8(quality))
            .and_then(|()| w.put_bool(hdr))
            .and_then(|()| w.put_bool(shutter))
            .and_then(|()| Some(sandboxed).encode(&mut w))
            .and_then(|()| w.put_u8(format))
            .and_then(|()| w.put_bool(exif));
        match enc {
            Ok(()) => ProxyAction::Forward {
                req: Cow::Owned(w.into_bytes()),
                post_reply: PostReplyAction::None,
            },
            Err(_) => ProxyAction::Deny(NvModStatus::Codec),
        }
    }

    fn rewrite_camera_snapshot<'a>(&self, req: &'a [u8]) -> ProxyAction<'a> {
        let mut r = ByteReader::new(req);
        let Ok(sid) = r.read_u32() else {
            return ProxyAction::Deny(NvModStatus::Codec);
        };
        if !self.owns_camera_session(sid) {
            return ProxyAction::Deny(NvModStatus::PermissionDenied);
        }
        let Ok(quality) = r.read_u8() else {
            return ProxyAction::Deny(NvModStatus::Codec);
        };
        let Ok(out_path) = Option::<String>::decode(&mut r) else {
            return ProxyAction::Deny(NvModStatus::Codec);
        };
        let Ok(format) = r.read_u8() else {
            return ProxyAction::Deny(NvModStatus::Codec);
        };
        if r.finish().is_err() {
            return ProxyAction::Deny(NvModStatus::Codec);
        }
        let Ok(sandboxed) = self.sandbox_tmp_output_path(out_path.as_deref(), "snapshot.jpg")
        else {
            return ProxyAction::Deny(NvModStatus::PermissionDenied);
        };
        let mut w = ByteWriter::with_capacity(req.len() + 64);
        let enc = w
            .put_u32(sid)
            .and_then(|()| w.put_u8(quality))
            .and_then(|()| Some(sandboxed).encode(&mut w))
            .and_then(|()| w.put_u8(format));
        match enc {
            Ok(()) => ProxyAction::Forward {
                req: Cow::Owned(w.into_bytes()),
                post_reply: PostReplyAction::None,
            },
            Err(_) => ProxyAction::Deny(NvModStatus::Codec),
        }
    }

    fn rewrite_camera_recording<'a>(&self, req: &'a [u8]) -> ProxyAction<'a> {
        let mut r = ByteReader::new(req);
        let Ok(sid) = r.read_u32() else {
            return ProxyAction::Deny(NvModStatus::Codec);
        };
        if !self.owns_camera_session(sid) {
            return ProxyAction::Deny(NvModStatus::PermissionDenied);
        }
        let Ok(out_path) = r.read_str(DEFAULT_MAX_BYTES) else {
            return ProxyAction::Deny(NvModStatus::Codec);
        };
        let Ok(enable_audio) = r.read_bool() else {
            return ProxyAction::Deny(NvModStatus::Codec);
        };
        let Ok(max_dur) = r.read_u64() else {
            return ProxyAction::Deny(NvModStatus::Codec);
        };
        let Ok(max_size) = r.read_u64() else {
            return ProxyAction::Deny(NvModStatus::Codec);
        };
        let Ok(bitrate) = r.read_u32() else {
            return ProxyAction::Deny(NvModStatus::Codec);
        };
        if r.finish().is_err() {
            return ProxyAction::Deny(NvModStatus::Codec);
        }
        if enable_audio && let Err(st) = self.require_capability(Capability::Microphone) {
            return ProxyAction::Deny(st);
        }
        let Ok(sandboxed) = self.sandbox_tmp_output_path(Some(out_path), "clip.mp4") else {
            return ProxyAction::Deny(NvModStatus::PermissionDenied);
        };
        let mut w = ByteWriter::with_capacity(req.len() + 64);
        let enc = w
            .put_u32(sid)
            .and_then(|()| w.put_str(&sandboxed))
            .and_then(|()| w.put_bool(enable_audio))
            .and_then(|()| w.put_u64(max_dur))
            .and_then(|()| w.put_u64(max_size))
            .and_then(|()| w.put_u32(bitrate));
        match enc {
            Ok(()) => ProxyAction::Forward {
                req: Cow::Owned(w.into_bytes()),
                post_reply: PostReplyAction::None,
            },
            Err(_) => ProxyAction::Deny(NvModStatus::Codec),
        }
    }

    pub(crate) fn handle_video<'a>(&self, method_id: u32, req: &'a [u8]) -> ProxyAction<'a> {
        match method_id {
            1 => ProxyAction::Forward {
                req: Cow::Borrowed(req),
                post_reply: PostReplyAction::None,
            },
            2 => ProxyAction::Forward {
                req: Cow::Borrowed(req),
                post_reply: PostReplyAction::RecordVideoSession,
            },
            3 => {
                let Some(sid) = read_u32_head(req) else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                if !self.owns_video_session(sid) {
                    return ProxyAction::Deny(NvModStatus::PermissionDenied);
                }
                self.remove_video_session(sid);
                ProxyAction::Forward {
                    req: Cow::Borrowed(req),
                    post_reply: PostReplyAction::None,
                }
            }
            4 => {
                let mut r = ByteReader::new(req);
                let Ok(sid) = r.read_u32() else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                let Ok(uri) = r.read_str(DEFAULT_MAX_BYTES) else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                if r.finish().is_err() {
                    return ProxyAction::Deny(NvModStatus::Codec);
                }
                if !self.owns_video_session(sid) || !self.is_allowed_media_url(uri) {
                    return ProxyAction::Deny(NvModStatus::PermissionDenied);
                }
                ProxyAction::Forward {
                    req: Cow::Borrowed(req),
                    post_reply: PostReplyAction::None,
                }
            }
            5..=14 => {
                let Some(sid) = read_u32_head(req) else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                if !self.owns_video_session(sid) {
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

    pub(crate) fn handle_share<'a>(&self, method_id: u32, req: &'a [u8]) -> ProxyAction<'a> {
        match method_id {
            1 => ProxyAction::Forward {
                req: Cow::Borrowed(req),
                post_reply: PostReplyAction::None,
            },
            2 => {
                if let Err(st) = self.require_foreground().and_then(|()| self.require_gesture()) {
                    return ProxyAction::Deny(st);
                }
                let mut r = ByteReader::new(req);
                let Ok(title) = Option::<String>::decode(&mut r) else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                let Ok(text) = Option::<String>::decode(&mut r) else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                let Ok(url) = Option::<String>::decode(&mut r) else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                let Ok(file_paths) = Vec::<String>::decode(&mut r) else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                let Ok(subject) = Option::<String>::decode(&mut r) else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                if r.finish().is_err() {
                    return ProxyAction::Deny(NvModStatus::Codec);
                }
                if let Some(ref u) = url
                    && !is_allowed_linking_url(u)
                {
                    return ProxyAction::Deny(NvModStatus::PermissionDenied);
                }
                let mut clean_paths = Vec::with_capacity(file_paths.len());
                for p in &file_paths {
                    match self.validate_origin_sandbox_path(p) {
                        Ok(clean) => clean_paths.push(clean),
                        Err(st) => return ProxyAction::Deny(st),
                    }
                }
                let mut w = ByteWriter::with_capacity(req.len() + 32);
                let enc = title
                    .encode(&mut w)
                    .and_then(|()| text.encode(&mut w))
                    .and_then(|()| url.encode(&mut w))
                    .and_then(|()| clean_paths.encode(&mut w))
                    .and_then(|()| subject.encode(&mut w));
                match enc {
                    Ok(()) => ProxyAction::Forward {
                        req: Cow::Owned(w.into_bytes()),
                        post_reply: PostReplyAction::None,
                    },
                    Err(_) => ProxyAction::Deny(NvModStatus::Codec),
                }
            }
            _ => ProxyAction::Deny(NvModStatus::InvalidArg),
        }
    }

    pub(crate) fn handle_media_picker<'a>(&self, method_id: u32, req: &'a [u8]) -> ProxyAction<'a> {
        match method_id {
            1 => ProxyAction::Forward {
                req: Cow::Borrowed(req),
                post_reply: PostReplyAction::None,
            },
            2 | 3 => {
                if let Err(st) = self.require_gesture() {
                    return ProxyAction::Deny(st);
                }
                ProxyAction::Forward {
                    req: Cow::Borrowed(req),
                    post_reply: PostReplyAction::None,
                }
            }
            4 => {
                if let Err(st) = self.require_gesture() {
                    return ProxyAction::Deny(st);
                }
                ProxyAction::Forward {
                    req: Cow::Borrowed(req),
                    post_reply: PostReplyAction::RecordMediaPicker,
                }
            }
            5 | 6 => {
                let Some(pid) = read_u32_head(req) else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                if !self.owns_media_picker(pid) {
                    return ProxyAction::Deny(NvModStatus::PermissionDenied);
                }
                ProxyAction::Forward {
                    req: Cow::Borrowed(req),
                    post_reply: PostReplyAction::None,
                }
            }
            7 => {
                let Some(pid) = read_u32_head(req) else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                if !self.owns_media_picker(pid) {
                    return ProxyAction::Deny(NvModStatus::PermissionDenied);
                }
                self.remove_media_picker(pid);
                ProxyAction::Forward {
                    req: Cow::Borrowed(req),
                    post_reply: PostReplyAction::None,
                }
            }
            _ => ProxyAction::Deny(NvModStatus::InvalidArg),
        }
    }

    pub(crate) fn is_allowed_media_url(&self, raw_url: &str) -> bool {
        if self.is_allowed_http_url(raw_url) {
            return true;
        }
        if let Some(path_str) = raw_url.strip_prefix("file://") {
            return self.validate_origin_sandbox_path(path_str).is_ok();
        }
        false
    }

    pub(crate) fn is_allowed_attachment_uri(&self, uri: &str) -> bool {
        if uri.starts_with("https://") {
            return self.is_allowed_http_url(uri);
        }
        if let Some(rel) = uri.strip_prefix("asset://") {
            return crate::sanitize::validate_asset_rel("notifications.attachment", rel).is_ok();
        }
        if let Some(path_str) = uri.strip_prefix("file://") {
            return self.validate_origin_sandbox_path(path_str).is_ok();
        }
        false
    }

    fn sandbox_tmp_output_path(
        &self,
        requested: Option<&str>,
        default_name: &str,
    ) -> Result<String, NvModStatus> {
        let base_tmp = self
            .permissions
            .origin_tmp_dir(&self.origin_id)
            .unwrap_or_else(|| PathBuf::from(format!("origins/{}/tmp", self.origin_id.as_hex())));
        let leaf = match requested {
            None | Some("") => default_name,
            Some(p) => {
                if p.contains('\0') || p.contains("..") {
                    return Err(NvModStatus::PermissionDenied);
                }
                Path::new(p)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .filter(|n| !n.is_empty() && *n != "." && *n != "..")
                    .ok_or(NvModStatus::PermissionDenied)?
            }
        };
        Ok(base_tmp.join(leaf).to_string_lossy().into_owned())
    }

    pub(crate) fn validate_origin_sandbox_path(&self, raw_path: &str) -> Result<String, NvModStatus> {
        if raw_path.is_empty() || raw_path.contains('\0') || raw_path.contains("..") {
            return Err(NvModStatus::PermissionDenied);
        }
        let Some(root) = self.permissions.data_root() else {
            return Err(NvModStatus::PermissionDenied);
        };
        let origin_root = root.join("origins").join(self.origin_id.as_hex());
        let p = Path::new(raw_path);
        if p.is_absolute() && p.starts_with(&origin_root) {
            return Ok(p.to_string_lossy().into_owned());
        }
        Err(NvModStatus::PermissionDenied)
    }
}
