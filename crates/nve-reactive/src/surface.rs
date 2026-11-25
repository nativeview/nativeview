//! A mounted root: owns the root scope and the surface's frame writer. `render` runs the queued
//! effects and returns one complete `NVE1` CommandBuffer.

use nve_abi::ROOT_NODE_ID;

use crate::frame::Frame;
use crate::rt::{with_rt, Id, NONE};
use crate::signal::flush;
use crate::view::{children, View};

pub struct Surface {
    index: u16,
    surface_id: u32,
    scope: Id,
    out: Frame,
}

impl Surface {
    /// Mounts `app` under the host root node. Frame 0's ops are written by the first `render`.
    pub fn new(surface_id: u32, app: impl FnOnce() -> View) -> Self {
        let index = with_rt(|rt| {
            let index = match rt.frames.iter().position(Option::is_none) {
                Some(i) => i,
                None => {
                    rt.frames.push(None);
                    rt.frames.len() - 1
                }
            };
            rt.frames[index] = Some(Frame::new(surface_id));
            index as u16
        });
        let mut s = Self { index, surface_id, scope: NONE, out: Frame::new(surface_id) };
        s.remount(app);
        s
    }

    /// Disposes the current tree (its `RemoveNode`s go into this surface's next frame) and mounts
    /// `app` again, e.g. after `restore` staged Tier-2 state.
    pub fn remount(&mut self, app: impl FnOnce() -> View) {
        let prev = with_rt(|rt| {
            rt.dispose_scope(self.scope);
            let prev = std::mem::replace(&mut rt.owner, NONE);
            self.scope = rt.new_scope(self.index);
            rt.owner = self.scope;
            prev
        });
        let view = app();
        children(ROOT_NODE_ID, view.0);
        with_rt(|rt| rt.owner = prev);
    }

    /// Runs pending effects and returns this surface's CommandBuffer for `frame_id`.
    pub fn render(&mut self, frame_id: u64) -> &[u8] {
        flush();
        with_rt(|rt| {
            let live = rt.frames[self.index as usize].as_mut().unwrap();
            std::mem::swap(live, &mut self.out);
            live.reset(self.surface_id);
        });
        self.out.finish(frame_id)
    }

    /// `true` when the next `render` would carry ops (or effects are queued).
    pub fn is_dirty(&self) -> bool {
        with_rt(|rt| !rt.queue.is_empty() || !rt.dirty_parents.is_empty() || rt.frames[self.index as usize].as_ref().is_some_and(Frame::has_ops))
    }

    /// Decodes an EventRing and runs the matching handlers.
    pub fn dispatch(&mut self, ring: &[u8]) -> bool {
        crate::event::dispatch_ring(ring)
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        with_rt(|rt| {
            rt.dispose_scope(self.scope);
            rt.frames[self.index as usize] = None;
        });
    }
}
