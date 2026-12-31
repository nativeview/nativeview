//! Scroll entry points: by a delta, and to the place that a native scroller has brought a container to.

use nativeview_abi::{NodeId, NvRuntimeHandle};

use super::{with_runtime, write_opt};
use crate::builder::RuntimeError;
use crate::surface::SurfaceRuntime;

/// Runs `scroll` for the container `node_id` and writes where the runtime has it now.
///
/// # Safety
/// `out_x` and `out_y` are null or valid for a write.
unsafe fn scrolled(
    op: &'static str,
    handle: NvRuntimeHandle,
    node_id: NodeId,
    (out_x, out_y): (*mut f32, *mut f32),
    scroll: impl FnOnce(&SurfaceRuntime, NodeId) -> Result<(f32, f32), RuntimeError>,
) -> i32 {
    with_runtime(op, handle, |rt| {
        let node_id = NodeId::from_raw(node_id.raw())
            .ok_or(RuntimeError::InvalidArg("scroll target node id is null"))?;
        let (x, y) = scroll(rt, node_id)?;
        // SAFETY: Forwarded caller contract.
        unsafe {
            write_opt(out_x, x);
            write_opt(out_y, y);
        }
        Ok(())
    })
}

pub(super) unsafe extern "C" fn rt_scroll_by(
    handle: NvRuntimeHandle,
    node_id: NodeId,
    dx: f32,
    dy: f32,
    out_x: *mut f32,
    out_y: *mut f32,
) -> i32 {
    // SAFETY: The ABI contract of `scroll_by` for both out pointers.
    unsafe {
        scrolled("nv_runtime::scroll_by", handle, node_id, (out_x, out_y), |rt, id| {
            rt.scroll_by_shared(id, dx, dy)
        })
    }
}

pub(super) unsafe extern "C" fn rt_scroll_to(
    handle: NvRuntimeHandle,
    node_id: NodeId,
    x: f32,
    y: f32,
    out_x: *mut f32,
    out_y: *mut f32,
) -> i32 {
    // SAFETY: The ABI contract of `scroll_to` for both out pointers.
    unsafe {
        scrolled("nv_runtime::scroll_to", handle, node_id, (out_x, out_y), |rt, id| {
            rt.scroll_to_shared(id, x, y)
        })
    }
}
