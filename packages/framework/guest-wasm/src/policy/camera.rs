//! Per-origin sandboxing and session ownership rules for the `camera` (`0x0019`) Direct-FFI module.

use std::borrow::Cow;

use nativeview_abi::NvModStatus;
use nativeview_codec::{ByteReader, ByteSink, ByteWriter, NvDecode, NvEncode, DEFAULT_MAX_BYTES};

use super::events::read_u32_head;
use super::store::Capability;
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
            // 2 = check_permission(include_audio: bool), 3 = request_permission(include_audio: bool)
            2 | 3 => {
                let mut r = ByteReader::new(req);
                let Ok(include_audio) = r.read_bool() else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                if r.finish().is_err() {
                    return ProxyAction::Deny(NvModStatus::Codec);
                }
                if include_audio && let Err(st) = self.require_capability(Capability::Microphone) {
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
            // 6 = open_session(config: CameraSessionConfig)
            6 => {
                let mut r = ByteReader::new(req);
                let Ok(enable_audio) = decode_camera_session_config_audio(&mut r) else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                if r.finish().is_err() {
                    return ProxyAction::Deny(NvModStatus::Codec);
                }
                if enable_audio && let Err(st) = self.require_capability(Capability::Microphone) {
                    return ProxyAction::Deny(st);
                }
                ProxyAction::Forward {
                    req: Cow::Borrowed(req),
                    post_reply: PostReplyAction::RecordCameraSession,
                }
            }
            // 7 = configure_session(session_id: u32, config: CameraSessionConfig)
            7 => {
                let mut r = ByteReader::new(req);
                let Ok(sid) = r.read_u32() else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                if !self.owns_camera_session(sid) {
                    return ProxyAction::Deny(NvModStatus::PermissionDenied);
                }
                let Ok(enable_audio) = decode_camera_session_config_audio(&mut r) else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                if r.finish().is_err() {
                    return ProxyAction::Deny(NvModStatus::Codec);
                }
                if enable_audio && let Err(st) = self.require_capability(Capability::Microphone) {
                    return ProxyAction::Deny(st);
                }
                ProxyAction::Forward {
                    req: Cow::Borrowed(req),
                    post_reply: PostReplyAction::None,
                }
            }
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
            // 28 = set_background_replacement_url(session_id: u32, url: String)
            28 => {
                let mut r = ByteReader::new(req);
                let Ok(sid) = r.read_u32() else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                let Ok(url) = r.read_str(DEFAULT_MAX_BYTES) else {
                    return ProxyAction::Deny(NvModStatus::Codec);
                };
                if r.finish().is_err() {
                    return ProxyAction::Deny(NvModStatus::Codec);
                }
                if !self.owns_camera_session(sid) {
                    return ProxyAction::Deny(NvModStatus::PermissionDenied);
                }
                if url.is_empty() {
                    return ProxyAction::Forward {
                        req: Cow::Borrowed(req),
                        post_reply: PostReplyAction::None,
                    };
                }
                let Ok(clean) = self.sanitize_media_url(url) else {
                    return ProxyAction::Deny(NvModStatus::PermissionDenied);
                };
                match clean {
                    Cow::Borrowed(_) => ProxyAction::Forward {
                        req: Cow::Borrowed(req),
                        post_reply: PostReplyAction::None,
                    },
                    Cow::Owned(canon_url) => {
                        let mut w = ByteWriter::with_capacity(8 + canon_url.len());
                        match w.put_u32(sid).and_then(|()| w.put_str(&canon_url)) {
                            Ok(()) => ProxyAction::Forward {
                                req: Cow::Owned(w.into_bytes()),
                                post_reply: PostReplyAction::None,
                            },
                            Err(_) => ProxyAction::Deny(NvModStatus::Codec),
                        }
                    }
                }
            }
            8 | 10..=18 | 22..=27 | 29 => {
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
}

/// Decodes a `CameraSessionConfig` from `r` and returns its `enable_audio` flag.
fn decode_camera_session_config_audio(r: &mut ByteReader<'_>) -> Result<bool, NvModStatus> {
    let _device_id = r.read_str(DEFAULT_MAX_BYTES).map_err(|_| NvModStatus::Codec)?;
    let _position = r.read_u8().map_err(|_| NvModStatus::Codec)?;
    let _lens_kind = r.read_u8().map_err(|_| NvModStatus::Codec)?;
    let _format_id = Option::<u32>::decode(r).map_err(|_| NvModStatus::Codec)?;
    let constraint_count = r.read_u32().map_err(|_| NvModStatus::Codec)? as usize;
    for _ in 0..constraint_count {
        let _kind = r.read_u8().map_err(|_| NvModStatus::Codec)?;
        let _w = r.read_u32().map_err(|_| NvModStatus::Codec)?;
        let _h = r.read_u32().map_err(|_| NvModStatus::Codec)?;
        let _fps = r.read_f32().map_err(|_| NvModStatus::Codec)?;
        let _b = r.read_bool().map_err(|_| NvModStatus::Codec)?;
        let _stab = r.read_u8().map_err(|_| NvModStatus::Codec)?;
    }
    let _enable_photo = r.read_bool().map_err(|_| NvModStatus::Codec)?;
    let _enable_video = r.read_bool().map_err(|_| NvModStatus::Codec)?;
    let enable_audio = r.read_bool().map_err(|_| NvModStatus::Codec)?;
    let _enable_fp = r.read_bool().map_err(|_| NvModStatus::Codec)?;
    let _target_fps = r.read_f32().map_err(|_| NvModStatus::Codec)?;
    let _zoom = r.read_f32().map_err(|_| NvModStatus::Codec)?;
    let _torch = r.read_u8().map_err(|_| NvModStatus::Codec)?;
    let _stab = r.read_u8().map_err(|_| NvModStatus::Codec)?;
    let _active = r.read_bool().map_err(|_| NvModStatus::Codec)?;
    let _enable_hdr = r.read_bool().map_err(|_| NvModStatus::Codec)?;
    let _enable_multi_cam = r.read_bool().map_err(|_| NvModStatus::Codec)?;
    let _photo_prio = r.read_u8().map_err(|_| NvModStatus::Codec)?;
    let has_max_dims = r.read_bool().map_err(|_| NvModStatus::Codec)?;
    if has_max_dims {
        let _w = r.read_u32().map_err(|_| NvModStatus::Codec)?;
        let _h = r.read_u32().map_err(|_| NvModStatus::Codec)?;
    }
    let _barcode_enabled = r.read_bool().map_err(|_| NvModStatus::Codec)?;
    let fmt_count = r.read_u32().map_err(|_| NvModStatus::Codec)? as usize;
    for _ in 0..fmt_count {
        let _fmt = r.read_u8().map_err(|_| NvModStatus::Codec)?;
    }
    let _throttle_ms = r.read_u32().map_err(|_| NvModStatus::Codec)?;
    Ok(enable_audio)
}
