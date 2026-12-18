//! Opt-in (`features = ["layout"]`) full-app headless Taffy layout host over [`SurfaceRuntime`].
//!
//! Runs any `native-view-engine` `view!` / `ReactiveRuntimeApp` for an arbitrary widget viewport
//! and `@media` environment (Light/Dark, reduced motion) and compiles every `(entry × environment)`
//! slot of a `.chrono-timeline` template directly into a `0xD1561A71` archive.

use nativeview_abi::{Key64, NvSceneView, SurfaceId};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_engine::Viewport;
use nativeview_store::ResourceId;
use nativeview_tables::media::MediaEnv;
use nativeview_view::View;
use nv_runtime::{RuntimeBuilder, SceneReadGuard, SurfaceRuntime};

use crate::compiler::{splice_archive_with, ChronoCompileOptions};
use crate::error::ChronoError;
use crate::manifest::ArchiveStateSlot;
use crate::scene_tables::ResourceLookup;

impl ResourceLookup for SceneReadGuard<'_> {
    #[inline]
    fn resource_payload(&self, id: ResourceId) -> Option<(Key64, &[u8])> {
        SceneReadGuard::resource_payload(self, id)
    }
}

/// Headless full-app layout runner for compiling NativeView `view!` apps into `.chrono-timeline` states.
pub struct ChronoAppHost {
    runtime: SurfaceRuntime,
}

impl ChronoAppHost {
    /// Mounts a reactive `view!` root inside a synchronous Taffy [`SurfaceRuntime`].
    pub fn from_view<F, V>(width: f32, height: f32, scale_factor: f32, root: F) -> Self
    where
        F: FnMut() -> V + 'static,
        V: View + 'static,
    {
        let viewport = Viewport {
            width: if width.is_finite() && width > 0.0 { width } else { 164.333_33 },
            height: if height.is_finite() && height > 0.0 { height } else { 164.333_33 },
            scale_factor: if scale_factor.is_finite() && scale_factor > 0.0 {
                scale_factor
            } else {
                3.0
            },
        };
        let app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, root);
        let runtime = RuntimeBuilder::new()
            .surface_id(SurfaceId::ROOT)
            .viewport(viewport)
            .app(Box::new(app))
            .build();
        Self { runtime }
    }

    /// Re-lays out the mounted NativeView app for `slot` (viewport dimensions, scale, Light/Dark `@media`)
    /// and invokes `f` with the locked, laid-out [`NvSceneView`] and [`ResourceLookup`].
    pub fn with_laid_out_slot<R>(
        &mut self,
        slot: &ArchiveStateSlot,
        f: impl FnOnce(&NvSceneView, &dyn ResourceLookup) -> Result<R, ChronoError>,
    ) -> Result<R, ChronoError> {
        let viewport = Viewport {
            width: if slot.width.is_finite() && slot.width > 0.0 {
                slot.width
            } else {
                164.333_33
            },
            height: if slot.height.is_finite() && slot.height > 0.0 {
                slot.height
            } else {
                164.333_33
            },
            scale_factor: if slot.scale.is_finite() && slot.scale > 0.0 {
                slot.scale
            } else {
                3.0
            },
        };
        let _ = self
            .runtime
            .set_viewport(viewport)
            .map_err(|_| ChronoError::InvalidScene("failed to set viewport"))?;
        let env = MediaEnv {
            width_pt: viewport.width,
            height_pt: viewport.height,
            dark_mode: slot.is_dark,
            reduced_motion: false,
            ..MediaEnv::default()
        };
        let _ = self
            .runtime
            .set_media_env(env)
            .map_err(|_| ChronoError::InvalidScene("failed to set media env"))?;
        let _ = self
            .runtime
            .tick(0.0)
            .map_err(|_| ChronoError::InvalidScene("failed to tick runtime"))?;

        let guard = self
            .runtime
            .acquire_scene()
            .map_err(|_| ChronoError::InvalidScene("failed to acquire laid-out scene"))?;
        f(guard.view(), &guard)
    }

    /// Compiles every `(entry × environment)` slot of `dummy_archive_bytes` using this mounted
    /// full NativeView app and returns the spliced `0xD1561A71` `.chrono-timeline` bytes.
    pub fn splice_into_archive(
        &mut self,
        dummy_archive_bytes: &[u8],
        options: ChronoCompileOptions,
    ) -> Result<Vec<u8>, ChronoError> {
        splice_archive_with(dummy_archive_bytes, options, |slot, compiler| {
            self.with_laid_out_slot(slot, |view, resources| {
                // SAFETY: `with_laid_out_slot` holds `SceneReadGuard<'_>` for the duration of this closure,
                // guaranteeing every slab pointer in `view` is valid, aligned, and immutable.
                unsafe { compiler.compile_scene_slot(slot, view, resources) }
            })
        })
    }
}
