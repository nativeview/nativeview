//! Clipped damage-region painting for [`SkiaCanvasRenderer`] and retained-surface buffer-age
//! tracking shared by [`crate::gpu::CpuSkiaSurface`] and offscreen [`crate::gpu::GaneshPresenter`].

use nativeview_abi::ColorRgba;
use nativeview_compositor::{DamageRegion, DAMAGE_HISTORY_LEN, MAX_DAMAGE_RECTS};
#[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
use skia_safe::gpu::DirectContext;
use skia_safe::{Canvas, ClipOp, IRect, Rect, Region};

use super::renderer::{to_skia_color, SkiaCanvasRenderer};
use crate::gpu::{sanitize_scale_factor, SkiaPluginContext, SwapchainExtent};
use crate::retained::CompositorScene;

/// Tracks the last scene state rendered onto a persistent single-buffered surface so subsequent
/// frames can compute an exact `buffer_age` (`1..=4`) or fall back to full redraw (`0`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct RetainedSurfaceState {
    pub(crate) scene_id: u64,
    pub(crate) damage_epoch: u64,
    pub(crate) extent: SwapchainExtent,
    pub(crate) scale_factor: f32,
    pub(crate) clear_color: ColorRgba,
}

impl RetainedSurfaceState {
    /// Resolves the [`DamageRegion`] to repaint for `scene` on a retained surface whose previous
    /// rendered state is `retained`.
    pub(crate) fn resolve_damage(
        retained: Option<Self>,
        scene: &CompositorScene,
        extent: SwapchainExtent,
        scale_factor: f32,
        clear_color: ColorRgba,
        has_overlays: bool,
        has_plugins: bool,
    ) -> DamageRegion {
        if has_overlays || has_plugins {
            return scene.damage_for_buffer_age(0);
        }
        if let Some(prev) = retained
            && prev.scene_id == scene.scene_id()
            && prev.extent == extent
            && (prev.scale_factor - scale_factor).abs() <= f32::EPSILON
            && prev.clear_color == clear_color
        {
            let delta = scene.damage_epoch().wrapping_sub(prev.damage_epoch);
            if delta == 0 {
                return DamageRegion::empty();
            }
            if delta <= DAMAGE_HISTORY_LEN as u64 {
                return scene.damage_for_buffer_age(delta as u8);
            }
        }
        scene.damage_for_buffer_age(0)
    }

    #[inline]
    pub(crate) fn from_frame(
        scene: &CompositorScene,
        extent: SwapchainExtent,
        scale_factor: f32,
        clear_color: ColorRgba,
    ) -> Self {
        Self {
            scene_id: scene.scene_id(),
            damage_epoch: scene.damage_epoch(),
            extent,
            scale_factor,
            clear_color,
        }
    }
}

/// Fixed 4-frame ring of presented [`RetainedSurfaceState`]s for window-attached swapchain
/// `buffer_age` validation (`None` slots represent overlays, display-list frames, or resets).
#[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct PresentedFrameHistory {
    ring: [Option<RetainedSurfaceState>; DAMAGE_HISTORY_LEN],
    head: u8,
    count: u8,
}

#[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
impl PresentedFrameHistory {
    #[inline]
    pub(crate) fn clear(&mut self) {
        self.head = 0;
        self.count = 0;
    }

    #[inline]
    pub(crate) fn push(&mut self, state: Option<RetainedSurfaceState>) {
        if self.count == 0 {
            self.head = 0;
            self.ring[0] = state;
            self.count = 1;
        } else {
            self.head = (self.head + 1) % (DAMAGE_HISTORY_LEN as u8);
            self.ring[self.head as usize] = state;
            if self.count < DAMAGE_HISTORY_LEN as u8 {
                self.count += 1;
            }
        }
    }

    #[inline]
    pub(crate) fn at_age(&self, age: u8) -> Option<RetainedSurfaceState> {
        if age == 0 || age > self.count {
            return None;
        }
        let idx = (self.head + DAMAGE_HISTORY_LEN as u8 + 1 - age) % (DAMAGE_HISTORY_LEN as u8);
        self.ring[idx as usize]
    }
}

#[inline]
fn f32_to_i32_clamped(v: f32) -> i32 {
    v.clamp(i32::MIN as f32, i32::MAX as f32) as i32
}

/// Applies `damage` as a physical-pixel clip on `target` (snapped outward via `floor`/`ceil` so
/// HiDPI clip boundaries never introduce partial-pixel AA seams).
pub(crate) fn apply_damage_clip(target: &Canvas, damage: &DamageRegion, scale_factor: f32) {
    if damage.is_full() || damage.is_empty() {
        return;
    }
    let scale = sanitize_scale_factor(scale_factor);
    let rects = damage.rects();
    if rects.len() == 1 {
        let r = rects[0];
        let dev = Rect::from_ltrb(
            (r.x * scale).floor(),
            (r.y * scale).floor(),
            ((r.x + r.width) * scale).ceil(),
            ((r.y + r.height) * scale).ceil(),
        );
        target.clip_rect(dev, ClipOp::Intersect, false);
    } else {
        let mut irects = [IRect::new_empty(); MAX_DAMAGE_RECTS];
        for (i, r) in rects.iter().enumerate() {
            irects[i] = IRect::from_ltrb(
                f32_to_i32_clamped((r.x * scale).floor()),
                f32_to_i32_clamped((r.y * scale).floor()),
                f32_to_i32_clamped(((r.x + r.width) * scale).ceil()),
                f32_to_i32_clamped(((r.y + r.height) * scale).ceil()),
            );
        }
        let mut region = Region::new();
        region.set_rects(&irects[..rects.len()]);
        target.clip_region(&region, ClipOp::Intersect);
    }
}

impl SkiaCanvasRenderer {
    /// Paints `scene` clipped to `damage` onto `target`, clearing only the pixels inside `damage`
    /// and replaying only nodes intersecting `damage.bounding_rect()`.
    pub fn paint_scene_with_damage(
        &self,
        target: &Canvas,
        scene: &CompositorScene,
        damage: &DamageRegion,
        scale_factor: f32,
        clear_color: ColorRgba,
        plugins: Option<SkiaPluginContext<'_>>,
    ) {
        self.paint_scene_with_damage_and_overlays(
            target,
            scene,
            damage,
            scale_factor,
            clear_color,
            crate::FramePaintLayers::default(),
            plugins,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn paint_scene_with_damage_and_overlays(
        &self,
        target: &Canvas,
        scene: &CompositorScene,
        damage: &DamageRegion,
        scale_factor: f32,
        clear_color: ColorRgba,
        overlays: crate::FramePaintLayers<'_>,
        plugins: Option<SkiaPluginContext<'_>>,
    ) {
        let has_overlays = !overlays.layers.is_empty() || overlays.hud_banner.is_some();
        if damage.is_empty() && !has_overlays {
            return;
        }
        if damage.is_full() || has_overlays {
            self.paint_scene_with_overlays(target, scene, scale_factor, clear_color, overlays, plugins);
            return;
        }
        let saved = target.save();
        apply_damage_clip(target, damage, scale_factor);
        target.clear(to_skia_color(clear_color));
        self.paint_scene_clipped_opt_plugins(scene, target, scale_factor, plugins, damage.bounding_rect());
        target.restore_to_count(saved);
    }

    #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn paint_scene_with_damage_and_overlays_gpu(
        &self,
        target: &Canvas,
        scene: &CompositorScene,
        damage: &DamageRegion,
        scale_factor: f32,
        clear_color: ColorRgba,
        overlays: crate::FramePaintLayers<'_>,
        plugins: Option<SkiaPluginContext<'_>>,
        direct_context: Option<&mut DirectContext>,
    ) {
        let has_overlays = !overlays.layers.is_empty() || overlays.hud_banner.is_some();
        if damage.is_empty() && !has_overlays {
            return;
        }
        if damage.is_full() || has_overlays {
            target.clear(to_skia_color(clear_color));
            self.paint_scene_with_gpu_context(scene, target, scale_factor, plugins, direct_context);
            for layer in overlays.layers {
                layer.paint(target, scale_factor);
            }
            if let Some(banner) = overlays.hud_banner {
                self.paint_hud_banner(target, scale_factor, banner);
            }
            return;
        }
        let saved = target.save();
        apply_damage_clip(target, damage, scale_factor);
        target.clear(to_skia_color(clear_color));
        self.paint_scene_clipped_with_gpu_context(
            scene,
            target,
            scale_factor,
            plugins,
            direct_context,
            damage.bounding_rect(),
        );
        target.restore_to_count(saved);
    }
}
