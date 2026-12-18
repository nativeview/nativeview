//! O(1) shared 3-level Dual-Kawase backdrop blur pyramid (`1/2`, `1/4`, `1/8`).

use skia_safe::runtime_effect::RuntimeShaderBuilder;
use skia_safe::{
    image_filters, BlendMode, Canvas, FilterMode, ISize, Image, ImageFilter, Matrix, MipmapMode,
    Paint, Rect, RuntimeEffect, SamplingOptions, Surface,
};

#[cfg(test)]
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(test)]
pub(crate) static TEST_PYRAMID_BUILDS: AtomicU64 = AtomicU64::new(0);

pub(crate) const PYRAMID_LEVELS: usize = 3;

/// Reusable 3-level Dual-Kawase blur pyramid (`1/2`, `1/4`, `1/8`) shared across all glass
/// surfaces painted on the same backdrop layer in a frame (`O(1)` blur passes regardless of `N`,
/// 0 Rust heap allocations on warm frames, 0 Hz at rest).
pub(crate) struct BackdropBlurPyramid {
    pub(crate) base_size: ISize,
    context_tag: u32,
    pub(crate) after_glass_gen: u32,
    built_this_frame: bool,
    valid: bool,
    mip_surfaces: [Option<Surface>; PYRAMID_LEVELS],
    pub(crate) mip_images: [Option<Image>; PYRAMID_LEVELS],
}

impl Default for BackdropBlurPyramid {
    fn default() -> Self {
        Self {
            base_size: ISize::new(0, 0),
            context_tag: 0,
            after_glass_gen: 0,
            built_this_frame: false,
            valid: false,
            mip_surfaces: [const { None }; PYRAMID_LEVELS],
            mip_images: [const { None }; PYRAMID_LEVELS],
        }
    }
}

impl BackdropBlurPyramid {
    #[inline]
    pub(crate) fn begin_frame(&mut self) {
        self.built_this_frame = false;
    }

    pub(crate) fn clear(&mut self) {
        for s in &mut self.mip_surfaces {
            *s = None;
        }
        for img in &mut self.mip_images {
            *img = None;
        }
        self.base_size = ISize::new(0, 0);
        self.after_glass_gen = 0;
        self.built_this_frame = false;
        self.valid = false;
    }

    fn ensure_surfaces(&mut self, canvas: &Canvas, base_size: ISize, context_tag: u32) -> bool {
        if base_size.width <= 0 || base_size.height <= 0 {
            return false;
        }
        if self.base_size == base_size
            && self.context_tag == context_tag
            && self.mip_surfaces.iter().all(Option::is_some)
        {
            return true;
        }
        self.clear();
        let base_info = canvas.image_info();
        let mut w = base_size.width;
        let mut h = base_size.height;
        for slot in &mut self.mip_surfaces {
            w = (w + 1) / 2;
            h = (h + 1) / 2;
            let info = base_info.with_dimensions((w.max(1), h.max(1)));
            let Some(surf) = canvas.new_surface(&info, None) else {
                self.clear();
                return false;
            };
            *slot = Some(surf);
        }
        self.base_size = base_size;
        self.context_tag = context_tag;
        true
    }

    /// Rebuilds the 3-level Dual-Kawase pyramid from `surface` if the backdrop changed since the
    /// last glass draw in this layer. Uses `image_filters::runtime_shader` + `image_filters::image`
    /// so warm frames incur 0 Rust heap allocations.
    pub(crate) fn sync_from_surface(
        &mut self,
        canvas: &Canvas,
        surface: &mut Surface,
        down_effect: &RuntimeEffect,
        context_tag: u32,
    ) -> bool {
        let base_size = ISize::new(surface.width(), surface.height());
        let surf_gen = surface.generation_id();
        if self.valid
            && self.base_size == base_size
            && self.context_tag == context_tag
            && (self.built_this_frame || self.after_glass_gen == surf_gen)
            && self.mip_images.iter().all(Option::is_some)
        {
            return true;
        }
        if !self.ensure_surfaces(canvas, base_size, context_tag) {
            return false;
        }

        let mut src_img = surface.image_snapshot();
        let sampling = SamplingOptions::new(FilterMode::Linear, MipmapMode::None);
        let mut paint = Paint::default();
        paint.set_blend_mode(BlendMode::Src);

        for level in 0..PYRAMID_LEVELS {
            let Some(dst_surf) = self.mip_surfaces[level].as_mut() else {
                self.valid = false;
                return false;
            };
            let src_rect = Rect::from_wh(src_img.width() as f32, src_img.height() as f32);
            let dw = dst_surf.width() as f32;
            let dh = dst_surf.height() as f32;
            let dst_rect = Rect::from_wh(dw, dh);

            let Some(img_filter) = image_filters::image(src_img, &src_rect, &dst_rect, sampling) else {
                self.valid = false;
                return false;
            };
            let mut builder = RuntimeShaderBuilder::new(down_effect.clone());
            let _ = builder.set_uniform_float("uSrcSize", &[dw, dh]);
            let _ = builder.set_uniform_float("uOffset", &[1.25_f32]);
            let Some(down_filter) =
                image_filters::runtime_shader(&builder, "uSrc", Some(img_filter))
            else {
                self.valid = false;
                return false;
            };
            paint.set_image_filter(down_filter);
            dst_surf.canvas().draw_rect(dst_rect, &paint);
            let next_img = dst_surf.image_snapshot();
            self.mip_images[level] = Some(next_img.clone());
            src_img = next_img;
        }

        self.valid = true;
        self.built_this_frame = true;
        #[cfg(test)]
        TEST_PYRAMID_BUILDS.fetch_add(1, Ordering::Relaxed);
        true
    }

    /// Selects the pyramid level (`0 = 1/2`, `1 = 1/4`, `2 = 1/8`) matching `blur_sigma_dev`.
    #[inline]
    pub(crate) fn select_level(&self, blur_sigma_dev: f32) -> usize {
        if blur_sigma_dev <= 6.5 {
            0
        } else if blur_sigma_dev <= 14.5 {
            1
        } else {
            2
        }
    }

    /// Wraps pyramid level `level` in a zero-alloc `ImageFilter` mapped into the current canvas's
    /// logical coordinate space.
    pub(crate) fn level_image_filter(
        &self,
        level: usize,
        local_to_device: &Matrix,
    ) -> Option<ImageFilter> {
        let img = self.mip_images[level].as_ref()?;
        let inv = local_to_device.invert()?;
        let dev_rect = Rect::from_wh(self.base_size.width as f32, self.base_size.height as f32);
        let (logical_dst, _) = inv.map_rect(dev_rect);
        let src_rect = Rect::from_wh(img.width() as f32, img.height() as f32);
        let sampling = SamplingOptions::new(FilterMode::Linear, MipmapMode::None);
        image_filters::image(img.clone(), &src_rect, &logical_dst, sampling)
    }
}
