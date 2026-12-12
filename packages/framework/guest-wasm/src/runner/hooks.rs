//! Host-side [`GuestOverridesTickHook`] invoking `nv_guest_collect_overrides` ONLY when
//! `has_overrides == 1` (0-alloc idle steady-state) alongside host `DeclarativeMotionTickHook`.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use nativeview_abi::{
    decode_publish_overrides_with, ColorRgba, NodeId, NvLayoutRect, NvPublishOverride,
};
use nativeview_engine::{
    AppTickHook, NodePublishOverride, PublishOverrideSink, TickDemand, TickHookWaker, TickPriority,
};
use nativeview_tables::Transform2D;

use crate::error::GuestTrapKind;

use super::calls::{GuestVm, OverrideSyncState};

/// [`AppTickHook`] registered automatically by [`super::WasmGuestApp::install_tick_hooks`].
///
/// When `has_overrides == false` (idle steady state), every method performs at most one atomic
/// load with zero heap allocations, zero mutex acquisitions, and zero WASM invocations.
pub(crate) struct GuestOverridesTickHook {
    vm: Arc<Mutex<GuestVm>>,
    sync: Arc<OverrideSyncState>,
    waker: Option<TickHookWaker>,
    overrides_scratch: Vec<NvPublishOverride>,
    settled_scratch: Vec<(NodeId, u32)>,
}

impl GuestOverridesTickHook {
    pub(crate) fn new(vm: Arc<Mutex<GuestVm>>, sync: Arc<OverrideSyncState>) -> Self {
        Self {
            vm,
            sync,
            waker: None,
            overrides_scratch: Vec::new(),
            settled_scratch: Vec::new(),
        }
    }
}

impl AppTickHook for GuestOverridesTickHook {
    const PRIORITY: TickPriority = TickPriority::MOTION;

    #[inline]
    fn demand(&self) -> TickDemand {
        if self.sync.has_overrides.load(Ordering::Acquire) {
            TickDemand::NextFrame
        } else {
            TickDemand::Idle
        }
    }

    #[inline]
    fn tick(&mut self, _dt_s: f32, now_ms: u64) -> TickDemand {
        if !self.sync.has_overrides.load(Ordering::Acquire) {
            return TickDemand::Idle;
        }
        self.sync.last_now_ms.store(now_ms, Ordering::Release);
        self.sync.publish_dirty.store(true, Ordering::Release);
        TickDemand::NextFrame
    }

    #[inline]
    fn has_publish_overrides(&self) -> bool {
        self.sync.has_overrides.load(Ordering::Acquire)
    }

    #[inline]
    fn take_publish_dirty(&mut self) -> bool {
        self.sync.publish_dirty.swap(false, Ordering::AcqRel)
    }

    fn collect_publish_overrides(&mut self, out: &mut PublishOverrideSink<'_>) {
        if !self.sync.has_overrides.load(Ordering::Acquire) {
            return;
        }
        let now_ms = self.sync.last_now_ms.load(Ordering::Acquire);
        self.overrides_scratch.clear();
        self.settled_scratch.clear();
        {
            let mut vm = self.vm.lock().unwrap_or_else(|e| e.into_inner());
            if vm.is_trapped() {
                self.sync.has_overrides.store(false, Ordering::Release);
                return;
            }
            let bytes = vm.collect_overrides(now_ms);
            if bytes.is_empty() {
                return;
            }
            if let Err(err) = decode_publish_overrides_with(
                bytes,
                |raw| self.overrides_scratch.push(raw),
                |node, mask| self.settled_scratch.push((node, mask)),
            ) {
                self.overrides_scratch.clear();
                self.settled_scratch.clear();
                self.sync.has_overrides.store(false, Ordering::Release);
                vm.record_custom_trap(
                    GuestTrapKind::InvalidAbiOutput,
                    "nv_guest_collect_overrides",
                    format!("corrupt publish override payload: {err}"),
                );
                return;
            }
        }
        for &raw in &self.overrides_scratch {
            let ov = node_override_from_abi(raw);
            out.emit(&ov);
        }
        for &(node, mask) in &self.settled_scratch {
            out.settled(node, mask);
        }
    }

    fn on_scene_reset(&mut self) {
        self.sync.has_overrides.store(false, Ordering::Release);
        self.sync.publish_dirty.store(false, Ordering::Release);
    }

    fn bind_waker(&mut self, waker: TickHookWaker) {
        self.waker = Some(waker);
    }
}

#[inline]
fn node_override_from_abi(raw: NvPublishOverride) -> NodePublishOverride {
    NodePublishOverride {
        node: raw.node_id,
        mask: raw.mask,
        background: ColorRgba::from_u32(raw.background),
        border_color: ColorRgba::from_u32(raw.border_color),
        border_radius: raw.border_radius,
        opacity: raw.opacity,
        text_color: ColorRgba::from_u32(raw.text_color),
        transform: Transform2D {
            translate_x: raw.translate_x,
            translate_y: raw.translate_y,
            scale_x: raw.scale_x,
            scale_y: raw.scale_y,
            rotate_deg: raw.rotate_deg,
            origin_x: raw.origin_x,
            origin_y: raw.origin_y,
        },
        rect: NvLayoutRect {
            x: raw.rect_x,
            y: raw.rect_y,
            width: raw.rect_width,
            height: raw.rect_height,
        },
        clip_rect: NvLayoutRect {
            x: raw.clip_x,
            y: raw.clip_y,
            width: raw.clip_width,
            height: raw.clip_height,
        },
        clip_radius: raw.clip_radius,
    }
}
