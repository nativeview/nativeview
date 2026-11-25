//! Tier-1 hot patching onto the template table (feature `dev`).
//!
//! The dev server recompiles the edited `view!` with `nve-view-compiler` (the same compiler the
//! macro runs) and ships `(template id, bytes)`. A patch is accepted when its structural ops
//! (`CreateNode`, `SetChildren`) are byte-identical to the live template: then only static props,
//! static text and the base payloads of dynamic style slots changed. Every live instance gets the
//! new static ops relocated into its surface frame, its effects re-run (style slots re-read their
//! base), and later instances use the new bytes. Anything structural needs a Tier-2 reload.

use nve_abi::codec::Opcode;

use crate::frame::op_len;
use crate::rt::{with_rt, Id, Owned};
use crate::view::Template;

pub(crate) struct Registry {
    known: Vec<&'static Template>,
    overrides: Vec<(u64, Vec<u8>, usize)>,
    instances: Vec<(&'static Template, u32, Id)>,
}

impl Registry {
    pub const fn new() -> Self {
        Self { known: Vec::new(), overrides: Vec::new(), instances: Vec::new() }
    }

    pub fn track(&mut self, t: &'static Template, base: u32, scope: Id) {
        if !self.known.iter().any(|k| k.id == t.id) {
            self.known.push(t);
        }
        self.instances.push((t, base, scope));
    }

    pub fn forget(&mut self, base: u32) {
        self.instances.retain(|i| i.1 != base);
    }

    /// Current bytes and emit length of `t` (patched or compiled).
    pub fn bytes(&self, t: &'static Template) -> (&[u8], usize) {
        match self.overrides.iter().find(|o| o.0 == t.id) {
            Some((_, b, e)) => (b, *e),
            None => (t.bytes, t.emit as usize),
        }
    }
}

fn structure(b: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let len = op_len(b, i);
        if b[i] == Opcode::CreateNode as u8 || b[i] == Opcode::SetChildren as u8 {
            out.push(&b[i..i + len]);
        }
        i += len;
    }
    out
}

/// Why a patch was refused (the caller falls back to a Tier-2 reload).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatchError {
    /// No template with this id was ever instantiated.
    UnknownTemplate,
    /// Node count, node kinds or child structure changed.
    Structural,
}

/// Applies a recompiled template; returns how many live instances were patched.
pub fn patch_template(id: u64, nodes: u32, emit: u32, bytes: Vec<u8>) -> Result<usize, PatchError> {
    with_rt(|rt| {
        let t = *rt.hot.known.iter().find(|t| t.id == id).ok_or(PatchError::UnknownTemplate)?;
        let emit = emit as usize;
        if nodes != t.nodes || emit > bytes.len() || structure(&bytes[..emit]) != structure(&t.bytes[..t.emit as usize]) {
            return Err(PatchError::Structural);
        }
        rt.hot.overrides.retain(|o| o.0 != id);
        rt.hot.overrides.push((id, bytes, emit));
        let live: Vec<(u32, Id)> = rt.hot.instances.iter().filter(|i| i.0.id == id).map(|i| (i.1, i.2)).collect();
        for &(base, scope) in &live {
            let Some(s) = rt.scopes.get(scope) else { continue };
            let surface = s.surface as usize;
            let effects: Vec<Id> = s.items.iter().filter_map(|o| if let Owned::Effect(e) = o { Some(*e) } else { None }).collect();
            let (b, e) = rt.hot.bytes(t);
            let patch = b[..e].to_vec();
            if let Some(f) = rt.frames.get_mut(surface).and_then(Option::as_mut) {
                f.fragment(&patch, base, true);
            }
            for e in effects {
                if let Some(slot) = rt.effs.get_mut(e)
                    && !slot.queued
                {
                    slot.queued = true;
                    rt.queue.push(e);
                }
            }
        }
        Ok(live.len())
    })
}
