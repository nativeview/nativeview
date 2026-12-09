//! Triple-buffered (`INITIAL_POOL_SLOTS = 3`, hard cap `MAX_POOL_SLOTS = 4`)
//! `IOSurfaceIsInUse`-aware [`MetalIoSurfacePool`] preventing WindowServer scanout tearing on
//! macOS and iOS.

use crate::metal_iosurface::MetalIoSurfaceTarget;
use crate::pool::{RingAcquirePlan, SurfaceRingState};

/// 3-slot (cap 4) `IOSurfaceIsInUse`-aware pool of [`MetalIoSurfaceTarget`] render targets.
///
/// Each call to [`Self::acquire`] rotates across 3 warm surfaces, skipping any slot currently
/// locked by WindowServer / CoreAnimation (`IOSurfaceIsInUse`). If all 3 slots are in use
/// simultaneously, the pool allocates up to a 4th slot (`MAX_POOL_SLOTS = 4`) before falling back
/// to bounded round-robin reuse. Resizing drops all stale surfaces deterministically.
pub struct MetalIoSurfacePool {
    slots: Vec<MetalIoSurfaceTarget>,
    ring: SurfaceRingState,
}

impl Default for MetalIoSurfacePool {
    fn default() -> Self {
        Self::new()
    }
}

impl MetalIoSurfacePool {
    /// Creates an empty pool configured for 3 steady-state slots and a hard cap of 4 slots.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            slots: Vec::new(),
            ring: SurfaceRingState::new(),
        }
    }

    /// Creates an empty pool with an explicit upper slot cap (clamped to `1..=4`).
    #[must_use]
    pub const fn with_max_slots(max_slots: usize) -> Self {
        Self {
            slots: Vec::new(),
            ring: SurfaceRingState::with_max_slots(max_slots),
        }
    }

    /// Returns the number of currently allocated `IOSurface` targets in this pool.
    #[must_use]
    #[inline]
    pub fn len(&self) -> usize {
        self.slots.len()
    }

    /// Returns `true` if no `IOSurface` targets are currently allocated.
    #[must_use]
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// Returns the current pooled dimensions `(width, height)` (`(0, 0)` when empty).
    #[must_use]
    #[inline]
    pub const fn dimensions(&self) -> (u32, u32) {
        self.ring.dimensions()
    }

    /// Returns the hard slot cap of this pool (`<= 4`).
    #[must_use]
    #[inline]
    pub const fn max_slots(&self) -> usize {
        self.ring.max_slots()
    }

    /// Releases all pooled `IOSurface` targets and resets dimensions/rotation state.
    pub fn clear(&mut self) {
        self.slots.clear();
        self.ring.reset();
    }

    /// Acquires an idle [`MetalIoSurfaceTarget`] sized `(width.max(1), height.max(1))`, skipping
    /// any slot where `IOSurfaceIsInUse` is `true` and growing up to 4 slots if needed.
    ///
    /// Returns `None` if `device` is not Metal-backed or `IOSurface` allocation fails.
    pub fn acquire(
        &mut self,
        device: &wgpu::Device,
        width: u32,
        height: u32,
    ) -> Option<&MetalIoSurfaceTarget> {
        let w = width.max(1);
        let h = height.max(1);
        if self.ring.prepare_dimensions(w, h) {
            self.slots.clear();
        }
        let plan = self
            .ring
            .plan_acquire(self.slots.len(), |idx| self.slots[idx].is_in_use());
        match plan {
            RingAcquirePlan::AllocateNew => {
                let target = MetalIoSurfaceTarget::try_new(device, w, h)?;
                let idx = self.slots.len();
                self.slots.push(target);
                self.ring.record_allocated(self.slots.len());
                self.slots.get(idx)
            }
            RingAcquirePlan::Reuse(idx) => self.slots.get(idx),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn try_create_metal_device() -> Option<wgpu::Device> {
        let instance = wgpu::Instance::default();
        let adapter = futures_lite::future::block_on(instance.request_adapter(
            &wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::LowPower,
                compatible_surface: None,
                force_fallback_adapter: false,
                apply_limit_buckets: false,
            },
        ))
        .ok()?;
        let (device, _queue) = futures_lite::future::block_on(
            adapter.request_device(&wgpu::DeviceDescriptor::default()),
        )
        .ok()?;
        Some(device)
    }

    #[test]
    fn iosurface_pool_rotates_skips_in_use_caps_at_four_and_has_zero_cf_leaks() {
        let Some(device) = try_create_metal_device() else {
            return;
        };
        let mut pool = MetalIoSurfacePool::new();
        assert!(pool.is_empty());

        // Warm up 3 distinct IOSurfaces.
        let id0 = pool.acquire(&device, 64, 32).expect("slot 0").iosurface_id();
        let id1 = pool.acquire(&device, 64, 32).expect("slot 1").iosurface_id();
        let id2 = pool.acquire(&device, 64, 32).expect("slot 2").iosurface_id();
        assert_eq!(pool.len(), 3);
        assert!(id0 != 0 && id1 != 0 && id2 != 0);
        assert!(id0 != id1 && id1 != id2 && id0 != id2);

        // Record baseline CF retain counts for all 3 slots before publishing leases.
        let rc_before: Vec<isize> = pool.slots.iter().map(|s| s.retain_count()).collect();
        for (i, slot) in pool.slots.iter().enumerate() {
            let lease = slot
                .to_external_frame_lease(5, (i + 1) as u64)
                .expect("lease");
            assert_eq!(lease.frame().aux_handle, u64::from(slot.iosurface_id()));
            assert!(slot.retain_count() > rc_before[i]);
            drop(lease);
            assert_eq!(
                slot.retain_count(),
                rc_before[i],
                "slot {i} leaked a CoreFoundation IOSurface retain"
            );
        }

        // Mark slot 0 in-use (simulating WindowServer scanout): next acquire must skip slot 0!
        pool.slots[0].increment_use_count();
        assert!(pool.slots[0].is_in_use());
        let picked = pool.acquire(&device, 64, 32).expect("skip busy slot 0");
        assert_ne!(
            picked.iosurface_id(),
            id0,
            "pool must skip slot 0 while IOSurfaceIsInUse is true"
        );

        // Mark all 3 slots in-use -> pool grows to cap 4.
        pool.slots[1].increment_use_count();
        pool.slots[2].increment_use_count();
        let id3 = pool
            .acquire(&device, 64, 32)
            .expect("grow to 4th slot")
            .iosurface_id();
        assert_eq!(pool.len(), 4);
        assert!(id3 != id0 && id3 != id1 && id3 != id2);

        // Mark slot 3 in-use too -> must stay capped at 4!
        pool.slots[3].increment_use_count();
        let _bounded = pool.acquire(&device, 64, 32).expect("bounded fallback");
        assert_eq!(pool.len(), 4);

        // Clean up simulated use counts and verify retain counts remain exact.
        for (i, slot) in pool.slots.iter().enumerate() {
            slot.decrement_use_count();
            assert!(!slot.is_in_use());
            if i < rc_before.len() {
                assert_eq!(slot.retain_count(), rc_before[i]);
            }
        }

        // Resize clears stale slots cleanly.
        let resized = pool.acquire(&device, 128, 64).expect("resized slot 0");
        assert_eq!(resized.width(), 128);
        assert_eq!(resized.height(), 64);
        assert_eq!(pool.len(), 1);
    }
}
