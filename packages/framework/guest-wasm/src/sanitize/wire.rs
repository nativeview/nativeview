//! `NV02` binary wire-frame inspection and zero-copy fast-path rewriting for `DeclareTables`,
//! `DefineResources`, `SetStrings`, and `Op::Patch` presentation tables.

use std::borrow::Cow;
use std::sync::Arc;

use nativeview_abi::Key64;
use nativeview_store::wire::{Op, WireDecoder, WireError, HEADER_WORDS};
use nativeview_store::{FlatResource, NvTable, TextRes, ValidatedWords};
use nativeview_tables::tables::{MaskImage, MaskImageKind, MaskImageRes, MaskImageView, Typography};

use crate::error::SanitizeError;

use super::{
    DeclaredTableInfo, Nv02Sanitizer, CAMERA_PREVIEW_ALT_KEY, CAMERA_PREVIEW_TABLE_KEY, FONT_KIND,
    FONT_SRC_KIND, GPU_SURFACE_TABLE_KEY, IMAGE_SRC_KIND, LINK_TABLE_KEY, MEDIA_PICKER_TABLE_KEY,
    VIDEO_PLAYER_TABLE_KEY, WEB_VIEW_TABLE_KEY,
};

const TABLE_FLAG_HAS_EVENTS: u16 = 1 << 4;
const MASK_IMAGE_STACK_WORDS: usize = 64;

impl Nv02Sanitizer {
    /// Inspects and sanitizes one `NV02` wire frame before it enters `SurfaceRuntime`.
    ///
    /// Returns `Cow::Borrowed(frame)` with zero allocations whenever no URI or session-ID rewrite
    /// is needed.
    pub fn sanitize_frame<'a>(&mut self, frame: &'a [u8]) -> Result<Cow<'a, [u8]>, SanitizeError> {
        if frame.is_empty() {
            return Ok(Cow::Borrowed(frame));
        }
        let (_frame_id, op_count) = WireDecoder::validate_header(frame)?;
        self.prescan_font_family_refs(frame, op_count)?;
        let mut cursor = HEADER_WORDS * 4;
        let mut rewritten: Option<Vec<u8>> = None;

        for _ in 0..op_count {
            let op_start = cursor;
            let head = read_u32(frame, &mut cursor)?;
            let payload_words = read_u32(frame, &mut cursor)? as usize;
            let payload_bytes = payload_words.checked_mul(4).ok_or(WireError::Truncated)?;
            let payload_end = cursor.checked_add(payload_bytes).ok_or(WireError::Truncated)?;
            let body = frame.get(cursor..payload_end).ok_or(WireError::Truncated)?;
            cursor = payload_end;

            let op = Op::try_from_u8(head as u8).ok_or(WireError::UnknownOp(head as u8))?;
            let table_slot = (head >> 8) as u8;
            let inline_count = head >> 16;

            let mut body_pos = 0usize;
            let count = if inline_count != 0xFFFF {
                inline_count
            } else {
                read_u32(body, &mut body_pos)?
            };

            let maybe_new_body = match op {
                Op::DeclareTables => {
                    self.scan_declare_tables(count, body, body_pos)?;
                    None
                }
                Op::DefineResources => self.sanitize_define_resources(count, body, body_pos)?,
                Op::SetStrings => {
                    let info = self.wire_tables.get(table_slot as usize).copied();
                    match info.map(|i| i.key) {
                        Some(k) if k == VIDEO_PLAYER_TABLE_KEY => {
                            self.sanitize_table_strings(count, body, body_pos, |s| {
                                self.sanitize_uri("nv.video_player", s).map(omit_network_bootstrap)
                            })?
                        }
                        Some(k) if k == WEB_VIEW_TABLE_KEY => {
                            self.sanitize_table_strings(count, body, body_pos, |s| {
                                self.sanitize_webview_initial_url(s).map(omit_network_bootstrap)
                            })?
                        }
                        Some(k) if k == LINK_TABLE_KEY => {
                            self.sanitize_table_strings(count, body, body_pos, |s| {
                                self.sanitize_link_href(s)
                            })?
                        }
                        _ => None,
                    }
                }
                Op::Patch => {
                    if let Some(info) = self.wire_tables.get(table_slot as usize).copied()
                        && is_session_scoped_table(info.key)
                    {
                        self.sanitize_presentation_patch(info, count, body, body_pos)?
                    } else {
                        None
                    }
                }
                Op::ReleaseResources => {
                    self.scan_release_resources(count, body, body_pos)?;
                    None
                }
                _ => None,
            };

            if let Some(new_body) = maybe_new_body {
                let out = rewritten.get_or_insert_with(|| {
                    let mut v = Vec::with_capacity(frame.len() + 64);
                    v.extend_from_slice(&frame[..op_start]);
                    v
                });
                let new_words = (new_body.len() / 4) as u32;
                out.extend_from_slice(&head.to_le_bytes());
                out.extend_from_slice(&new_words.to_le_bytes());
                out.extend_from_slice(&new_body);
            } else if let Some(ref mut out) = rewritten {
                out.extend_from_slice(&frame[op_start..payload_end]);
            }
        }

        if cursor != frame.len() {
            return Err(WireError::TrailingBytes.into());
        }
        for &id in &self.frame_font_family_ids {
            self.font_family_text_res_ids.insert(id);
        }

        match rewritten {
            None => Ok(Cow::Borrowed(frame)),
            Some(mut buf) => {
                if !buf.len().is_multiple_of(4) {
                    return Err(WireError::Misaligned.into());
                }
                let total_words = (buf.len() / 4) as u32;
                buf[20..24].copy_from_slice(&total_words.to_le_bytes());
                Ok(Cow::Owned(buf))
            }
        }
    }

    fn scan_declare_tables(
        &mut self,
        count: u32,
        body: &[u8],
        mut pos: usize,
    ) -> Result<(), SanitizeError> {
        for _ in 0..count {
            let key = Key64::from_halves(read_u32(body, &mut pos)?, read_u32(body, &mut pos)?);
            let _schema_lo = read_u32(body, &mut pos)?;
            let _schema_hi = read_u32(body, &mut pos)?;
            let packed = read_u32(body, &mut pos)?;
            let wire_slot = packed as u8;
            let flags_lo = ((packed >> 16) & 0xFF) as u16;
            let has_events = (flags_lo & TABLE_FLAG_HAS_EVENTS) != 0;
            let words = (packed >> 24) as usize;
            let _str_words = read_u32(body, &mut pos)?;
            let _res_words = read_u32(body, &mut pos)?;
            let _prio_flags = read_u32(body, &mut pos)?;

            // Defaults (`words` u32s) + effects (`pad4(words)` bytes) + name (`u32 + pad4(len)`).
            let defaults_start = pos;
            let defaults_bytes = words.checked_mul(4).ok_or(WireError::Truncated)?;
            skip_bytes(body, &mut pos, defaults_bytes)?;
            if is_session_scoped_table(key) {
                let id_word = if has_events { 1usize } else { 0usize };
                if id_word < words {
                    let off = defaults_start + id_word * 4;
                    let def_id = u32::from_le_bytes([
                        body[off],
                        body[off + 1],
                        body[off + 2],
                        body[off + 3],
                    ]);
                    if def_id != 0 {
                        return Err(SanitizeError::ForbiddenUri {
                            context: "nv.presentation.defaults",
                            reason: "non-zero default session/picker/surface ID is forbidden".into(),
                        });
                    }
                }
            } else if key == Typography::DESC.key {
                let ff_word = usize::from(Typography::FONT_FAMILY.word());
                if ff_word < words {
                    let off = defaults_start + ff_word * 4;
                    let def_id = u32::from_le_bytes([
                        body[off],
                        body[off + 1],
                        body[off + 2],
                        body[off + 3],
                    ]);
                    if def_id != 0 {
                        return Err(SanitizeError::ForbiddenUri {
                            context: "nv.typography.font_family",
                            reason: "non-zero default font_family resource ID is forbidden".into(),
                        });
                    }
                }
            }
            skip_padded(body, &mut pos, words)?;
            let name_len = read_u32(body, &mut pos)? as usize;
            skip_padded(body, &mut pos, name_len)?;
            if let Some(slot_ref) = self.wire_tables.get_mut(wire_slot as usize) {
                *slot_ref = DeclaredTableInfo {
                    key,
                    has_events,
                    words: words as u8,
                };
            }
        }
        if pos != body.len() {
            return Err(WireError::TrailingBytes.into());
        }
        Ok(())
    }

    fn sanitize_presentation_patch(
        &self,
        info: DeclaredTableInfo,
        count: u32,
        body: &[u8],
        mut pos: usize,
    ) -> Result<Option<Vec<u8>>, SanitizeError> {
        let id_word = if info.has_events { 1usize } else { 0usize };
        let id_bit = 1u32 << id_word;
        let words = u32::from(info.words);
        let mut rewritten: Option<Vec<u8>> = None;

        for _ in 0..count {
            let _node = read_u32(body, &mut pos)?;
            let mask = read_u32(body, &mut pos)?;
            if words < 32 && (mask >> words) != 0 {
                return Err(WireError::BadMask { mask, words }.into());
            }
            let mut bits = mask;
            while bits != 0 {
                let bit_idx = bits.trailing_zeros() as usize;
                bits &= bits - 1;
                let val_pos = pos;
                let val = read_u32(body, &mut pos)?;
                if (mask & id_bit) != 0
                    && bit_idx == id_word
                    && val != 0
                    && !self.owns_presentation_id(info.key, val)
                {
                    let out = rewritten.get_or_insert_with(|| body.to_vec());
                    out[val_pos..val_pos + 4].copy_from_slice(&0u32.to_le_bytes());
                }
            }
        }

        if pos != body.len() {
            return Err(WireError::TrailingBytes.into());
        }
        Ok(rewritten)
    }

    fn sanitize_define_resources(
        &mut self,
        count: u32,
        body: &[u8],
        mut pos: usize,
    ) -> Result<Option<Vec<u8>>, SanitizeError> {
        let mut rewritten: Option<Vec<u8>> = None;

        for _ in 0..count {
            let entry_start = pos;
            let id = read_u32(body, &mut pos)?;
            let kind = Key64::from_halves(read_u32(body, &mut pos)?, read_u32(body, &mut pos)?);
            let flags = read_u32(body, &mut pos)?;
            let child_count = read_u32(body, &mut pos)? as usize;
            let child_bytes = child_count.checked_mul(4).ok_or(WireError::Truncated)?;
            let children_start = pos;
            skip_bytes(body, &mut pos, child_bytes)?;
            let children_slice = &body[children_start..pos];

            let blob_len = read_u32(body, &mut pos)? as usize;
            if !blob_len.is_multiple_of(4) {
                return Err(WireError::Resource { id, kind: kind.0 }.into());
            }
            let blob_start = pos;
            skip_bytes(body, &mut pos, blob_len)?;
            let blob = &body[blob_start..pos];

            let is_uri_resource =
                kind == IMAGE_SRC_KIND || kind == FONT_SRC_KIND || kind == FONT_KIND;
            let maybe_new_blob = if is_uri_resource {
                let ctx = if kind == IMAGE_SRC_KIND {
                    "nv.res.image_src"
                } else {
                    "nv.res.font"
                };
                self.sanitize_uri_resource_blob(kind, ctx, blob)?
            } else if kind == MaskImageRes::KIND {
                self.sanitize_mask_image_blob(kind, blob)?
            } else if kind == TextRes::KIND {
                self.sanitize_text_res_blob(id, kind, blob)?
            } else {
                None
            };

            if let Some(new_blob) = maybe_new_blob {
                let out = rewritten.get_or_insert_with(|| {
                    let mut v = Vec::with_capacity(body.len() + 64);
                    v.extend_from_slice(&body[..entry_start]);
                    v
                });
                out.extend_from_slice(&id.to_le_bytes());
                out.extend_from_slice(&(kind.0 as u32).to_le_bytes());
                out.extend_from_slice(&((kind.0 >> 32) as u32).to_le_bytes());
                out.extend_from_slice(&flags.to_le_bytes());
                out.extend_from_slice(&(child_count as u32).to_le_bytes());
                out.extend_from_slice(children_slice);
                out.extend_from_slice(&(new_blob.len() as u32).to_le_bytes());
                out.extend_from_slice(&new_blob);
            } else if let Some(ref mut out) = rewritten {
                out.extend_from_slice(&body[entry_start..pos]);
            }
        }

        if pos != body.len() {
            return Err(WireError::TrailingBytes.into());
        }
        Ok(rewritten)
    }

    fn sanitize_uri_resource_blob(
        &self,
        kind: Key64,
        ctx: &'static str,
        blob: &[u8],
    ) -> Result<Option<Vec<u8>>, SanitizeError> {
        if blob.len() < 8 {
            return Err(SanitizeError::MalformedResource {
                kind: kind.0,
                reason: "URI resource blob shorter than 2 words",
            });
        }
        let tag = u32::from_le_bytes([blob[0], blob[1], blob[2], blob[3]]);
        let payload_len = u32::from_le_bytes([blob[4], blob[5], blob[6], blob[7]]) as usize;
        let padded = pad4_checked(payload_len).ok_or(SanitizeError::MalformedResource {
            kind: kind.0,
            reason: "URI resource byte length overflow",
        })?;
        if 8usize.checked_add(padded) != Some(blob.len()) {
            return Err(SanitizeError::MalformedResource {
                kind: kind.0,
                reason: "URI resource length mismatch",
            });
        }
        let payload = &blob[8..8 + payload_len];
        match tag {
            0 => {
                let uri = core::str::from_utf8(payload).map_err(|_| {
                    SanitizeError::MalformedResource {
                        kind: kind.0,
                        reason: "non-UTF-8 URI resource",
                    }
                })?;
                match self.sanitize_uri(ctx, uri)? {
                    Cow::Borrowed(_) => Ok(None),
                    Cow::Owned(new_uri) => Ok(Some(encode_url_resource_blob(&new_uri))),
                }
            }
            1 => {
                if payload_len > self.config.max_inline_image_bytes {
                    return Err(SanitizeError::MalformedResource {
                        kind: kind.0,
                        reason: "inline EncodedBytes exceeds maximum size",
                    });
                }
                Ok(None)
            }
            _ => Err(SanitizeError::MalformedResource {
                kind: kind.0,
                reason: "unknown ImageSrc/font resource tag",
            }),
        }
    }

    fn sanitize_mask_image_blob(
        &self,
        kind: Key64,
        blob: &[u8],
    ) -> Result<Option<Vec<u8>>, SanitizeError> {
        let word_count = blob.len() / 4;
        if word_count == 0 || word_count > MaskImageRes::MAX_WORDS {
            return Err(SanitizeError::MalformedResource {
                kind: kind.0,
                reason: "nv.res.mask_image blob out of bounds",
            });
        }
        let (chunks, _) = blob.as_chunks::<4>();
        let mut stack = [0u32; MASK_IMAGE_STACK_WORDS];
        let mut heap = Vec::new();
        let words: &[u32] = if word_count <= MASK_IMAGE_STACK_WORDS {
            for (dst, chunk) in stack[..word_count].iter_mut().zip(chunks.iter()) {
                *dst = u32::from_le_bytes(*chunk);
            }
            &stack[..word_count]
        } else {
            heap.reserve_exact(word_count);
            for chunk in chunks {
                heap.push(u32::from_le_bytes(*chunk));
            }
            &heap
        };
        let validated = ValidatedWords::<MaskImageRes>::try_new(words).ok_or(
            SanitizeError::MalformedResource {
                kind: kind.0,
                reason: "malformed nv.res.mask_image resource blob",
            },
        )?;
        match MaskImageRes::view(validated) {
            MaskImageView::Linear { .. }
            | MaskImageView::Radial { .. }
            | MaskImageView::Conic { .. }
            | MaskImageView::Cutout { .. } => Ok(None),
            MaskImageView::Image { mode, uri } => match self.sanitize_uri("nv.res.mask_image", uri)? {
                Cow::Borrowed(_) => Ok(None),
                Cow::Owned(new_uri) => {
                    let rebuilt = MaskImageRes(MaskImage {
                        mode,
                        kind: MaskImageKind::Image {
                            uri: Arc::from(new_uri),
                        },
                    });
                    let mut out_words = Vec::new();
                    if !rebuilt.write_words(&mut out_words) {
                        return Err(SanitizeError::MalformedResource {
                            kind: kind.0,
                            reason: "sanitized nv.res.mask_image URI exceeds codec bounds",
                        });
                    }
                    let mut out_bytes = Vec::with_capacity(out_words.len() * 4);
                    for w in out_words {
                        out_bytes.extend_from_slice(&w.to_le_bytes());
                    }
                    Ok(Some(out_bytes))
                }
            },
        }
    }

    fn sanitize_table_strings<'b, F>(
        &self,
        count: u32,
        body: &'b [u8],
        mut pos: usize,
        mut sanitize_str: F,
    ) -> Result<Option<Vec<u8>>, SanitizeError>
    where
        F: FnMut(&'b str) -> Result<Cow<'b, str>, SanitizeError>,
    {
        let mut rewritten: Option<Vec<u8>> = None;
        for _ in 0..count {
            let entry_start = pos;
            let node = read_u32(body, &mut pos)?;
            let word_len = read_u32(body, &mut pos)?;
            let word = word_len & 0xFF;
            let len = (word_len >> 8) as usize;
            let text_start = pos;
            skip_padded(body, &mut pos, len)?;
            let text = core::str::from_utf8(&body[text_start..text_start + len])
                .map_err(|_| WireError::InvalidUtf8)?;

            match sanitize_str(text)? {
                Cow::Borrowed(_) => {
                    if let Some(ref mut out) = rewritten {
                        out.extend_from_slice(&body[entry_start..pos]);
                    }
                }
                Cow::Owned(new_str) => {
                    let out = rewritten.get_or_insert_with(|| {
                        let mut v = Vec::with_capacity(body.len() + 64);
                        v.extend_from_slice(&body[..entry_start]);
                        v
                    });
                    let new_len = u32::try_from(new_str.len()).map_err(|_| WireError::Budget)?;
                    let new_word_len = word | (new_len << 8);
                    out.extend_from_slice(&node.to_le_bytes());
                    out.extend_from_slice(&new_word_len.to_le_bytes());
                    out.extend_from_slice(new_str.as_bytes());
                    let pad = pad4(new_str.len()) - new_str.len();
                    out.extend_from_slice(&[0u8; 4][..pad]);
                }
            }
        }
        if pos != body.len() {
            return Err(WireError::TrailingBytes.into());
        }
        Ok(rewritten)
    }
}

// SSR bootstrap URLs bypass the Direct-FFI session and its network route. They
// must stay inert in native guest frames, even if a foreign session ID becomes 0.
// Keep local assets and inline posters. Live sessions supply the actual source.
fn omit_network_bootstrap(value: Cow<'_, str>) -> Cow<'_, str> {
    if super::starts_with_ascii_ci(&value, "https://") || super::starts_with_ascii_ci(&value, "http://") {
        Cow::Owned(String::new())
    } else {
        value
    }
}

#[inline]
fn is_session_scoped_table(key: Key64) -> bool {
    key == VIDEO_PLAYER_TABLE_KEY
        || key == WEB_VIEW_TABLE_KEY
        || key == CAMERA_PREVIEW_TABLE_KEY
        || key == CAMERA_PREVIEW_ALT_KEY
        || key == MEDIA_PICKER_TABLE_KEY
        || key == GPU_SURFACE_TABLE_KEY
}

fn encode_url_resource_blob(url: &str) -> Vec<u8> {
    let bytes = url.as_bytes();
    let padded = pad4(bytes.len());
    let mut out = Vec::with_capacity(8 + padded);
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(bytes);
    let pad = padded - bytes.len();
    out.extend_from_slice(&[0u8; 4][..pad]);
    out
}

use nativeview_store::wire::{pad4, pad4_checked};

#[inline]
pub(super) fn read_u32(bytes: &[u8], pos: &mut usize) -> Result<u32, WireError> {
    let end = pos.checked_add(4).ok_or(WireError::Truncated)?;
    let s = bytes.get(*pos..end).ok_or(WireError::Truncated)?;
    *pos = end;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

#[inline]
pub(super) fn skip_bytes(bytes: &[u8], pos: &mut usize, len: usize) -> Result<(), WireError> {
    let end = pos.checked_add(len).ok_or(WireError::Truncated)?;
    if end > bytes.len() {
        return Err(WireError::Truncated);
    }
    *pos = end;
    Ok(())
}

#[inline]
pub(super) fn skip_padded(bytes: &[u8], pos: &mut usize, len: usize) -> Result<(), WireError> {
    let end = pos.checked_add(len).ok_or(WireError::Truncated)?;
    let next = pad4_checked(end).ok_or(WireError::Truncated)?;
    if next > bytes.len() {
        return Err(WireError::Truncated);
    }
    *pos = next;
    Ok(())
}
