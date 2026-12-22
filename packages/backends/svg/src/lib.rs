//! Standalone vector document export backend (`SvgBackend`) over [`LaidOutScene`],
//! [`CompositorScene`], and [`CosmicTextEngine`].
//!
//! `nativeview-backend-svg` implements [`StoreBackend`](nativeview_engine::StoreBackend) over
//! `nativeview-layout` and `nativeview-compositor`, replays the committed scene through
//! [`SvgReplaySink`] with content-hashed `<defs>` deduplication and reusable staging buffers, and
//! emits a self-contained SVG document sized to the viewport in logical points.
//!
//! ## Text and fonts
//!
//! All text (`DrawText` and multi-run `DrawParagraph`) is shaped with `nativeview-text` and
//! emitted as deduplicated `<path id="pN"/>` glyph outlines in `<defs>` instanced via `<use>`.
//! Exported documents contain zero `<text>` elements and render identically without viewer fonts.
//! Pass an explicit [`CosmicTextEngine`] via [`SvgBackend::with_text_engine`] to pin bundled fonts
//! across operating systems.
//!
//! ## Plugins and limitations
//!
//! Capability modules extend export via [`SvgTableSystem`] without creating backend-to-module
//! dependencies (for example `nativeview-svg-export` embeds `nv.svg` vector streams natively and
//! `nativeview-canvas-svg` emits `nv.canvas` shapes as vector elements).
//!
//! Standalone SVG 1.1/2 omits cross-layer `backdrop-filter` sampling, projects 4x4 perspective
//! transforms onto their 2D affine submatrix, and projects directional blur onto the X/Y axes.
//!
//! ## Example
//!
//! ```rust
//! use nativeview_abi::{ColorRgba, SurfaceId};
//! use nativeview_backend_svg::{SvgBackend, SvgExportOptions};
//! use nativeview_engine::{StoreBackend, Viewport};
//! use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
//! use nativeview_tables::tables::{CornerCurve, Layout, TextContent, Typography, Visual};
//!
//! let mut store = NodeStore::new();
//! let mut changes = ChangeSet::default();
//! {
//!     let mut tx = store.tx();
//!     tx.edit::<Layout>(NodeId::ROOT)
//!         .width(Length::points(320.0))
//!         .height(Length::points(180.0));
//!     tx.edit::<Visual>(NodeId::ROOT)
//!         .background(Rgba::rgb(18, 22, 32))
//!         .border_radius(20.0)
//!         .corner_curve(CornerCurve::Continuous);
//!     tx.edit::<TextContent>(NodeId::ROOT).text("NativeView");
//!     tx.edit::<Typography>(NodeId::ROOT)
//!         .font_size(18.0)
//!         .font_weight(600)
//!         .color(Rgba::rgb(245, 247, 252));
//!     tx.commit_into(&mut changes);
//! }
//!
//! let mut backend = SvgBackend::new();
//! backend.set_viewport(
//!     SurfaceId::ROOT,
//!     Viewport { width: 320.0, height: 180.0, scale_factor: 1.0 },
//! );
//! backend.commit(&store, &changes).expect("commit");
//!
//! let svg = backend.export_svg_with_options(
//!     &store,
//!     SvgExportOptions::with_clear_color(ColorRgba::rgb(10, 12, 18)),
//! );
//! assert!(svg.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\""));
//! assert!(svg.ends_with("</svg>"));
//! assert!(!svg.contains("<text"));
//! ```

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

mod commit;
pub mod paint;
pub mod table_system;

use std::sync::Arc;

use nativeview_abi::{ColorRgba, ColorScheme, NodeId};
use nativeview_compositor::{
    next_plugin_epoch, replay_scene_into, CompositorFrameHook, CompositorFrameHookList,
    CompositorScene, SceneDirtyKind, SceneSyncEnv,
};
use nativeview_engine::{LayoutRect, Viewport};
use nativeview_layout::{
    LaidOutScene, LeafMeasureHook, StoreLayoutEngine, TaffyStoreLayout, TextMeasurer,
};
use nativeview_store::{NodeStore, TableSlot};
use nativeview_text::CosmicTextEngine;

pub use nativeview_compositor::CompositorTableSystem;
pub use nativeview_text::{GenericFamily, GlyphOutline, OutlineCommand};
pub use paint::{SvgDocumentBuffers, SvgReplaySink};
pub use table_system::{
    SvgMaskedSystemsIter, SvgPaintPhase, SvgPainter, SvgTableRegistry, SvgTableSystem,
    SvgTableSystemsIter,
};

/// Options controlling standalone document emission from [`SvgBackend`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SvgExportOptions<'a> {
    /// Optional full-viewport background fill emitted behind scene content.
    pub clear_color: Option<ColorRgba>,
    /// When `true`, prepends `<?xml version="1.0" encoding="UTF-8"?>` before `<svg>`.
    pub xml_declaration: bool,
    /// Optional XML-safe identifier prefix prepended to every `<defs>` ID (`cN`, `gN`, `fN`,
    /// `mN`, `pN`, and embedded plugin definitions) so multiple exported SVGs can be inlined into
    /// one HTML document without ID collisions.
    pub id_prefix: Option<&'a str>,
}

impl<'a> SvgExportOptions<'a> {
    /// Default standalone export options with a solid viewport clear color.
    #[inline]
    #[must_use]
    pub const fn with_clear_color(color: ColorRgba) -> Self {
        Self {
            clear_color: Some(color),
            xml_declaration: false,
            id_prefix: None,
        }
    }

    /// Attaches an XML-safe identifier prefix to every `<defs>` ID in the exported document.
    #[inline]
    #[must_use]
    pub const fn with_id_prefix(mut self, prefix: &'a str) -> Self {
        self.id_prefix = Some(prefix);
        self
    }
}

/// Retained vector export backend wrapping [`LaidOutScene`], [`CompositorScene`], and reusable
/// [`SvgDocumentBuffers`].
pub struct SvgBackend<L: StoreLayoutEngine = TaffyStoreLayout> {
    pub(crate) layout_scene: LaidOutScene<L>,
    pub(crate) compositor: CompositorScene,
    pub(crate) frame_hooks: CompositorFrameHookList,
    pub(crate) table_registry: SvgTableRegistry,
    pub(crate) plugin_epochs: Vec<u64>,
    pub(crate) base_plugin_epoch: u64,
    pub(crate) plugin_base_epoch_dirty: bool,
    pub(crate) plugin_dirty_scratch: Vec<NodeId>,
    pub(crate) viewport: Viewport,
    pub(crate) viewport_dirty: bool,
    pub(crate) last_dirty_kind: SceneDirtyKind,
    pub(crate) text_engine: Arc<CosmicTextEngine>,
    pub(crate) buffers: SvgDocumentBuffers,
}

impl Default for SvgBackend<TaffyStoreLayout> {
    fn default() -> Self {
        Self::new()
    }
}

impl SvgBackend<TaffyStoreLayout> {
    /// Creates a new [`SvgBackend`] backed by [`TaffyStoreLayout`] and the shared
    /// [`CosmicTextEngine`].
    #[must_use]
    pub fn new() -> Self {
        Self::with_layout_and_text_engine(TaffyStoreLayout::new(), CosmicTextEngine::shared())
    }

    /// Creates a new [`SvgBackend`] backed by [`TaffyStoreLayout`] and an explicit
    /// [`CosmicTextEngine`] (for example with bundled export fonts loaded for deterministic
    /// cross-OS rendering).
    #[must_use]
    pub fn with_text_engine(text_engine: Arc<CosmicTextEngine>) -> Self {
        Self::with_layout_and_text_engine(TaffyStoreLayout::new(), text_engine)
    }
}

impl<L: StoreLayoutEngine> SvgBackend<L> {
    /// Creates a new [`SvgBackend`] over an explicit [`StoreLayoutEngine`] using the shared
    /// [`CosmicTextEngine`].
    #[must_use]
    pub fn with_layout(layout: L) -> Self {
        Self::with_layout_and_text_engine(layout, CosmicTextEngine::shared())
    }

    /// Creates a new [`SvgBackend`] over an explicit [`StoreLayoutEngine`] and
    /// [`CosmicTextEngine`].
    #[must_use]
    pub fn with_layout_and_text_engine(layout: L, text_engine: Arc<CosmicTextEngine>) -> Self {
        let viewport = Viewport {
            width: 800.0,
            height: 600.0,
            scale_factor: 1.0,
        };
        let mut layout_scene = LaidOutScene::new(layout);
        layout_scene.set_text_measurer(Arc::clone(&text_engine) as Arc<dyn TextMeasurer>);
        layout_scene.set_viewport(viewport);
        Self {
            layout_scene,
            compositor: CompositorScene::new(),
            frame_hooks: CompositorFrameHookList::default(),
            table_registry: SvgTableRegistry::new(),
            plugin_epochs: Vec::new(),
            base_plugin_epoch: next_plugin_epoch(),
            plugin_base_epoch_dirty: false,
            plugin_dirty_scratch: Vec::new(),
            viewport,
            viewport_dirty: true,
            last_dirty_kind: SceneDirtyKind::LayoutOrTree,
            text_engine,
            buffers: SvgDocumentBuffers::new(),
        }
    }

    /// Returns the active [`CosmicTextEngine`] used for both layout measurement and vector glyph
    /// outline shaping.
    #[inline]
    pub fn text_engine(&self) -> &Arc<CosmicTextEngine> {
        &self.text_engine
    }

    /// Replaces the [`CosmicTextEngine`] used for both layout measurement and vector glyph
    /// outline emission, invalidating cached shaped runs.
    pub fn set_text_engine(&mut self, text_engine: Arc<CosmicTextEngine>) -> &mut Self {
        self.layout_scene
            .set_text_measurer(Arc::clone(&text_engine) as Arc<dyn TextMeasurer>);
        self.text_engine = text_engine;
        self.buffers.clear_text_cache();
        self.viewport_dirty = true;
        self
    }

    /// Replaces the text measurer used by [`LaidOutScene`] during layout.
    pub fn set_text_measurer(&mut self, measurer: Arc<dyn TextMeasurer>) -> &mut Self {
        self.layout_scene.set_text_measurer(measurer);
        self.viewport_dirty = true;
        self
    }

    /// Active logical-point [`Viewport`].
    #[inline]
    pub const fn viewport(&self) -> Viewport {
        self.viewport
    }

    /// Active `@media` environment (`MediaEnv`).
    #[inline]
    pub fn media_env(&self) -> nativeview_tables::media::MediaEnv {
        self.layout_scene.media_env()
    }

    /// Updates the active `@media` environment (e.g. `dark_mode`) and invalidates compositor
    /// chunks when changed.
    pub fn set_media_env(&mut self, env: nativeview_tables::media::MediaEnv) -> bool {
        if !self.layout_scene.set_media_env(env) {
            return false;
        }
        self.viewport_dirty = true;
        self.base_plugin_epoch = next_plugin_epoch();
        self.plugin_base_epoch_dirty = true;
        true
    }

    /// Updates `MediaEnv::dark_mode` from [`ColorScheme`], returning `true` when changed.
    pub fn set_color_scheme(&mut self, scheme: ColorScheme) -> bool {
        let mut env = self.layout_scene.media_env();
        env.dark_mode = scheme.is_dark();
        self.set_media_env(env)
    }

    /// Installs a renderer-neutral [`CompositorFrameHook`] on this backend.
    pub fn register_frame_hook<H: CompositorFrameHook>(&mut self, hook: H) -> &mut Self {
        hook.register_tables();
        self.frame_hooks.register(hook);
        self
    }

    /// Registers an [`SvgTableSystem`] plugin on this backend's [`SvgTableRegistry`].
    pub fn register_table_system<S: SvgTableSystem>(&mut self, system: S) -> &mut Self {
        self.table_registry.register(system);
        self.base_plugin_epoch = next_plugin_epoch();
        self.plugin_base_epoch_dirty = true;
        self
    }

    /// Registers a [`LeafMeasureHook`] on this backend's layout scene for `slot`.
    pub fn register_measure_hook(
        &mut self,
        slot: TableSlot,
        hook: Arc<dyn LeafMeasureHook>,
    ) -> &mut Self {
        self.layout_scene.register_measure_hook(slot, hook);
        self
    }

    /// Returns the registered [`SvgTableRegistry`].
    #[inline]
    pub fn table_registry(&self) -> &SvgTableRegistry {
        &self.table_registry
    }

    /// Returns the underlying [`LaidOutScene`].
    #[inline]
    pub fn scene(&self) -> &LaidOutScene<L> {
        &self.layout_scene
    }

    /// Returns the retained [`CompositorScene`].
    #[inline]
    pub fn compositor(&self) -> &CompositorScene {
        &self.compositor
    }

    /// Returns the dirty tier produced by the latest commit.
    #[inline]
    pub const fn last_dirty_kind(&self) -> SceneDirtyKind {
        self.last_dirty_kind
    }

    /// Returns the viewport-space visual bounding box of `node_id`, incorporating any active
    /// [`CompositorFrameHook`] transform or rect overrides.
    pub fn visual_rect_of(&self, store: &NodeStore, node_id: NodeId) -> Option<LayoutRect> {
        self.layout_scene.visual_rect_of_with_overrides(
            store,
            node_id,
            |id, base| self.frame_hooks.resolve_transform(id, base),
            |id, base| self.frame_hooks.resolve_rect(id, base),
        )
    }

    #[inline]
    pub(crate) fn bump_plugin_epoch(&mut self, node: NodeId) {
        nativeview_compositor::bump_plugin_epoch(&mut self.plugin_epochs, node);
    }

    #[inline]
    pub(crate) fn with_compositor<R>(
        &mut self,
        store: &NodeStore,
        f: impl FnOnce(
            &mut CompositorScene,
            &SceneSyncEnv<'_, L, CompositorFrameHookList, SvgTableRegistry>,
        ) -> R,
    ) -> R {
        let env = SceneSyncEnv {
            store,
            layout_scene: &self.layout_scene,
            focused_node: None,
            frame_hooks: &self.frame_hooks,
            plugins: &self.table_registry,
            plugin_epochs: &self.plugin_epochs,
            base_plugin_epoch: self.base_plugin_epoch,
        };
        f(&mut self.compositor, &env)
    }

    /// Exports the committed scene into `out` using `options`, reusing internal buffers so warm
    /// re-exports perform zero heap allocations when `out` has sufficient capacity.
    pub fn export_svg_into_with_options(
        &mut self,
        store: &NodeStore,
        options: SvgExportOptions<'_>,
        out: &mut String,
    ) {
        out.clear();
        self.buffers.clear();
        self.buffers
            .set_id_prefix(options.id_prefix.unwrap_or(""));
        let mut sink = SvgReplaySink::with_plugins(
            &mut self.buffers,
            self.viewport.scale_factor,
            store,
            &self.table_registry,
        )
        .with_text_engine(&self.text_engine);
        replay_scene_into(&self.compositor, &mut sink);
        self.buffers.finish_into(
            self.viewport.width,
            self.viewport.height,
            options.clear_color,
            options.xml_declaration,
            out,
        );
    }

    /// Exports the committed scene into `out` with default options (no background clear rect).
    #[inline]
    pub fn export_svg_into(&mut self, store: &NodeStore, out: &mut String) {
        self.export_svg_into_with_options(store, SvgExportOptions::default(), out);
    }

    /// Exports the committed scene as a standalone SVG `String` with explicit `options`.
    #[must_use]
    pub fn export_svg_with_options(
        &mut self,
        store: &NodeStore,
        options: SvgExportOptions<'_>,
    ) -> String {
        let mut out = String::with_capacity(self.buffers.body.len() + self.buffers.defs.as_str().len() + 256);
        self.export_svg_into_with_options(store, options, &mut out);
        out
    }

    /// Exports the committed scene as a standalone SVG `String`.
    #[must_use]
    pub fn export_svg(&mut self, store: &NodeStore) -> String {
        self.export_svg_with_options(store, SvgExportOptions::default())
    }
}
