//! Full `NvSceneView` -> iOS 27 `.chrono-timeline` compiler & archive splicer.
//!
//! Compiles an arbitrary laid-out NVE scene (flexbox/grid rects, fills, gradients, borders,
//! shadows, clips, typography, SVG/Canvas/Charts/Gauge/Progress/Toggle/Image, infinite `nv.motion`
//! `@keyframes` tag-11 loops, `nv.blur_surface` / `nv.backdrop_filter`, `nv.chrono.effect` 3D
//! `m34` perspective / live glass / variable blur / metaballs, and interactive `nv.link` +
//! `nv.widget.action` hotspots) directly into SpringBoard `_ArchivedViewHost` `DisplayList` bytes.

mod motion;
mod wrap;

use std::collections::HashMap;

use nativeview_abi::NvSceneView;
use nativeview_store::Rgba;
use nativeview_tables::tables::{CornerCurve, TextContent, Visibility, Visual};

use crate::archive::FileArchiveWriter;
use crate::display_list::{
    encode_archived_state, encode_platform_font_chunk, ColorHdr, DlContent, DlEffect, DlItem,
    DlPaint, DlPath, DlText, GradientStop, RbPathBuilder, Rect, ShadowStyle, Vec2,
};
use crate::effects::{ChronoEffect, CHRONO_EFFECT_LIVE_BACKDROP};
use crate::error::ChronoError;
use crate::manifest::{
    encode_content_layer_tag_chunk, encode_widget_url_chunk, ArchiveStateSlot, ArchiveTemplate,
    StableIdentityEntry,
};
use crate::scene_tables::{
    resolve_bg_color, resolve_border_color, visible_color, ResolvedTypography, ResourceLookup,
    SceneCursor,
};
use crate::vectors::{
    compile_canvas_node, compile_chart_node, compile_date_text_node, compile_gauge_node,
    compile_image_node, compile_progress_node, compile_svg_node, compile_toggle_node,
    decode_background_fill, decode_box_shape_words, decode_box_shadows, IdAlloc,
};

/// Options controlling `.chrono-timeline` compilation.
#[derive(Debug, Clone)]
pub struct ChronoCompileOptions {
    /// Deterministic seed mixed into `_DisplayList_StableIdentityMap` hashes.
    pub stable_id_seed: u64,
    /// Optional root widget deep link URL hoisted onto `WidgetURLModifier` & `viewMetadata`.
    pub widget_url: Option<String>,
}

impl Default for ChronoCompileOptions {
    fn default() -> Self {
        Self { stable_id_seed: 0x4E56_4348_524F_4E4F, widget_url: None }
    }
}

/// Result of compiling one laid-out [`NvSceneView`] into an `_ArchivedViewStates.State` attachment.
#[derive(Debug, Clone)]
pub struct CompiledState {
    pub attachment_index: u32,
    pub widget_url: Option<String>,
}

/// Stateful compiler accumulating deduplicated chunks and stable identities across all
/// `(entry × environment)` slots of a `.chrono-timeline` archive.
pub struct ChronoArchiveCompiler<'tpl> {
    pub(super) template: &'tpl ArchiveTemplate,
    pub(super) writer: FileArchiveWriter,
    pub(super) stable_ids: Vec<StableIdentityEntry>,
    pub(super) next_id: u32,
    font_cache: HashMap<(u32, u16, bool, bool), u32>,
    pub(super) variable_blur_mask_chunk: Option<u32>,
    options: ChronoCompileOptions,
}

impl<'tpl> ChronoArchiveCompiler<'tpl> {
    /// Creates a new compiler targeting `template`.
    pub fn new(template: &'tpl ArchiveTemplate, options: ChronoCompileOptions) -> Self {
        Self {
            template,
            writer: FileArchiveWriter::new(),
            stable_ids: Vec::with_capacity(64),
            next_id: 100,
            font_cache: HashMap::new(),
            variable_blur_mask_chunk: None,
            options,
        }
    }

    /// Compiles one laid-out [`NvSceneView`] for `slot` and appends its state chunk.
    ///
    /// # Safety
    /// `view` must satisfy the [`SceneCursor::open`] validity contract (all published slab pointers
    /// valid, aligned, and immutable for this call).
    pub unsafe fn compile_scene_slot(
        &mut self,
        slot: &ArchiveStateSlot,
        view: &NvSceneView,
        resources: &dyn ResourceLookup,
    ) -> Result<CompiledState, ChronoError> {
        // SAFETY: Caller upholds the `NvSceneView` validity contract.
        let scene = unsafe { SceneCursor::open(view, resources)? };
        let root_idx = scene
            .root_node()
            .ok_or(ChronoError::InvalidScene("scene has no live root node"))?;
        let mut discovered_url = self.options.widget_url.clone();

        let base_typo = ResolvedTypography {
            color: if slot.is_dark {
                Rgba::new(248, 249, 252, 255)
            } else {
                Rgba::new(17, 17, 20, 255)
            },
            ..ResolvedTypography::default()
        };

        let root_rect = scene.rect(root_idx);
        let root_origin = (root_rect.x, root_rect.y);
        let compiled_root = self.compile_node(
            &scene,
            root_idx,
            root_origin,
            &base_typo,
            slot.is_dark,
            &mut discovered_url,
        )?;

        // Wrap root in WidgetKit's standard `WidgetContentLayerTag(0)` (and optional `WidgetURLModifier`).
        let mut root_items = compiled_root;
        if let Some(ref url) = discovered_url {
            let url_id = self.alloc_id();
            let url_chunk = self.writer.push_dedup(encode_widget_url_chunk(
                Some(url),
                url_id,
                slot.width,
                slot.height,
            )?);
            root_items = vec![DlItem::effect(
                self.alloc_id(),
                Rect::size_only(slot.width, slot.height),
                DlEffect::ViewFactory {
                    type_name: "WidgetKit.WidgetURLModifier".into(),
                    chunk_index: url_chunk,
                },
                root_items,
            )];
        }

        let bg_tag_id = self.alloc_id();
        let bg_tag_chunk = self.writer.push_dedup(encode_content_layer_tag_chunk(
            0,
            bg_tag_id,
            slot.width,
            slot.height,
        )?);
        let bg_layer = DlItem::effect(
            self.alloc_id(),
            Rect::size_only(slot.width, slot.height),
            DlEffect::ViewFactory {
                type_name: "WidgetKit.WidgetContentLayerTag".into(),
                chunk_index: bg_tag_chunk,
            },
            vec![DlItem::content(
                self.alloc_id(),
                Rect::size_only(slot.width, slot.height),
                DlContent::Color(ColorHdr::CLEAR),
            )],
        );

        let fg_tag_id = self.alloc_id();
        let fg_tag_chunk = self.writer.push_dedup(encode_content_layer_tag_chunk(
            1,
            fg_tag_id,
            slot.width,
            slot.height,
        )?);
        let fg_layer = DlItem::effect(
            self.alloc_id(),
            Rect::size_only(slot.width, slot.height),
            DlEffect::ViewFactory {
                type_name: "WidgetKit.WidgetContentLayerTag".into(),
                chunk_index: fg_tag_chunk,
            },
            root_items,
        );

        let wrapped = vec![DlItem::effect(
            self.alloc_id(),
            Rect::size_only(slot.width, slot.height),
            DlEffect::Clip { path: DlPath::Rect(Rect::size_only(slot.width, slot.height)), eo_fill: false },
            vec![bg_layer, fg_layer],
        )];

        let state_bytes = encode_archived_state(slot.width, slot.height, &wrapped);
        let attachment_index = self.writer.push_dedup(state_bytes);
        Ok(CompiledState { attachment_index, widget_url: discovered_url })
    }

    /// Finalizes the complete `0xD1561A71` `.chrono-timeline` byte stream.
    pub fn finish(mut self, states: &[CompiledState]) -> Result<Vec<u8>, ChronoError> {
        let state_attachments: Vec<u32> = states.iter().map(|s| s.attachment_index).collect();
        let state_urls: Vec<Option<&str>> =
            states.iter().map(|s| s.widget_url.as_deref()).collect();
        self.template.finalize_into(
            &mut self.writer,
            state_attachments,
            &self.stable_ids,
            &state_urls,
        )
    }

    pub(super) fn alloc_id(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        self.stable_ids.push(StableIdentityEntry::deterministic(
            id,
            self.options.stable_id_seed,
            id,
        ));
        id
    }

    fn intern_font(&mut self, typo: &ResolvedTypography) -> u32 {
        let key = (typo.font_size.to_bits(), typo.font_weight, typo.monospace, typo.italic);
        if let Some(&idx) = self.font_cache.get(&key) {
            return idx;
        }
        let chunk = encode_platform_font_chunk(
            typo.font_size,
            typo.font_weight,
            typo.monospace,
            typo.italic,
        );
        let idx = self.writer.push_dedup(chunk);
        self.font_cache.insert(key, idx);
        idx
    }

    fn compile_node(
        &mut self,
        scene: &SceneCursor<'_>,
        idx: usize,
        parent_origin: (f32, f32),
        inherited_typo: &ResolvedTypography,
        is_dark: bool,
        discovered_url: &mut Option<String>,
    ) -> Result<Vec<DlItem>, ChronoError> {
        if scene.row(idx).is_none() || scene.is_box_none(idx) {
            return Ok(Vec::new());
        }
        let visual = scene.words_of::<Visual>(idx);
        if let Some(v) = visual
            && Visual::VISIBILITY.get(v) == Visibility::Hidden
        {
            return Ok(Vec::new());
        }

        let rect = scene.rect(idx);
        let rel_x = rect.x - parent_origin.0;
        let rel_y = rect.y - parent_origin.1;
        let w = rect.width.max(0.0);
        let h = rect.height.max(0.0);
        let typo = inherited_typo.cascade_from(scene, idx, is_dark);

        let mut local_items: Vec<DlItem> = Vec::new();
        let radius = visual.map(|v| Visual::BORDER_RADIUS.get(v).max(0.0)).unwrap_or(0.0);
        let continuous = visual
            .map(|v| Visual::CORNER_CURVE.get(v) == CornerCurve::Continuous)
            .unwrap_or(true);
        let shape_path = self.resolve_node_shape(scene, visual, w, h, radius, continuous);

        // 1. Box shadows behind background.
        if let Some(v) = visual {
            for shadow in decode_box_shadows(scene, v) {
                if !shadow.inset && w > 0.0 && h > 0.0 {
                    local_items.push(DlItem::content(
                        self.alloc_id(),
                        Rect::size_only(w, h),
                        DlContent::Shadow { path: shape_path.clone(), style: shadow },
                    ));
                }
            }
        }

        // 2. Live CABackdropLayer surface (from `nv.blur_surface`, `nv.backdrop_filter`, or `nv.chrono.effect`).
        let is_live_glass = scene
            .words_of::<ChronoEffect>(idx)
            .is_some_and(|ce| (ChronoEffect::EFFECT_FLAGS.get(ce) & CHRONO_EFFECT_LIVE_BACKDROP) != 0);
        if w > 0.0
            && h > 0.0
            && let Some(backdrop) = self.build_backdrop_content(scene, idx)
        {
            if is_live_glass {
                // Soft ambient elevation shadow beneath the floating Liquid Glass lens.
                local_items.push(DlItem::content(
                    self.alloc_id(),
                    Rect::size_only(w, h),
                    DlContent::Shadow {
                        path: shape_path.clone(),
                        style: ShadowStyle {
                            color: ColorHdr::from_srgb_f32(0.0, 0.0, 0.0, 0.34),
                            radius: 12.0,
                            offset: Vec2::new(0.0, 6.0),
                            inset: false,
                        },
                    },
                ));
            }
            let b_item = DlItem::content(self.alloc_id(), Rect::size_only(w, h), backdrop);
            if radius > 0.01 {
                local_items.push(DlItem::effect(
                    self.alloc_id(),
                    Rect::size_only(w, h),
                    DlEffect::Clip { path: shape_path.clone(), eo_fill: false },
                    vec![b_item],
                ));
            } else {
                local_items.push(b_item);
            }
            if is_live_glass {
                // Subtle internal meniscus sheen (bright top-left reflection + soft bottom rim bounce).
                let sheen = DlPaint::LinearGradient {
                    stops: vec![
                        GradientStop { color: ColorHdr::from_srgb_f32(1.0, 1.0, 1.0, 0.28), location: 0.0 },
                        GradientStop { color: ColorHdr::from_srgb_f32(1.0, 1.0, 1.0, 0.06), location: 0.36 },
                        GradientStop { color: ColorHdr::from_srgb_f32(1.0, 1.0, 1.0, 0.02), location: 0.72 },
                        GradientStop { color: ColorHdr::from_srgb_f32(1.0, 1.0, 1.0, 0.16), location: 1.0 },
                    ],
                    start: Vec2::new(0.08, 0.0),
                    end: Vec2::new(0.92, 1.0),
                };
                local_items.push(DlItem::content(
                    self.alloc_id(),
                    Rect::size_only(w, h),
                    DlContent::Shape { path: shape_path.clone(), paint: sheen, eo_fill: false },
                ));
            }
        }

        // 3. Background paint (`Visual::BACKGROUND_FILL` gradient/wide color, or `Visual::BACKGROUND` / `AdaptivePaint`).
        if w > 0.0 && h > 0.0 {
            let fill_paint = visual
                .and_then(|v| decode_background_fill(scene, v, w, h))
                .or_else(|| {
                    visible_color(resolve_bg_color(scene, idx, is_dark)).map(DlPaint::Solid)
                });
            if let Some(paint) = fill_paint {
                local_items.push(DlItem::content(
                    self.alloc_id(),
                    Rect::size_only(w, h),
                    DlContent::Shape { path: shape_path.clone(), paint, eo_fill: false },
                ));
            }
        }

        // 4. Text content (`nv.text`).
        if let Some(trow) = scene.words_of::<TextContent>(idx) {
            let text = scene.read_str(trow, TextContent::TEXT);
            if !text.is_empty() && w > 0.0 && h > 0.0 {
                let font_chunk = self.intern_font(&typo);
                // Add a small CoreText bold-width cushion so headless heuristic measurements
                // don't cause premature tail ellipsis on short bold SF labels.
                let pad_w = if typo.font_weight >= 600 { 8.0 } else { 4.0 };
                let text_w = w + pad_w;
                let text_h = h + 2.0;
                local_items.push(DlItem::content(
                    self.alloc_id(),
                    Rect::size_only(text_w, text_h),
                    DlContent::Text(DlText {
                        text: text.to_owned(),
                        font_chunk_index: font_chunk,
                        color: ColorHdr::from_rgba(typo.color),
                        align: typo.align,
                        line_limit: typo.max_lines,
                        line_spacing: typo.line_spacing,
                        tracking: typo.letter_spacing,
                        size: Vec2::new(text_w, text_h),
                    }),
                ));
            }
        }

        // 5. Module leaves (SVG, Canvas, Charts, Gauge, Progress, Toggle, DateText, Image).
        let is_toggle = scene.words_of::<nativeview_toggle::Toggle>(idx).is_some();
        if w > 0.0 && h > 0.0 {
            let seed = self.options.stable_id_seed;
            let mut ids = IdAlloc::new(&mut self.next_id, &mut self.stable_ids, seed);
            local_items.extend(compile_svg_node(scene, idx, w, h, &mut ids));
            local_items.extend(compile_canvas_node(scene, idx, w, h, &mut ids));
            local_items.extend(compile_chart_node(scene, idx, w, h, &mut ids));
            local_items.extend(compile_gauge_node(scene, idx, w, h, &mut ids));
            local_items.extend(compile_progress_node(scene, idx, w, h, &mut ids));
            if is_toggle {
                local_items.extend(compile_toggle_node(scene, idx, w, h, &mut ids));
            }
            if scene.words_of::<nativeview_date_text::DateText>(idx).is_some() {
                let font_chunk = self.intern_font(&typo);
                let mut ids = IdAlloc::new(&mut self.next_id, &mut self.stable_ids, seed);
                if let Some(dt) =
                    compile_date_text_node(scene, idx, w, h, &typo, font_chunk, &mut ids)
                {
                    local_items.push(dt);
                }
            }
            if scene.words_of::<nativeview_image::Image>(idx).is_some() {
                let mut ids = IdAlloc::new(&mut self.next_id, &mut self.stable_ids, seed);
                if let Some(im) = compile_image_node(scene, idx, w, h, &mut self.writer, &mut ids) {
                    local_items.push(im);
                }
            }
        }

        // 6. Children (skipped for `nv.toggle` fallback DOM children).
        if !is_toggle {
            let mut child_indices = scene.children_indices(idx);
            child_indices.sort_by_key(|&c| {
                scene
                    .words_of::<Visual>(c)
                    .and_then(|v| Visual::Z_INDEX.get(v))
                    .unwrap_or(0)
            });
            for child_idx in child_indices {
                let sub = self.compile_node(
                    scene,
                    child_idx,
                    (rect.x, rect.y),
                    &typo,
                    is_dark,
                    discovered_url,
                )?;
                local_items.extend(sub);
            }
        }

        // 7. Border ring painted on top of content via even-odd outer-minus-inner rounded rect.
        // For Liquid Glass nodes, paint a directional 135-deg specular bevel gradient rim.
        if is_live_glass && w > 3.0 && h > 3.0 {
            let rim_w = visual
                .map(|v| Visual::BORDER_WIDTH.get(v))
                .filter(|&bw| bw > 0.0)
                .unwrap_or(1.5);
            let mut pb = RbPathBuilder::new();
            pb.add_rounded_rect(0.0, 0.0, w, h, radius);
            pb.add_rounded_rect(
                rim_w,
                rim_w,
                (w - rim_w * 2.0).max(0.0),
                (h - rim_w * 2.0).max(0.0),
                (radius - rim_w).max(0.0),
            );
            let specular_rim = DlPaint::LinearGradient {
                stops: vec![
                    GradientStop { color: ColorHdr::from_srgb_f32(1.0, 1.0, 1.0, 0.92), location: 0.0 },
                    GradientStop { color: ColorHdr::from_srgb_f32(1.0, 1.0, 1.0, 0.22), location: 0.40 },
                    GradientStop { color: ColorHdr::from_srgb_f32(0.76, 0.90, 1.0, 0.16), location: 0.64 },
                    GradientStop { color: ColorHdr::from_srgb_f32(1.0, 1.0, 1.0, 0.66), location: 1.0 },
                ],
                start: Vec2::new(0.0, 0.0),
                end: Vec2::new(1.0, 1.0),
            };
            local_items.push(DlItem::content(
                self.alloc_id(),
                Rect::size_only(w, h),
                DlContent::Shape {
                    path: DlPath::RbPath(pb.encode_bytes()),
                    paint: specular_rim,
                    eo_fill: true,
                },
            ));
        } else if let Some(v) = visual {
            let bw = Visual::BORDER_WIDTH.get(v);
            if bw > 0.0
                && w > bw * 2.0
                && h > bw * 2.0
                && let Some(bc) = visible_color(resolve_border_color(scene, idx, is_dark))
            {
                let mut pb = RbPathBuilder::new();
                pb.add_rounded_rect(0.0, 0.0, w, h, radius);
                pb.add_rounded_rect(bw, bw, w - bw * 2.0, h - bw * 2.0, (radius - bw).max(0.0));
                local_items.push(DlItem::content(
                    self.alloc_id(),
                    Rect::size_only(w, h),
                    DlContent::Shape {
                        path: DlPath::RbPath(pb.encode_bytes()),
                        paint: DlPaint::Solid(bc),
                        eo_fill: true,
                    },
                ));
            }
        }

        if local_items.is_empty() {
            return Ok(Vec::new());
        }

        // 8. Wrap effects in inside-out order (innermost -> outermost).
        let node_items = self.wrap_node_effects(
            scene,
            idx,
            visual,
            w,
            h,
            shape_path,
            local_items,
            discovered_url,
        )?;

        // Position this node's subtree at `(rel_x, rel_y, w, h)`.
        if node_items.len() == 1 && rel_x == 0.0 && rel_y == 0.0 {
            return Ok(node_items);
        }
        Ok(vec![DlItem::effect(
            self.alloc_id(),
            Rect::new(rel_x, rel_y, w, h),
            DlEffect::Identity,
            node_items,
        )])
    }

    fn resolve_node_shape(
        &self,
        scene: &SceneCursor<'_>,
        visual: Option<&[u32]>,
        w: f32,
        h: f32,
        radius: f32,
        continuous: bool,
    ) -> DlPath {
        if let Some(v) = visual
            && let Some(bw) = scene.read_resource_words(v, Visual::BORDER_SHAPE)
            && let Some(p) = decode_box_shape_words(&bw, w, h)
        {
            return p;
        }
        if radius > 0.01 {
            let r = radius.min(w * 0.5).min(h * 0.5);
            DlPath::RoundedRect {
                rect: Rect::size_only(w, h),
                corner_w: r,
                corner_h: r,
                continuous,
            }
        } else {
            DlPath::Rect(Rect::size_only(w, h))
        }
    }
}

/// High-level helper: parses a staging `.chrono-timeline` template, calls `render_slot` for every
/// `(entry × environment)` slot, and returns the spliced `0xD1561A71` archive bytes.
pub fn splice_archive_with<F>(
    dummy_archive_bytes: &[u8],
    options: ChronoCompileOptions,
    mut render_slot: F,
) -> Result<Vec<u8>, ChronoError>
where
    F: FnMut(
        &ArchiveStateSlot,
        &mut ChronoArchiveCompiler<'_>,
    ) -> Result<CompiledState, ChronoError>,
{
    let template = ArchiveTemplate::from_archive_bytes(dummy_archive_bytes)?;
    let mut compiler = ChronoArchiveCompiler::new(&template, options);
    let mut states = Vec::with_capacity(template.slots.len());
    for slot in &template.slots {
        states.push(render_slot(slot, &mut compiler)?);
    }
    compiler.finish(&states)
}
