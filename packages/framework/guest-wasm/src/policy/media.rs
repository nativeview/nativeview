//! Per-origin sandboxing, session ownership, and `file://` / `asset://` path rules for `video`,
//! `media-picker`, `share`, and shared media/attachment helpers.

use std::borrow::Cow;
use std::fs;
use std::path::{Component, Path, PathBuf};

use nativeview_abi::NvModStatus;
use nativeview_codec::{ByteReader, ByteSink, ByteWriter, NvDecode, NvEncode, DEFAULT_MAX_BYTES};
use nativeview_resources::file_uri_for_path;

use crate::sanitize::{
    percent_decode_strict, starts_with_ascii_ci, validate_asset_rel, validate_http_or_https,
};

use super::events::read_u32_head;
use super::web_net::is_allowed_linking_url;
use super::{OriginPolicyProxy, PostReplyAction, ProxyAction};

impl OriginPolicyProxy {
    pub(crate) fn handle_video<'a>(&self, method_id: u32, req: &'a [u8]) -> ProxyAction<'a> {
        match method_id {
            1 => ProxyAction::Forward {
                req: Cow::Borrowed(req),
                post_reply: PostReplyAction::None,
            },
            // 2 = create_session(config: VideoPlayerConfig)
            2 => {
                let mut r = ByteReader::new(req);
                let Ok(source_uri) = r.read_str(DEFAULT_MAX_BYTES) else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                let rest_start = r.pos();
                let Ok(_autoplay) = r.read_bool() else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                let Ok(_muted) = r.read_bool() else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                let Ok(_looping) = r.read_bool() else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                let Ok(_allow_bg_audio) = r.read_bool() else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                let Ok(_volume) = r.read_f32() else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                let Ok(_rate) = r.read_f32() else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                let Ok(_progress_ms) = r.read_u32() else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                if r.finish().is_err() {
                    return ProxyAction::Deny(NvModStatus::Codec);
                }
                if source_uri.is_empty() {
                    return ProxyAction::Forward {
                        req: Cow::Borrowed(req),
                        post_reply: PostReplyAction::RecordVideoSession,
                    };
                }
                let Ok(clean) = self.sanitize_media_url(source_uri) else {
                    return ProxyAction::Deny(NvModStatus::PermissionDenied);
                };
                match clean {
                    Cow::Borrowed(_) => ProxyAction::Forward {
                        req: Cow::Borrowed(req),
                        post_reply: PostReplyAction::RecordVideoSession,
                    },
                    Cow::Owned(canon_uri) => {
                        let mut w = ByteWriter::with_capacity(req.len() + 32);
                        if w.put_str(&canon_uri).is_err() {
                            return ProxyAction::Deny(NvModStatus::Codec);
                        }
                        w.write_raw(&req[rest_start..]);
                        ProxyAction::Forward {
                            req: Cow::Owned(w.into_bytes()),
                            post_reply: PostReplyAction::RecordVideoSession,
                        }
                    }
                }
            }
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
                if !self.owns_video_session(sid) {
                    return ProxyAction::Deny(NvModStatus::PermissionDenied);
                }
                let Ok(clean) = self.sanitize_media_url(uri) else {
                    return ProxyAction::Deny(NvModStatus::PermissionDenied);
                };
                match clean {
                    Cow::Borrowed(_) => ProxyAction::Forward {
                        req: Cow::Borrowed(req),
                        post_reply: PostReplyAction::None,
                    },
                    Cow::Owned(canon_uri) => {
                        let mut w = ByteWriter::with_capacity(8 + canon_uri.len());
                        match w.put_u32(sid).and_then(|()| w.put_str(&canon_uri)) {
                            Ok(()) => ProxyAction::Forward {
                                req: Cow::Owned(w.into_bytes()),
                                post_reply: PostReplyAction::None,
                            },
                            Err(_) => ProxyAction::Deny(NvModStatus::Codec),
                        }
                    }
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

    pub(crate) fn sanitize_media_url<'a>(&self, raw_url: &'a str) -> Result<Cow<'a, str>, NvModStatus> {
        if self.is_allowed_http_url(raw_url) {
            return Ok(Cow::Borrowed(raw_url));
        }
        if starts_with_ascii_ci(raw_url, "file://") {
            return self.validate_file_uri(raw_url).map(Cow::Owned);
        }
        Err(NvModStatus::PermissionDenied)
    }

    pub(crate) fn sanitize_attachment_uri<'a>(&self, uri: &'a str) -> Result<Cow<'a, str>, NvModStatus> {
        if starts_with_ascii_ci(uri, "asset://") {
            let rel = &uri[8..];
            let clean_rel = validate_asset_rel("notifications.attachment", rel)
                .map_err(|_| NvModStatus::PermissionDenied)?;
            let Some(base) = self.normalized_asset_base.as_deref() else {
                return Err(NvModStatus::PermissionDenied);
            };
            let rewritten = format!("{base}{clean_rel}");
            validate_http_or_https("notifications.attachment", &rewritten, self.allow_local_dev)
                .map_err(|_| NvModStatus::PermissionDenied)?;
            return Ok(Cow::Owned(rewritten));
        }
        if starts_with_ascii_ci(uri, "https://")
            || (self.allow_local_dev && starts_with_ascii_ci(uri, "http://"))
        {
            if self.is_allowed_http_url(uri) {
                return Ok(Cow::Borrowed(uri));
            }
            return Err(NvModStatus::PermissionDenied);
        }
        if starts_with_ascii_ci(uri, "file://") {
            return self.validate_file_uri(uri).map(Cow::Owned);
        }
        Err(NvModStatus::PermissionDenied)
    }

    pub(crate) fn sandbox_tmp_output_path(
        &self,
        requested: Option<&str>,
        default_name: &str,
    ) -> Result<String, NvModStatus> {
        // Deny file-output paths when `PermissionStore::in_memory()` has no configured `data_root`
        // rather than writing to a relative path in the host's CWD.
        let Some(base_tmp) = self.permissions.origin_tmp_dir(&self.origin_id) else {
            return Err(NvModStatus::PermissionDenied);
        };
        let leaf = match requested {
            None | Some("") => default_name,
            Some(p) => {
                if p.contains('\0') || p.contains("..") || p.contains('\\') {
                    return Err(NvModStatus::PermissionDenied);
                }
                Path::new(p)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .filter(|n| !n.is_empty() && *n != "." && *n != ".." && !n.contains('\\'))
                    .ok_or(NvModStatus::PermissionDenied)?
            }
        };
        Ok(base_tmp.join(leaf).to_string_lossy().into_owned())
    }

    fn validate_file_uri(&self, raw_url: &str) -> Result<String, NvModStatus> {
        if !starts_with_ascii_ci(raw_url, "file://") {
            return Err(NvModStatus::PermissionDenied);
        }
        let after_scheme = &raw_url[7..];
        // Require empty authority (`file:///...`) so remote UNC/host authorities are blocked.
        if !after_scheme.starts_with('/') {
            return Err(NvModStatus::PermissionDenied);
        }
        let decoded = percent_decode_strict(after_scheme).ok_or(NvModStatus::PermissionDenied)?;
        // `/C:/dir/a.mp4` of a Windows URI is the path `C:/dir/a.mp4`.
        let path = match decoded.as_bytes() {
            [b'/', drive, b':', b'/', ..] if cfg!(windows) && drive.is_ascii_alphabetic() => &decoded[1..],
            _ => &decoded[..],
        };
        let canon = self.validate_origin_sandbox_path(path)?;
        // Encoded again: the host decodes it, and a file may be named `%2e%2e`.
        Ok(file_uri_for_path(&canon, cfg!(windows)))
    }

    /// Validates and canonicalizes a filesystem path strictly inside `<data_root>/origins/<id>/tmp/`,
    /// rejecting `..`, NUL, backslashes (separators on Windows), and symlinks escaping the origin's
    /// `tmp/` directory.
    pub(crate) fn validate_origin_sandbox_path(&self, raw_path: &str) -> Result<String, NvModStatus> {
        if raw_path.is_empty()
            || raw_path.contains('\0')
            || (raw_path.contains('\\') && !cfg!(windows))
        {
            return Err(NvModStatus::PermissionDenied);
        }
        let p = Path::new(raw_path);
        // On Windows a colon after the drive names a stream of the file.
        if !p.is_absolute()
            || (cfg!(windows) && raw_path.get(2..).is_none_or(|rest| rest.contains(':')))
            || raw_path.split(['/', '\\']).any(|part| part == "..")
            || p.components()
                .any(|c| matches!(c, Component::ParentDir | Component::CurDir))
        {
            return Err(NvModStatus::PermissionDenied);
        }
        let Some(tmp_root) = self.permissions.origin_tmp_dir(&self.origin_id) else {
            return Err(NvModStatus::PermissionDenied);
        };
        let canon_root = canonicalize_possibly_missing(&tmp_root)?;
        let canon_target = if p.symlink_metadata().is_ok() {
            fs::canonicalize(p).map_err(|_| NvModStatus::PermissionDenied)?
        } else {
            canonicalize_possibly_missing(p)?
        };
        if canon_target.starts_with(&canon_root) && canon_target != canon_root {
            let target = canon_target.to_string_lossy();
            // `canonicalize` answers with an extended-length path, which many Windows APIs refuse.
            let plain = target.strip_prefix(r"\\?\").filter(|rest| cfg!(windows) && !rest.starts_with("UNC\\"));
            return Ok(plain.unwrap_or(&target).to_owned());
        }
        Err(NvModStatus::PermissionDenied)
    }
}

fn canonicalize_possibly_missing(path: &Path) -> Result<PathBuf, NvModStatus> {
    let mut existing = path.to_path_buf();
    let mut tail = Vec::new();
    while !existing.exists() {
        if existing.symlink_metadata().is_ok() {
            return Err(NvModStatus::PermissionDenied);
        }
        let Some(name) = existing.file_name() else {
            return Err(NvModStatus::PermissionDenied);
        };
        tail.push(name.to_os_string());
        if !existing.pop() {
            return Err(NvModStatus::PermissionDenied);
        }
    }
    let mut resolved = fs::canonicalize(&existing).map_err(|_| NvModStatus::PermissionDenied)?;
    for part in tail.into_iter().rev() {
        resolved.push(part);
    }
    Ok(resolved)
}
