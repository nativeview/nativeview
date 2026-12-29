//! Portable multi-buffered GPU surface pool rotation state machine shared across Apple
//! `IOSurface`, Windows DXGI shared handle, and Linux DMA-BUF render target pools.
//!
//! Uses a 3-slot default ring (`INITIAL_POOL_SLOTS = 3`) with bounded growth up to
//! `MAX_POOL_SLOTS = 4` when all existing slots report `is_in_use == true` (e.g. while an OS
//! compositor holds the front buffer during scanout), preventing tearing without unbounded GPU
//! memory growth.

/// Default steady-state triple-buffered surface ring size.
pub const INITIAL_POOL_SLOTS: usize = 3;

/// Hard upper bound on pooled GPU surfaces per viewport (prevents unbounded VRAM growth).
pub const MAX_POOL_SLOTS: usize = 4;

/// Decision produced by [`SurfaceRingState::plan_acquire`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RingAcquirePlan {
    /// Allocate and append a new GPU surface slot (either warming up to `target_slots` or
    /// growing under compositor backpressure up to `max_slots`).
    AllocateNew,
    /// Reuse the existing slot at `index`.
    Reuse(usize),
}

/// Pure, cross-platform ring rotation state for bounded GPU external-surface pools.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SurfaceRingState {
    width: u32,
    height: u32,
    cursor: usize,
    target_slots: usize,
    max_slots: usize,
}

impl Default for SurfaceRingState {
    fn default() -> Self {
        Self::new()
    }
}

impl SurfaceRingState {
    /// Creates a ring policy targeting [`INITIAL_POOL_SLOTS`] (`3`) and capped at
    /// [`MAX_POOL_SLOTS`] (`4`).
    #[must_use]
    pub const fn new() -> Self {
        Self {
            width: 0,
            height: 0,
            cursor: 0,
            target_slots: INITIAL_POOL_SLOTS,
            max_slots: MAX_POOL_SLOTS,
        }
    }

    /// Creates a ring policy with an explicit cap clamped to `1..=MAX_POOL_SLOTS`.
    #[must_use]
    pub const fn with_max_slots(max_slots: usize) -> Self {
        let clamped_max = if max_slots == 0 {
            1
        } else if max_slots > MAX_POOL_SLOTS {
            MAX_POOL_SLOTS
        } else {
            max_slots
        };
        let target = if clamped_max < INITIAL_POOL_SLOTS {
            clamped_max
        } else {
            INITIAL_POOL_SLOTS
        };
        Self {
            width: 0,
            height: 0,
            cursor: 0,
            target_slots: target,
            max_slots: clamped_max,
        }
    }

    /// Returns the currently configured physical pixel dimensions `(width, height)`.
    #[must_use]
    #[inline]
    pub const fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Returns the maximum number of slots this pool may allocate (`<= MAX_POOL_SLOTS`).
    #[must_use]
    #[inline]
    pub const fn max_slots(&self) -> usize {
        self.max_slots
    }

    /// Resets dimensions and cursor (called when the caller clears all slots).
    pub fn reset(&mut self) {
        self.width = 0;
        self.height = 0;
        self.cursor = 0;
    }

    /// Checks whether `(width, height)` (clamped to `>= 1`) requires dropping existing slots.
    ///
    /// Returns `true` when the dimensions changed (updating stored dimensions and resetting the
    /// rotation cursor), so the caller must clear its slot vector before calling
    /// [`Self::plan_acquire`].
    pub fn prepare_dimensions(&mut self, width: u32, height: u32) -> bool {
        let w = width.max(1);
        let h = height.max(1);
        if self.width != w || self.height != h {
            self.width = w;
            self.height = h;
            self.cursor = 0;
            true
        } else {
            false
        }
    }

    /// Chooses whether to allocate a new slot or reuse an existing one, skipping slots reported
    /// busy by `is_in_use(index)`.
    pub fn plan_acquire(
        &mut self,
        current_len: usize,
        mut is_in_use: impl FnMut(usize) -> bool,
    ) -> RingAcquirePlan {
        // Warm up to triple-buffering (`target_slots = 3`) so consecutive frames never overwrite a
        // buffer the compositor has not yet latched.
        if current_len < self.target_slots {
            return RingAcquirePlan::AllocateNew;
        }
        let start = self.cursor % current_len;
        for offset in 0..current_len {
            let idx = (start + offset) % current_len;
            if !is_in_use(idx) {
                self.cursor = (idx + 1) % current_len;
                return RingAcquirePlan::Reuse(idx);
            }
        }
        // All existing slots are in use by the compositor: grow up to `max_slots` (4).
        if current_len < self.max_slots {
            return RingAcquirePlan::AllocateNew;
        }
        // Hard cap reached and all slots busy: bounded round-robin fallback.
        let idx = start;
        self.cursor = (idx + 1) % current_len;
        RingAcquirePlan::Reuse(idx)
    }

    /// Advances the rotation cursor after the caller appends a newly allocated slot (`new_len > 0`).
    pub fn record_allocated(&mut self, new_len: usize) {
        if new_len > 0 {
            self.cursor = new_len % self.max_slots.max(1);
        }
    }

    /// Acquires an idle slot sized `(width.max(1), height.max(1))` from `slots`, clearing stale
    /// slots on dimension change, skipping slots where `is_in_use(slot)` is `true`, and invoking
    /// `allocate(w, h)` when growing up to `max_slots`.
    pub fn acquire_slot<'a, T>(
        &mut self,
        slots: &'a mut Vec<T>,
        width: u32,
        height: u32,
        is_in_use: impl Fn(&T) -> bool,
        allocate: impl FnOnce(u32, u32) -> Option<T>,
    ) -> Option<&'a T> {
        let w = width.max(1);
        let h = height.max(1);
        if self.prepare_dimensions(w, h) {
            slots.clear();
        }
        match self.plan_acquire(slots.len(), |idx| is_in_use(&slots[idx])) {
            RingAcquirePlan::AllocateNew => {
                let target = allocate(w, h)?;
                let idx = slots.len();
                slots.push(target);
                self.record_allocated(slots.len());
                slots.get(idx)
            }
            RingAcquirePlan::Reuse(idx) => slots.get(idx),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_warms_to_three_skips_in_use_grows_to_cap_four_and_resets_on_resize() {
        let mut ring = SurfaceRingState::new();
        assert_eq!(ring.max_slots(), 4);
        assert!(ring.prepare_dimensions(800, 600));
        assert!(!ring.prepare_dimensions(800, 600));
        assert_eq!(ring.dimensions(), (800, 600));

        // 1. Warm up slots 0, 1, 2 even when nothing is marked in-use yet.
        let mut busy = Vec::new();
        for expected_len in 1..=3 {
            assert_eq!(
                ring.plan_acquire(busy.len(), |i| busy[i]),
                RingAcquirePlan::AllocateNew
            );
            busy.push(false);
            ring.record_allocated(busy.len());
            assert_eq!(busy.len(), expected_len);
        }

        // 2. Round-robin across 3 idle slots: 0 -> 1 -> 2 -> 0.
        // Note: after allocating slot 2 (new_len = 3), cursor wraps cleanly mod current_len (3 % 3 == 0).
        assert_eq!(
            ring.plan_acquire(busy.len(), |i| busy[i]),
            RingAcquirePlan::Reuse(0)
        );
        assert_eq!(
            ring.plan_acquire(busy.len(), |i| busy[i]),
            RingAcquirePlan::Reuse(1)
        );
        assert_eq!(
            ring.plan_acquire(busy.len(), |i| busy[i]),
            RingAcquirePlan::Reuse(2)
        );

        // 3. Slot 0 busy -> skips 0 and picks 1.
        busy[0] = true;
        assert_eq!(
            ring.plan_acquire(busy.len(), |i| busy[i]),
            RingAcquirePlan::Reuse(1)
        );

        // 4. All 3 busy -> grows to slot 3 (cap 4).
        busy[1] = true;
        busy[2] = true;
        assert_eq!(
            ring.plan_acquire(busy.len(), |i| busy[i]),
            RingAcquirePlan::AllocateNew
        );
        busy.push(true);
        ring.record_allocated(busy.len());
        assert_eq!(busy.len(), 4);

        // 5. All 4 busy -> bounded round-robin fallback, never exceeds cap 4.
        let fallback = ring.plan_acquire(busy.len(), |i| busy[i]);
        assert!(matches!(fallback, RingAcquirePlan::Reuse(idx) if idx < 4));

        // 6. Resize invalidates pool and restarts at 0.
        assert!(ring.prepare_dimensions(1024, 768));
        assert_eq!(ring.dimensions(), (1024, 768));
        busy.clear();
        assert_eq!(
            ring.plan_acquire(busy.len(), |i| busy[i]),
            RingAcquirePlan::AllocateNew
        );
    }

    #[cfg(any(feature = "iosurface", feature = "dxgi-shared", feature = "dmabuf"))]
    #[test]
    fn external_frame_descriptors_validate_for_iosurface_dxgi_and_dmabuf() {
        use core::ffi::c_void;
        use nativeview_abi::external_frame::{
            FrameBackingKind, FrameColorRange, FrameColorSpace, FramePixelFormat, FrameTransfer,
            NvFramePlane, NvVideoFrame, NV_FRAME_FLAG_GPU_BACKED, NV_VIDEO_FRAME_MAX_PLANES,
            NV_VIDEO_FRAME_VERSION,
        };

        unsafe extern "C" fn noop(_ctx: *mut c_void) {}

        for (backing, raw, aux) in [
            (FrameBackingKind::Iosurface, 0x1000u64, 42u64),
            (FrameBackingKind::D3d11SharedHandle, 0x2000u64, 0u64),
            (FrameBackingKind::DmaBuf, 7u64, 0u64),
        ] {
            let mut planes = [NvFramePlane::default(); NV_VIDEO_FRAME_MAX_PLANES];
            planes[0] = NvFramePlane {
                offset: 0,
                stride_bytes: 256 * 4,
                pixel_stride: 4,
                _pad: 0,
            };
            let frame = NvVideoFrame {
                version: NV_VIDEO_FRAME_VERSION,
                plane_count: 1,
                pixel_format: FramePixelFormat::Bgra8 as u8,
                color_space: FrameColorSpace::Srgb as u8,
                transfer: FrameTransfer::Srgb as u8,
                color_range: FrameColorRange::Full as u8,
                flags: NV_FRAME_FLAG_GPU_BACKED,
                _pad0: 0,
                width: 256,
                height: 128,
                rotation_deg: 0,
                _pad1: 0,
                source_id: 3,
                timestamp_ns: 16_666_667,
                frame_seq: 1,
                planes,
                backing_kind: backing as u8,
                _pad2: [0; 3],
                raw_handle: raw,
                aux_handle: aux,
                lease_ctx: core::ptr::null_mut(),
                retain_fn: Some(noop),
                release_fn: Some(noop),
                map_cpu_fn: None,
                unmap_cpu_fn: None,
                _reserved_ptr: core::ptr::null_mut(),
            };
            assert!(
                frame.validate().is_ok(),
                "expected valid descriptor for {backing:?}"
            );
            assert_eq!(frame.backing_kind_enum(), Some(backing));
            assert!(frame.is_gpu_backed());
        }
    }
}
