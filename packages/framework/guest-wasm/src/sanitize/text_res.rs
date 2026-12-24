//! Scoped `TextRes` (`nv.res.text`) sanitization for `nv.typography.font_family` (base rows and
//! conditional `RowPatch`es) plus `MAX_TEXT_RES_BYTES` enforcement.

use std::borrow::Cow;

use nativeview_abi::Key64;
use nativeview_store::wire::{pad4_checked, Op, WireError, HEADER_WORDS};
use nativeview_store::{FlatResource, NvTable, RowPatch, RowPatchView, TextRes, ValidatedWords, MAX_TEXT_RES_BYTES};
use nativeview_tables::rules::StyleRules;
use nativeview_tables::tables::Typography;

use crate::error::SanitizeError;

use super::wire::{read_u32, skip_bytes, skip_padded};
use super::Nv02Sanitizer;

impl Nv02Sanitizer {
    pub(super) fn sanitize_text_res_blob(
        &mut self,
        id: u32,
        kind: Key64,
        blob: &[u8],
    ) -> Result<Option<Vec<u8>>, SanitizeError> {
        if blob.len() < 4 {
            return Err(SanitizeError::MalformedResource {
                kind: kind.0,
                reason: "TextRes blob shorter than 1 word",
            });
        }
        let byte_len = u32::from_le_bytes([blob[0], blob[1], blob[2], blob[3]]) as usize;
        if byte_len > MAX_TEXT_RES_BYTES {
            return Err(SanitizeError::MalformedResource {
                kind: kind.0,
                reason: "TextRes exceeds MAX_TEXT_RES_BYTES",
            });
        }
        let padded = pad4_checked(byte_len).ok_or(SanitizeError::MalformedResource {
            kind: kind.0,
            reason: "TextRes byte length overflow",
        })?;
        if 4usize.checked_add(padded) != Some(blob.len()) {
            return Err(SanitizeError::MalformedResource {
                kind: kind.0,
                reason: "TextRes length mismatch",
            });
        }
        if blob[4 + byte_len..].iter().any(|&b| b != 0) {
            return Err(SanitizeError::MalformedResource {
                kind: kind.0,
                reason: "TextRes non-zero padding",
            });
        }
        let text = core::str::from_utf8(&blob[4..4 + byte_len]).map_err(|_| {
            SanitizeError::MalformedResource {
                kind: kind.0,
                reason: "non-UTF-8 TextRes",
            }
        })?;
        let is_font_family = self.frame_font_family_ids.contains(&id)
            || self.font_family_text_res_ids.contains(&id);
        if !is_font_family {
            if matches!(self.sanitize_font_family(text), Ok(Cow::Borrowed(_))) {
                self.unsafe_font_family_text_res_ids.remove(&id);
            } else {
                self.unsafe_font_family_text_res_ids.insert(id);
            }
            return Ok(None);
        }
        self.unsafe_font_family_text_res_ids.remove(&id);
        match self.sanitize_font_family(text)? {
            Cow::Borrowed(_) => Ok(None),
            Cow::Owned(rewritten) => {
                let bytes = rewritten.as_bytes();
                if bytes.len() > MAX_TEXT_RES_BYTES {
                    return Err(SanitizeError::MalformedResource {
                        kind: kind.0,
                        reason: "rewritten TextRes exceeds MAX_TEXT_RES_BYTES",
                    });
                }
                let new_padded = pad4_checked(bytes.len()).ok_or(SanitizeError::MalformedResource {
                    kind: kind.0,
                    reason: "rewritten TextRes length overflow",
                })?;
                let mut out = Vec::with_capacity(4 + new_padded);
                out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
                out.extend_from_slice(bytes);
                out.resize(4 + new_padded, 0);
                Ok(Some(out))
            }
        }
    }

    pub(super) fn scan_release_resources(
        &mut self,
        count: u32,
        body: &[u8],
        mut pos: usize,
    ) -> Result<(), SanitizeError> {
        for _ in 0..count {
            let id = read_u32(body, &mut pos)?;
            self.font_family_text_res_ids.remove(&id);
            self.unsafe_font_family_text_res_ids.remove(&id);
        }
        if pos != body.len() {
            return Err(WireError::TrailingBytes.into());
        }
        Ok(())
    }

    pub(super) fn prescan_font_family_refs(
        &mut self,
        frame: &[u8],
        op_count: u32,
    ) -> Result<(), SanitizeError> {
        self.frame_font_family_ids.clear();
        self.frame_redefined_text_res_ids.clear();
        let mut typo_info: Option<(u8, u8)> = self
            .wire_tables
            .iter()
            .enumerate()
            .find_map(|(slot, info)| {
                (info.key == Typography::DESC.key).then_some((slot as u8, info.words))
            });
        let ff_word = usize::from(Typography::FONT_FAMILY.word());
        let ff_bit = 1u32 << ff_word;
        let mut cursor = HEADER_WORDS * 4;
        for _ in 0..op_count {
            let head = read_u32(frame, &mut cursor)?;
            let payload_bytes = (read_u32(frame, &mut cursor)? as usize)
                .checked_mul(4)
                .ok_or(WireError::Truncated)?;
            let payload_end = cursor.checked_add(payload_bytes).ok_or(WireError::Truncated)?;
            let body = frame.get(cursor..payload_end).ok_or(WireError::Truncated)?;
            cursor = payload_end;
            let op = Op::try_from_u8(head as u8).ok_or(WireError::UnknownOp(head as u8))?;
            let table_slot = (head >> 8) as u8;
            let inline_count = head >> 16;
            let mut pos = 0usize;
            let count = if inline_count != 0xFFFF {
                inline_count
            } else {
                read_u32(body, &mut pos)?
            };
            match op {
                Op::DeclareTables => {
                    for _ in 0..count {
                        let key = Key64::from_halves(read_u32(body, &mut pos)?, read_u32(body, &mut pos)?);
                        skip_bytes(body, &mut pos, 8)?;
                        let packed = read_u32(body, &mut pos)?;
                        let wire_slot = packed as u8;
                        let words = (packed >> 24) as usize;
                        skip_bytes(body, &mut pos, 12)?;
                        skip_bytes(body, &mut pos, words.checked_mul(4).ok_or(WireError::Truncated)?)?;
                        skip_padded(body, &mut pos, words)?;
                        let name_len = read_u32(body, &mut pos)? as usize;
                        skip_padded(body, &mut pos, name_len)?;
                        if key == Typography::DESC.key {
                            typo_info = Some((wire_slot, words as u8));
                        }
                    }
                }
                Op::DefineResources => {
                    for _ in 0..count {
                        let id = read_u32(body, &mut pos)?;
                        let kind = Key64::from_halves(read_u32(body, &mut pos)?, read_u32(body, &mut pos)?);
                        let _flags = read_u32(body, &mut pos)?;
                        let child_bytes = (read_u32(body, &mut pos)? as usize)
                            .checked_mul(4)
                            .ok_or(WireError::Truncated)?;
                        skip_bytes(body, &mut pos, child_bytes)?;
                        let blob_len = read_u32(body, &mut pos)? as usize;
                        let blob_start = pos;
                        skip_bytes(body, &mut pos, blob_len)?;
                        let blob = &body[blob_start..pos];
                        if kind == TextRes::KIND {
                            self.frame_redefined_text_res_ids.push(id);
                        } else {
                            collect_patch_font_family_ids(
                                kind,
                                blob,
                                &mut self.frame_font_family_ids,
                            )?;
                        }
                    }
                }
                Op::Patch => {
                    if let Some((t_slot, t_words)) = typo_info
                        && table_slot == t_slot
                    {
                        let words = u32::from(t_words);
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
                                let val = read_u32(body, &mut pos)?;
                                if (mask & ff_bit) != 0 && bit_idx == ff_word && val != 0 {
                                    self.frame_font_family_ids.push(val);
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        for &id in &self.frame_font_family_ids {
            if !self.frame_redefined_text_res_ids.contains(&id)
                && self.unsafe_font_family_text_res_ids.contains(&id)
            {
                return Err(SanitizeError::ForbiddenUri {
                    context: "nv.typography.font_family",
                    reason: "TextRes referenced as font_family failed font-family sanitization"
                        .into(),
                });
            }
        }
        Ok(())
    }
}

fn collect_patch_font_family_ids(
    kind: Key64,
    blob: &[u8],
    out: &mut Vec<u32>,
) -> Result<(), SanitizeError> {
    const MAX_RULE_WORDS: usize = 64 * 1024;
    let mut push_patch = |patch: RowPatchView<'_>| {
        if let Some(id) = patch.get_res_id(Typography::FONT_FAMILY)
            && !id.is_none()
        {
            out.push(id.raw());
        }
    };
    if kind == RowPatch::KIND {
        let ok = ValidatedWords::<RowPatch>::with_le_bytes(blob, MAX_RULE_WORDS, |w| {
            push_patch(RowPatch::view(w));
        })
        .is_some();
        if !ok {
            return Err(SanitizeError::MalformedResource {
                kind: kind.0,
                reason: "malformed or oversized RowPatch resource",
            });
        }
    } else if kind == StyleRules::KIND {
        let ok = ValidatedWords::<StyleRules>::with_le_bytes(blob, MAX_RULE_WORDS, |w| {
            for rv in StyleRules::view(w).iter() {
                push_patch(rv.patch);
            }
        })
        .is_some();
        if !ok {
            return Err(SanitizeError::MalformedResource {
                kind: kind.0,
                reason: "malformed or oversized StyleRules resource",
            });
        }
    }
    Ok(())
}
