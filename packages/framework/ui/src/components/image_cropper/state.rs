//! Reactive [`ImageCropperHandle`] and [`use_image_cropper`] controller.

use nativeview_reactive::{LocalSignal, Signal};

use crate::components::image_cropper::geometry::{
    CropAspect, CropConstraints, CropHandle, CropRegion, clamp_crop_region,
    default_crop_for_aspect, move_crop_region, resize_crop_region, zoom_crop_region,
};

/// Copyable reactive controller driving [`crate::ImageCropper`].
#[derive(Clone, Copy)]
pub struct ImageCropperHandle {
    region: LocalSignal<CropRegion>,
    /// Settled region updated outside active pointer/pinch drags so string-formatted ARIA
    /// valuetext stays 0-alloc during continuous moves and flushes cleanly on release/commit.
    settled_region: LocalSignal<CropRegion>,
    constraints: LocalSignal<CropConstraints>,
    image_aspect: Signal<f32>,
    active_handle: LocalSignal<Option<CropHandle>>,
    pinching: Signal<bool>,
}

/// Allocates a scope-owned [`ImageCropperHandle`] initialized for `aspect` and `image_aspect`.
pub fn use_image_cropper(aspect: CropAspect, image_aspect: f32) -> ImageCropperHandle {
    let constraints = CropConstraints {
        aspect,
        ..CropConstraints::default()
    };
    let initial = default_crop_for_aspect(image_aspect, constraints);
    ImageCropperHandle {
        region: LocalSignal::new(initial),
        settled_region: LocalSignal::new(initial),
        constraints: LocalSignal::new(constraints),
        image_aspect: Signal::new(image_aspect),
        active_handle: LocalSignal::new(None),
        pinching: Signal::new(false),
    }
}

impl ImageCropperHandle {
    /// Current normalized [`CropRegion`] (reactive; updates at drag rate).
    #[inline]
    pub fn region(&self) -> CropRegion {
        self.region.get()
    }

    /// Settled normalized [`CropRegion`] updated outside active pointer drags (for 0-alloc
    /// drag reconciliation of string-formatted ARIA `aria-valuetext`).
    #[inline]
    pub fn settled_region(&self) -> CropRegion {
        self.settled_region.get()
    }

    /// Current normalized [`CropRegion`] without reactive subscription.
    #[inline]
    pub fn region_untracked(&self) -> CropRegion {
        self.region.with_untracked(|r| *r)
    }

    /// Current [`CropConstraints`] (reactive).
    #[inline]
    pub fn constraints(&self) -> CropConstraints {
        self.constraints.get()
    }

    /// Current [`CropConstraints`] without tracking.
    #[inline]
    pub fn constraints_untracked(&self) -> CropConstraints {
        self.constraints.with_untracked(|c| *c)
    }

    /// Source image aspect ratio (`width / height`).
    #[inline]
    pub fn image_aspect(&self) -> f32 {
        self.image_aspect.get()
    }

    /// Source image aspect ratio without tracking.
    #[inline]
    pub fn image_aspect_untracked(&self) -> f32 {
        self.image_aspect.peek()
    }

    /// Active drag handle (`Some(...)` while dragging, `None` at rest).
    #[inline]
    pub fn active_handle(&self) -> Option<CropHandle> {
        self.active_handle.get()
    }

    /// Whether a drag/resize/pinch gesture is currently active.
    #[inline]
    pub fn is_dragging(&self) -> bool {
        self.active_handle.get().is_some() || self.pinching.get()
    }

    #[inline]
    fn is_gesture_active_untracked(&self) -> bool {
        self.active_handle.with_untracked(Option::is_some) || self.pinching.peek()
    }

    /// Publishes `next` as the live region and, outside any pointer or pinch gesture, as the
    /// settled region (so ARIA valuetext never formats strings mid-gesture).
    #[inline]
    fn commit_region(&self, next: CropRegion) -> CropRegion {
        self.region.set(next);
        if !self.is_gesture_active_untracked() {
            self.settled_region.set(next);
        }
        next
    }

    /// Sets active 2-finger pinch state; ending a pinch flushes `settled_region` for ARIA catch-up.
    #[inline]
    pub fn set_pinching(&self, active: bool) {
        let was = self.pinching.peek();
        if was != active {
            self.pinching.set(active);
        }
        if !active && was && !self.is_gesture_active_untracked() {
            self.settled_region.set(self.region_untracked());
        }
    }

    /// Sets the active drag handle; clearing it flushes `settled_region` for ARIA catch-up.
    #[inline]
    pub fn set_active_handle(&self, handle: Option<CropHandle>) {
        let was_active = self.active_handle.with_untracked(Option::is_some);
        if self.active_handle.with_untracked(|h| *h != handle) {
            self.active_handle.set(handle);
        }
        if handle.is_none() && was_active && !self.is_gesture_active_untracked() {
            self.settled_region.set(self.region_untracked());
        }
    }

    /// Updates the source image aspect ratio and re-clamps the crop region.
    pub fn set_image_aspect(&self, image_aspect: f32) {
        self.image_aspect.set(image_aspect);
        let cur = self.region_untracked();
        self.commit_region(clamp_crop_region(
            cur,
            image_aspect,
            self.constraints_untracked(),
        ));
    }

    /// Updates the aspect mode (`Freeform`, `Locked`, `Circle`) and re-clamps the crop region.
    pub fn set_aspect(&self, aspect: CropAspect) -> CropRegion {
        let mut c = self.constraints_untracked();
        c.aspect = aspect;
        self.constraints.set(c);
        self.commit_region(clamp_crop_region(
            self.region_untracked(),
            self.image_aspect_untracked(),
            c,
        ))
    }

    /// Replaces the normalized crop region (clamped to current constraints).
    pub fn set_region(&self, region: CropRegion) -> CropRegion {
        self.commit_region(clamp_crop_region(
            region,
            self.image_aspect_untracked(),
            self.constraints_untracked(),
        ))
    }

    /// Translates the crop region by normalized `(dx, dy)`.
    pub fn move_by(&self, dx: f32, dy: f32) -> CropRegion {
        self.commit_region(move_crop_region(
            self.region_untracked(),
            dx,
            dy,
            self.image_aspect_untracked(),
            self.constraints_untracked(),
        ))
    }

    /// Resizes from `handle` by normalized `(dx, dy)` relative to `start_region`.
    pub fn resize_from(
        &self,
        start_region: CropRegion,
        handle: CropHandle,
        dx: f32,
        dy: f32,
    ) -> CropRegion {
        self.commit_region(resize_crop_region(
            start_region,
            handle,
            dx,
            dy,
            self.image_aspect_untracked(),
            self.constraints_untracked(),
        ))
    }

    /// Zooms the crop region around normalized `(focal_x, focal_y)`.
    pub fn zoom_by(&self, factor: f32, focal_x: f32, focal_y: f32) -> CropRegion {
        self.commit_region(zoom_crop_region(
            self.region_untracked(),
            factor,
            focal_x,
            focal_y,
            self.image_aspect_untracked(),
            self.constraints_untracked(),
        ))
    }

    /// Resets the crop region to the centered default for the current aspect mode.
    pub fn reset(&self) -> CropRegion {
        let next =
            default_crop_for_aspect(self.image_aspect_untracked(), self.constraints_untracked());
        self.region.set(next);
        self.settled_region.set(next);
        next
    }

    /// Converts the current crop region into pixel bounds `(x, y, width, height)` for an image of
    /// `(img_w, img_h)` pixels.
    #[must_use]
    pub fn to_pixel_rect(&self, img_w: u32, img_h: u32) -> Option<(u32, u32, u32, u32)> {
        self.region_untracked().to_pixel_rect(img_w, img_h)
    }
}
