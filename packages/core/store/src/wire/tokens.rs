//! `NV02` `Op::SyncTokens` encoder and decoder helpers for [`crate::TokenTable`] replication
//! (root/scoped semantic palettes, node scope anchors, per-node [`SemanticColorBindings`], and
//! single-frame `suppress_transitions`).

use nativeview_abi::ColorRgba;

use crate::changes::ChangeSet;
use crate::id::NodeId;
use crate::store::NodeStore;
use crate::tokens::{
    sanitize_theme_attr_id, SemanticColorBindings, SemanticColorSlot, TokenPalette, TokenPaletteId,
    MAX_THEME_ATTR_ID_LEN, SEMANTIC_COLOR_COUNT,
};
use crate::tx::Transaction;

use super::budget::SessionBudget;
use super::{
    pad4, pad4_checked, Op, WireError, MAX_WIRE_PALETTE_ID, TOKEN_SUB_BINDINGS,
    TOKEN_SUB_NODE_SCOPES, TOKEN_SUB_PALETTES, TOKEN_SUB_SUPPRESS_TRANSITIONS,
};

const PALETTE_FLAG_LIVE: u32 = 1 << 0;
const PALETTE_FLAG_HAS_PARENT: u32 = 1 << 1;

#[inline]
fn pack_rgba(c: ColorRgba) -> u32 {
    u32::from_le_bytes([c.r, c.g, c.b, c.a])
}

#[inline]
fn unpack_rgba(raw: u32) -> ColorRgba {
    let [r, g, b, a] = raw.to_le_bytes();
    ColorRgba { r, g, b, a }
}

fn emit_op_header(out: &mut Vec<u8>, sub_op: u8, count: u32) -> usize {
    let op_start = out.len();
    let inline = if count < 0xFFFF { count } else { 0xFFFF };
    let head = Op::SyncTokens as u32 | ((sub_op as u32) << 8) | (inline << 16);
    out.extend_from_slice(&head.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    if count >= 0xFFFF {
        out.extend_from_slice(&count.to_le_bytes());
    }
    op_start
}

fn finish_op(out: &mut Vec<u8>, op_start: usize, ops: &mut u32) {
    let words = ((out.len() - op_start) / 4 - 2) as u32;
    out[op_start + 4..op_start + 8].copy_from_slice(&words.to_le_bytes());
    *ops += 1;
}

fn encode_palette_entry(out: &mut Vec<u8>, p: &TokenPalette) {
    let attr_bytes = if p.live { p.attr_id.as_bytes() } else { &[] };
    let attr_len = attr_bytes.len().min(MAX_THEME_ATTR_ID_LEN);
    let mut meta = (attr_len as u32) << 8;
    if p.live {
        meta |= PALETTE_FLAG_LIVE;
    }
    if p.parent.is_some() {
        meta |= PALETTE_FLAG_HAS_PARENT;
    }
    out.extend_from_slice(&p.id.raw().to_le_bytes());
    out.extend_from_slice(&meta.to_le_bytes());
    out.extend_from_slice(&p.parent.map_or(0u32, TokenPaletteId::raw).to_le_bytes());
    if p.live {
        for &c in &p.colors {
            out.extend_from_slice(&pack_rgba(c).to_le_bytes());
        }
        if attr_len > 0 {
            out.extend_from_slice(&attr_bytes[..attr_len]);
            out.resize(pad4(out.len()), 0);
        }
    }
}

/// Emits zero or more `Op::SyncTokens` records into `out` when `TokenTable` state or
/// `suppress_transitions` changed since the encoder's last frame (0 bytes and 0 allocs in steady
/// state when unchanged).
#[allow(clippy::too_many_arguments)]
pub(super) fn encode_tokens(
    store: &NodeStore,
    changes: &ChangeSet,
    last_token_epoch: &mut u64,
    last_token_scope_epoch: &mut u64,
    bindings_scratch: &mut Vec<NodeId>,
    out: &mut Vec<u8>,
    ops: &mut u32,
) {
    let tokens = store.tokens();

    let cur_epoch = tokens.epoch();
    if cur_epoch != *last_token_epoch {
        let since = *last_token_epoch;
        let root_emit = tokens
            .root_palette()
            .filter(|p| since == 0 || p.epoch > since);
        let scoped_count = tokens
            .scoped_palettes_raw()
            .iter()
            .filter(|p| (since == 0 && p.live) || (since != 0 && p.epoch > since))
            .count();
        let total = usize::from(root_emit.is_some()) + scoped_count;
        if total > 0 {
            let op_start = emit_op_header(out, TOKEN_SUB_PALETTES, total as u32);
            if let Some(root) = root_emit {
                encode_palette_entry(out, root);
            }
            for p in tokens.scoped_palettes_raw() {
                if (since == 0 && p.live) || (since != 0 && p.epoch > since) {
                    encode_palette_entry(out, p);
                }
            }
            finish_op(out, op_start, ops);
        }
        *last_token_epoch = cur_epoch;
    }

    let cur_scope_epoch = tokens.scope_epoch();
    if cur_scope_epoch != *last_token_scope_epoch {
        let count = tokens
            .iter_node_scopes()
            .filter(|&(id, _)| store.is_live(id))
            .count();
        let op_start = emit_op_header(out, TOKEN_SUB_NODE_SCOPES, count as u32);
        for (id, pid) in tokens.iter_node_scopes() {
            if store.is_live(id) {
                out.extend_from_slice(&id.raw().to_le_bytes());
                out.extend_from_slice(&pid.raw().to_le_bytes());
            }
        }
        finish_op(out, op_start, ops);
        *last_token_scope_epoch = cur_scope_epoch;
    }

    if !changes.token_bindings_dirty.is_empty() {
        bindings_scratch.clear();
        for &id in &changes.token_bindings_dirty {
            if store.is_live(id) {
                bindings_scratch.push(id);
            }
        }
        if !bindings_scratch.is_empty() {
            bindings_scratch.sort_unstable_by_key(|id| id.raw());
            bindings_scratch.dedup();
            let op_start = emit_op_header(out, TOKEN_SUB_BINDINGS, bindings_scratch.len() as u32);
            for &id in bindings_scratch.iter() {
                let b = tokens.bindings(id).unwrap_or(SemanticColorBindings::EMPTY);
                let w0 = u32::from(b.background.raw()) | (u32::from(b.text_color.raw()) << 16);
                let w1 = u32::from(b.border_color.raw()) | (u32::from(b.outline_color.raw()) << 16);
                out.extend_from_slice(&id.raw().to_le_bytes());
                out.extend_from_slice(&w0.to_le_bytes());
                out.extend_from_slice(&w1.to_le_bytes());
            }
            finish_op(out, op_start, ops);
        }
    }

    if changes.suppress_transitions {
        let op_start = emit_op_header(out, TOKEN_SUB_SUPPRESS_TRANSITIONS, 0);
        finish_op(out, op_start, ops);
    }
}

struct BodyReader<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> BodyReader<'a> {
    #[inline]
    fn remaining(&self) -> usize {
        self.b.len().saturating_sub(self.at)
    }

    #[inline]
    fn u32(&mut self) -> Result<u32, WireError> {
        let end = self.at.checked_add(4).ok_or(WireError::Truncated)?;
        let s = self.b.get(self.at..end).ok_or(WireError::Truncated)?;
        self.at = end;
        Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }

    fn bytes(&mut self, len: usize) -> Result<&'a [u8], WireError> {
        let end = self.at.checked_add(len).ok_or(WireError::Truncated)?;
        let next = pad4_checked(end).ok_or(WireError::Truncated)?;
        if next > self.b.len() {
            return Err(WireError::Truncated);
        }
        let s = &self.b[self.at..end];
        self.at = next;
        Ok(s)
    }
}

/// Decodes and applies one `Op::SyncTokens` record onto `tx` with strict bounds, slot, and
/// session-budget validation. Returns the number of payload bytes consumed from `body`.
pub(super) fn decode_tokens(
    tx: &mut Transaction<'_>,
    sub_op: u8,
    count: u32,
    body: &[u8],
    scopes_scratch: &mut Vec<(NodeId, TokenPaletteId)>,
    budget: &mut SessionBudget,
) -> Result<usize, WireError> {
    let mut r = BodyReader { b: body, at: 0 };
    match sub_op {
        TOKEN_SUB_PALETTES => {
            if (count as usize) > r.remaining() / 12 {
                return Err(WireError::Truncated);
            }
            for _ in 0..count {
                let raw_id = r.u32()?;
                let meta = r.u32()?;
                let raw_parent = r.u32()?;
                if raw_id > MAX_WIRE_PALETTE_ID {
                    return Err(WireError::InvalidTokens);
                }
                if (meta & !((0xFFu32 << 8) | PALETTE_FLAG_LIVE | PALETTE_FLAG_HAS_PARENT)) != 0 {
                    return Err(WireError::InvalidTokens);
                }
                let live = (meta & PALETTE_FLAG_LIVE) != 0;
                let has_parent = (meta & PALETTE_FLAG_HAS_PARENT) != 0;
                let attr_len = ((meta >> 8) & 0xFF) as usize;
                if attr_len > MAX_THEME_ATTR_ID_LEN {
                    return Err(WireError::InvalidTokens);
                }
                if (raw_id == 0 && (has_parent || attr_len != 0))
                    || (!has_parent && raw_parent != 0)
                    || (has_parent && (raw_parent > MAX_WIRE_PALETTE_ID || raw_parent == raw_id))
                {
                    return Err(WireError::InvalidTokens);
                }
                let parent = has_parent.then_some(TokenPaletteId(raw_parent));
                let (colors, attr_id) = if live {
                    if r.remaining() < SEMANTIC_COLOR_COUNT * 4 {
                        return Err(WireError::Truncated);
                    }
                    let mut cols = [ColorRgba::TRANSPARENT; SEMANTIC_COLOR_COUNT];
                    for c in &mut cols {
                        *c = unpack_rgba(r.u32()?);
                    }
                    let attr = if attr_len > 0 {
                        let raw_str = core::str::from_utf8(r.bytes(attr_len)?)
                            .map_err(|_| WireError::InvalidUtf8)?;
                        sanitize_theme_attr_id(raw_str).ok_or(WireError::InvalidTokens)?
                    } else {
                        String::new()
                    };
                    (Some(cols), attr)
                } else {
                    if attr_len != 0 {
                        return Err(WireError::InvalidTokens);
                    }
                    (None, String::new())
                };
                if raw_id > 0 {
                    let cur_len = tx.store().tokens().scoped_palettes_raw().len();
                    let need_len = raw_id as usize;
                    if need_len > cur_len {
                        let extra_bytes = (need_len - cur_len)
                            .checked_mul(size_of::<TokenPalette>())
                            .ok_or(WireError::Budget)?;
                        budget.charge(extra_bytes)?;
                    }
                }
                tx.sync_token_palette_replica(TokenPaletteId(raw_id), parent, colors, attr_id, live);
            }
        }
        TOKEN_SUB_NODE_SCOPES => {
            if (count as usize) > r.remaining() / 8 {
                return Err(WireError::Truncated);
            }
            let n = count as usize;
            if n > tx.store().capacity().saturating_sub(1) || n > tx.store().live_count() {
                return Err(WireError::InvalidTokens);
            }
            scopes_scratch.clear();
            if scopes_scratch.capacity() < n {
                scopes_scratch
                    .try_reserve(n)
                    .map_err(|_| WireError::Alloc)?;
            }
            for _ in 0..count {
                let id = NodeId::from_raw_or_null(r.u32()?);
                let pid = r.u32()?;
                if !tx.store().is_live(id) {
                    return Err(WireError::DeadNode(id.raw()));
                }
                if pid == 0 || pid > MAX_WIRE_PALETTE_ID {
                    return Err(WireError::InvalidTokens);
                }
                scopes_scratch.push((id, TokenPaletteId(pid)));
            }
            if scopes_scratch.len() > 1 {
                scopes_scratch.sort_unstable_by_key(|&(id, _)| id.raw());
                if scopes_scratch.windows(2).any(|w| w[0].0 == w[1].0) {
                    return Err(WireError::InvalidTokens);
                }
            }
            tx.replace_node_token_scopes_replica(scopes_scratch);
        }
        TOKEN_SUB_BINDINGS => {
            if (count as usize) > r.remaining() / 12 {
                return Err(WireError::Truncated);
            }
            for _ in 0..count {
                let id = NodeId::from_raw_or_null(r.u32()?);
                let w0 = r.u32()?;
                let w1 = r.u32()?;
                if !tx.store().is_live(id) {
                    return Err(WireError::DeadNode(id.raw()));
                }
                let bg = SemanticColorSlot::from_raw((w0 & 0xFFFF) as u16)
                    .ok_or(WireError::InvalidTokens)?;
                let text = SemanticColorSlot::from_raw((w0 >> 16) as u16)
                    .ok_or(WireError::InvalidTokens)?;
                let border = SemanticColorSlot::from_raw((w1 & 0xFFFF) as u16)
                    .ok_or(WireError::InvalidTokens)?;
                let outline = SemanticColorSlot::from_raw((w1 >> 16) as u16)
                    .ok_or(WireError::InvalidTokens)?;
                tx.set_semantic_colors(
                    id,
                    SemanticColorBindings {
                        background: bg,
                        text_color: text,
                        border_color: border,
                        outline_color: outline,
                    },
                );
            }
        }
        TOKEN_SUB_SUPPRESS_TRANSITIONS => {
            if count != 0 {
                return Err(WireError::InvalidTokens);
            }
            tx.suppress_transitions();
        }
        _ => return Err(WireError::InvalidTokens),
    }
    Ok(r.at)
}
