//! Zero-allocation `NVE1` CommandBuffer writer (same wire format as
//! `nve_abi::CommandBufferBuilder`, decoded by every host unchanged).
//!
//! Static template parts arrive pre-encoded by the `view!` compiler (node ids local, `0..n`);
//! [`Frame::fragment`] copies them and relocates ids by the instance base. Only dynamic slots are
//! encoded at runtime.

use nve_abi::codec::{Opcode, HEADER_SIZE, NVE_ABI_MAGIC, NVE_ABI_VERSION};

pub(crate) const STYLE_LEN: usize = 32;
pub(crate) const LAYOUT_LEN: usize = 77;

pub(crate) struct Frame {
    pub buf: Vec<u8>,
    ops: u32,
}

#[inline]
fn rd16(b: &[u8], i: usize) -> usize {
    u16::from_le_bytes([b[i], b[i + 1]]) as usize
}
#[inline]
pub(crate) fn rd32(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}

/// Total byte length of the op starting at `b[i]`.
pub(crate) fn op_len(b: &[u8], i: usize) -> usize {
    const CREATE: u8 = Opcode::CreateNode as u8;
    const CHILDREN: u8 = Opcode::SetChildren as u8;
    const TEXT: u8 = Opcode::SetText as u8;
    const LAYOUT: u8 = Opcode::SetLayout as u8;
    const STYLE: u8 = Opcode::SetStyle as u8;
    const RAW: u8 = Opcode::SetRawProp as u8;
    const MASK: u8 = Opcode::SetEventMask as u8;
    const REMOVE: u8 = Opcode::RemoveNode as u8;
    match b[i] {
        CREATE => 9 + rd16(b, i + 7),
        REMOVE => 5,
        CHILDREN => 9 + 4 * rd32(b, i + 5) as usize,
        TEXT => 9 + rd32(b, i + 5) as usize,
        LAYOUT => 5 + LAYOUT_LEN,
        STYLE => 5 + STYLE_LEN,
        RAW => {
            let k = i + 7 + rd16(b, i + 5);
            k - i + 1 + match b[k] {
                0 => 0,
                1 => 1,
                2 | 3 => 8,
                _ => 4 + rd32(b, k + 1) as usize,
            }
        }
        MASK => 13,
        _ => 2,
    }
}

impl Frame {
    pub fn new(surface_id: u32) -> Self {
        let mut f = Self { buf: Vec::with_capacity(1024), ops: 0 };
        f.reset(surface_id);
        f
    }

    pub fn reset(&mut self, surface_id: u32) {
        self.buf.clear();
        self.ops = 0;
        self.buf.extend_from_slice(&NVE_ABI_MAGIC.to_le_bytes());
        self.buf.extend_from_slice(&NVE_ABI_VERSION.to_le_bytes());
        self.buf.extend_from_slice(&[0, 0]);
        self.buf.extend_from_slice(&surface_id.to_le_bytes());
        self.buf.extend_from_slice(&[0; 12]);
        debug_assert_eq!(self.buf.len(), HEADER_SIZE);
    }

    #[inline]
    fn u32(&mut self, v: u32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    #[inline]
    fn op(&mut self, op: Opcode, node: u32) {
        self.buf.push(op as u8);
        self.u32(node);
        self.ops += 1;
    }

    pub fn text(&mut self, node: u32, s: &str) {
        self.op(Opcode::SetText, node);
        self.u32(s.len() as u32);
        self.buf.extend_from_slice(s.as_bytes());
    }

    pub fn children(&mut self, parent: u32, ids: &[u32]) {
        self.op(Opcode::SetChildren, parent);
        self.u32(ids.len() as u32);
        for &id in ids {
            self.u32(id);
        }
    }

    pub fn remove(&mut self, node: u32) {
        self.op(Opcode::RemoveNode, node);
    }

    /// `SetRawProp` with a UTF-8 string value (tag 4).
    pub fn raw_str(&mut self, node: u32, key: &str, val: &str) {
        self.op(Opcode::SetRawProp, node);
        self.buf.extend_from_slice(&(key.len() as u16).to_le_bytes());
        self.buf.extend_from_slice(key.as_bytes());
        self.buf.push(4);
        self.u32(val.len() as u32);
        self.buf.extend_from_slice(val.as_bytes());
    }

    /// `SetStyle` / `SetLayout` with a pre-encoded payload.
    pub fn payload(&mut self, op: Opcode, node: u32, payload: &[u8]) {
        self.op(op, node);
        self.buf.extend_from_slice(payload);
    }

    /// Appends a compiled template fragment, relocating local node ids by `base`.
    /// With `sets_only`, `CreateNode`/`SetChildren` are skipped (Tier-1 hot patch of live nodes).
    pub fn fragment(&mut self, f: &[u8], base: u32, sets_only: bool) {
        let mut i = 0;
        while i < f.len() {
            let len = op_len(f, i);
            let code = f[i];
            let structural = code == Opcode::CreateNode as u8 || code == Opcode::SetChildren as u8;
            if !(sets_only && structural) {
                let at = self.buf.len();
                self.buf.extend_from_slice(&f[i..i + len]);
                relocate(&mut self.buf[at + 1..at + 5], base);
                if code == Opcode::SetChildren as u8 {
                    let n = rd32(f, i + 5) as usize;
                    for k in 0..n {
                        let o = at + 9 + 4 * k;
                        relocate(&mut self.buf[o..o + 4], base);
                    }
                }
                self.ops += 1;
            }
            i += len;
        }
    }

    pub fn has_ops(&self) -> bool {
        self.ops != 0
    }

    /// Appends `Commit`, patches frame id + op count and returns the finished buffer.
    pub fn finish(&mut self, frame_id: u64) -> &[u8] {
        self.buf.extend_from_slice(&[Opcode::Commit as u8, 0]);
        self.ops += 1;
        self.buf[12..20].copy_from_slice(&frame_id.to_le_bytes());
        self.buf[20..24].copy_from_slice(&self.ops.to_le_bytes());
        &self.buf
    }
}

#[inline]
fn relocate(b: &mut [u8], base: u32) {
    let v = u32::from_le_bytes([b[0], b[1], b[2], b[3]]) + base;
    b.copy_from_slice(&v.to_le_bytes());
}
