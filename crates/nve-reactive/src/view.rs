//! Compiled templates, views and child lists.
//!
//! A `View` is a list of [`Part`]s: static node ids or *regions* (an `if`, a keyed `for`, a
//! dynamic child) whose node list changes at runtime. A parent element whose children include a
//! region keeps a [`ParentSlot`]; when any region below it changes, the parent's full child list is
//! re-flattened and written as one `SetChildren` at the end of the frame (NVE's `SetChildren`
//! replaces the whole list, so hosts do the minimal move planning, e.g. the web host's LIS).

use nve_abi::codec::Opcode;

use crate::rt::{with_rt, Id, Owned, Rt};

/// A `view!` template: pre-encoded CommandBuffer ops with local node ids `0..nodes`.
///
/// `bytes[..emit]` is copied into the frame per instance; `bytes[emit..]` holds the static base
/// payloads (`[opcode, payload]` records) that dynamic style slots patch.
pub struct Template {
    pub id: u64,
    pub nodes: u32,
    pub emit: u32,
    pub bytes: &'static [u8],
}

const REGION_BIT: u32 = 1 << 31;

/// A static node id or a region id (high bit set).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part(pub(crate) u32);

impl Part {
    #[inline]
    pub fn node(id: u32) -> Self {
        Part(id)
    }
    #[inline]
    pub(crate) fn region(id: Id) -> Self {
        Part(id | REGION_BIT)
    }
    #[inline]
    fn as_region(self) -> Option<Id> {
        (self.0 & REGION_BIT != 0).then_some(self.0 & !REGION_BIT)
    }
}

/// The output of `view!`: the root parts of one or more instantiated templates.
#[derive(Debug, Default)]
pub struct View(pub(crate) Vec<Part>);

impl View {
    pub fn empty() -> Self {
        View(Vec::new())
    }
    pub fn from_parts(parts: Vec<Part>) -> Self {
        View(parts)
    }
    pub fn parts(&self) -> &[Part] {
        &self.0
    }
}

/// Where a region reports changes: a parent slot or an enclosing region.
#[derive(Clone, Copy)]
pub(crate) enum Up {
    None,
    Parent(Id),
    Region(Id),
}

pub(crate) struct ParentSlot {
    pub node: u32,
    pub surface: u16,
    pub parts: Vec<Part>,
    pub dirty: bool,
}

pub(crate) struct RegionSlot {
    pub parts: Vec<Part>,
    pub up: Up,
}

/// Instantiates a template into the current surface frame and returns its base node id.
#[doc(hidden)]
pub fn instantiate(t: &'static Template) -> u32 {
    with_rt(|rt| {
        let base = rt.next_node;
        rt.next_node += t.nodes;
        #[cfg(feature = "dev")]
        {
            let owner = rt.owner;
            rt.hot.track(t, base, owner);
            let (bytes, emit) = rt.hot.bytes(t);
            let frame = rt.frames[rt.scopes.get(owner).map_or(0, |s| s.surface) as usize].as_mut().unwrap();
            frame.fragment(&bytes[..emit], base, false);
        }
        #[cfg(not(feature = "dev"))]
        rt.frame().fragment(&t.bytes[..t.emit as usize], base, false);
        rt.own(Owned::Nodes(base, t.nodes));
        base
    })
}

/// Reads base payload record `rec` of `t` (after hot patches) into `out`.
pub(crate) fn base_record(t: &'static Template, rec: u8, out: &mut [u8]) {
    with_rt(|rt| {
        #[cfg(feature = "dev")]
        let (bytes, emit) = rt.hot.bytes(t);
        #[cfg(not(feature = "dev"))]
        let (bytes, emit) = {
            let _ = &rt;
            (t.bytes, t.emit as usize)
        };
        let mut i = emit;
        for _ in 0..rec {
            i += 1 + if bytes[i] == Opcode::SetStyle as u8 { crate::frame::STYLE_LEN } else { crate::frame::LAYOUT_LEN };
        }
        out.copy_from_slice(&bytes[i + 1..i + 1 + out.len()]);
    })
}

impl Rt {
    fn link_up(&mut self, parts: &[Part], up: Up) {
        for p in parts {
            if let Some(r) = p.as_region()
                && let Some(slot) = self.regions.get_mut(r)
            {
                slot.up = up;
            }
        }
    }

    fn mark_dirty(&mut self, mut up: Up) {
        loop {
            match up {
                Up::None => return,
                Up::Region(r) => match self.regions.get(r) {
                    Some(slot) => up = slot.up,
                    None => return,
                },
                Up::Parent(p) => {
                    if let Some(slot) = self.parents.get_mut(p)
                        && !slot.dirty
                    {
                        slot.dirty = true;
                        self.dirty_parents.push(p);
                    }
                    return;
                }
            }
        }
    }

    fn flatten(&self, parts: &[Part], out: &mut Vec<u32>) {
        for &p in parts {
            match p.as_region() {
                Some(r) => {
                    if let Some(slot) = self.regions.get(r) {
                        self.flatten(&slot.parts, out);
                    }
                }
                None => out.push(p.0),
            }
        }
    }
}

/// Registers a parent element whose child list contains regions or embedded views.
#[doc(hidden)]
pub fn children(node: u32, parts: Vec<Part>) {
    with_rt(|rt| {
        let surface = rt.surface();
        let (id, _) = rt.parents.insert(ParentSlot { node, surface, parts: Vec::new(), dirty: false });
        rt.link_up(&parts, Up::Parent(id));
        rt.parents.get_mut(id).unwrap().parts = parts;
        rt.own(Owned::Parent(id));
        rt.mark_dirty(Up::Parent(id));
    });
}

pub(crate) fn new_region() -> Id {
    with_rt(|rt| {
        let (id, _) = rt.regions.insert(RegionSlot { parts: Vec::new(), up: Up::None });
        rt.own(Owned::Region(id));
        id
    })
}

pub(crate) fn set_region(id: Id, parts: Vec<Part>) {
    with_rt(|rt| {
        rt.link_up(&parts, Up::Region(id));
        let Some(slot) = rt.regions.get_mut(id) else { return };
        if slot.parts == parts {
            return;
        }
        slot.parts = parts;
        let up = slot.up;
        rt.mark_dirty(up);
    });
}

/// Writes one `SetChildren` per parent whose regions changed this frame.
pub(crate) fn write_dirty_parents() {
    with_rt(|rt| {
        let dirty = std::mem::take(&mut rt.dirty_parents);
        let mut ids = Vec::new();
        for p in dirty {
            let Some(slot) = rt.parents.get_mut(p) else { continue };
            slot.dirty = false;
            let (node, surface) = (slot.node, slot.surface as usize);
            ids.clear();
            rt.flatten(&rt.parents.get(p).unwrap().parts, &mut ids);
            if let Some(f) = rt.frames.get_mut(surface).and_then(Option::as_mut) {
                f.children(node, &ids);
            }
        }
    });
}

/// Values usable as a `{child}` in `view!`: a `View` is embedded as is, a closure returning a
/// `View` becomes a dynamic region rebuilt when the signals it read change.
pub trait IntoChild {
    fn into_child(self) -> View;
}

impl IntoChild for View {
    fn into_child(self) -> View {
        self
    }
}

impl<F: FnMut() -> View + 'static> IntoChild for F {
    fn into_child(self) -> View {
        crate::control::dynamic(self)
    }
}
