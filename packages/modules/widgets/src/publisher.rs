//! Zero-Taffy exhaustive [`WidgetScenePublisher`] publishing standard `NveSceneView` frames
//! (`[INV:single-scene-abi]`) with hard cross-platform widget budgets enforced non-destructively.

use nve_abi::table::{FieldKind, NveTableView, TableKey};
use nve_abi::{
    ByteLen, NveLayoutRect, NveNodeRow, NveSceneFact, NveSceneView, SceneFact, NVE_BOX_KIND_BOX,
    NVE_BOX_KIND_CONTENTS, NVE_BOX_KIND_NONE, NVE_RUNTIME_SCHEMA_HASH,
};
use nve_hash::Key64;
use nve_store::{ChangeSet, NodeId, NodeStore, ResourceId, Rgba};
use nve_tables::tables::{
    AdaptivePaint, Display, Image, ImageSrc, ImageSrcView, Layout, SystemColor,
};

use crate::producer::{BudgetKind, WidgetError};

/// Maximum widget tree nesting depth (`0` = root, `8` = deepest allowed descendant).
///
/// Leaves 2 levels below Android AOSP's `RemoteViews.MAX_NESTED_VIEWS = 10` for root card +
/// launcher wrapper.
pub const MAX_WIDGET_DEPTH: usize = 8;

/// Maximum live widget nodes after pruning `nve.toggle` fallback descendants.
pub const MAX_WIDGET_NODES: usize = 64;

/// Maximum serialized byte size of an `SvgPicture` flat-op stream (`2 KiB`).
pub const MAX_SVG_OP_BYTES: usize = 2_048;

/// Canonical `FlatResource::KIND` key of `nve-svg`'s `SvgPicture` resource (referenced by key
/// so `nve-widgets` stays zero-dependency on `nve-svg`).
pub const SVG_PICTURE_RESOURCE_KIND: Key64 = Key64::of("nve.res.svg_picture");

/// Canonical `TableKey` of `nve-toggle`'s `Toggle` table (referenced by key so `nve-widgets`
/// stays zero-dependency on `nve-toggle`).
pub const TOGGLE_TABLE_KEY: TableKey = Key64::of("nve.toggle");

const FACTS: usize = SceneFact::ALL.len();

/// Reusable zero-Taffy scene publisher producing `NveSceneView`s accepted by Rust, C++, Swift,
/// and Java `SceneReader::open()` with zero steady-state allocations across batch entries.
pub struct WidgetScenePublisher {
    facts: Box<[NveSceneFact; FACTS]>,
    fact_scalars: Box<[u32; FACTS]>,
    rects: Vec<NveLayoutRect>,
    published_tables: Vec<NveTableView>,
    published_dirty_buf: Vec<u32>,
    dirty_resources: Vec<u32>,
    box_kinds: Vec<u8>,
    zero_u8_slab: Vec<u8>,
    zero_f32x4_slab: Vec<[f32; 4]>,
    zero_u32_slab: Vec<u32>,
    walk_stack: Vec<(NodeId, usize)>,
    empty_changes: ChangeSet,
    scene_epoch: u32,
    frame_id: u64,
    published_view: NveSceneView,
}

impl Default for WidgetScenePublisher {
    fn default() -> Self {
        Self::new()
    }
}

impl WidgetScenePublisher {
    /// Creates a new reusable publisher with `scene_epoch = 1` and heap-pinned `SceneFact` slabs.
    pub fn new() -> Self {
        Self {
            facts: Box::new([NveSceneFact::default(); FACTS]),
            fact_scalars: Box::new([0u32; FACTS]),
            rects: Vec::new(),
            published_tables: Vec::new(),
            published_dirty_buf: Vec::new(),
            dirty_resources: Vec::new(),
            box_kinds: Vec::new(),
            zero_u8_slab: Vec::new(),
            zero_f32x4_slab: Vec::new(),
            zero_u32_slab: Vec::new(),
            walk_stack: Vec::with_capacity(MAX_WIDGET_NODES),
            empty_changes: ChangeSet::default(),
            scene_epoch: 1,
            frame_id: 0,
            published_view: NveSceneView::default(),
        }
    }

    /// Monotonic frame id of the most recently published scene (`0` before first publish).
    #[inline]
    pub const fn frame_id(&self) -> u64 {
        self.frame_id
    }

    /// Current scene epoch (`>= 1`).
    #[inline]
    pub const fn scene_epoch(&self) -> u32 {
        self.scene_epoch
    }

    /// Advances the scene epoch (e.g. after switching widget kind/config).
    #[inline]
    pub fn bump_epoch(&mut self) {
        self.scene_epoch = self.scene_epoch.saturating_add(1).max(1);
    }

    /// Returns the most recently published `NveSceneView`.
    #[inline]
    pub const fn published_view(&self) -> &NveSceneView {
        &self.published_view
    }

    /// Validates widget budgets non-destructively and publishes `store` as a valid `NveSceneView`.
    ///
    /// The returned `&NveSceneView` borrows `self` and `store`'s slabs until `store` is mutated
    /// or `publish` is called again.
    pub fn publish(&mut self, store: &NodeStore) -> Result<&NveSceneView, WidgetError> {
        self.validate_budgets(store)?;

        let rows_slice = store.node_rows();
        let cap = rows_slice.len();

        resize_zeroed(&mut self.rects, cap, NveLayoutRect::default());
        resize_zeroed(&mut self.box_kinds, cap, NVE_BOX_KIND_BOX);
        resize_zeroed(&mut self.zero_u8_slab, cap, 0u8);
        resize_zeroed(&mut self.zero_f32x4_slab, cap, [0.0f32; 4]);
        resize_zeroed(&mut self.zero_u32_slab, cap, 0u32);

        for (idx, row) in rows_slice.iter().enumerate().skip(1) {
            if !row.is_live() {
                self.box_kinds[idx] = NVE_BOX_KIND_BOX;
                continue;
            }
            let id = NodeId::new(idx as u32, row.generation);
            self.box_kinds[idx] = match store.try_row::<Layout>(id).map(|l| l.display()) {
                Some(Display::None) => NVE_BOX_KIND_NONE,
                Some(Display::Contents) => NVE_BOX_KIND_CONTENTS,
                _ => NVE_BOX_KIND_BOX,
            };
        }

        // Exhaustive match over `SceneFact::ALL` — NO wildcard `_` arm.
        for (slot, fact) in SceneFact::ALL.into_iter().enumerate() {
            self.facts[slot] = match fact {
                SceneFact::TopLayerStates => per_node_bytes_fact(fact, &self.zero_u8_slab, cap),
                SceneFact::CloseTarget => {
                    self.fact_scalars[slot] = 0;
                    fact.entry(1, (&raw const self.fact_scalars[slot]).cast::<u8>())
                }
                SceneFact::TopmostModal => {
                    self.fact_scalars[slot] = 0;
                    fact.entry(1, (&raw const self.fact_scalars[slot]).cast::<u8>())
                }
                SceneFact::BoxKinds => per_node_bytes_fact(fact, &self.box_kinds, cap),
                SceneFact::Focusable => per_node_bytes_fact(fact, &self.zero_u8_slab, cap),
                SceneFact::ImageDestRect => {
                    per_node_typed_fact(fact, &self.zero_f32x4_slab, cap)
                }
                SceneFact::ValueGeneration => per_node_typed_fact(fact, &self.zero_u32_slab, cap),
            };
        }

        store.publish_table_views(
            &self.empty_changes,
            &mut self.published_tables,
            &mut self.published_dirty_buf,
        );
        self.dirty_resources.clear();

        self.frame_id = self.frame_id.wrapping_add(1).max(1);

        let text_slab = store.text_slab();
        let children_slab = store.children_slab();

        self.published_view = NveSceneView {
            schema_hash: NVE_RUNTIME_SCHEMA_HASH,
            frame_id: self.frame_id,
            node_capacity: cap as u32,
            dirty_count: 0,
            removed_count: 0,
            text_slab_len: text_slab.len() as u32,
            children_slab_len: children_slab.len() as u32,
            table_count: self.published_tables.len() as u32,
            scroll_count: 0,
            scene_epoch: self.scene_epoch,
            dirty_resource_count: self.dirty_resources.len() as u32,
            moved_count: 0,
            paragraph_count: 0,
            paragraph_run_count: 0,
            paragraph_text_len: ByteLen(0),
            command_count: 0,
            command_bytes_len: ByteLen(0),
            overlay_count: 0,
            // `NodeRow` and `NveNodeRow` are compile-time locked bit-for-bit identical in `nve-store`.
            rows: slab_ptr(rows_slice).cast::<NveNodeRow>(),
            rects: slab_ptr(&self.rects),
            text_slab: slab_ptr(text_slab),
            // `NodeId` is `#[repr(transparent)]` over `u32`.
            children_slab: slab_ptr(children_slab).cast::<u32>(),
            dirty_indices: core::ptr::null(),
            removed_ids: core::ptr::null(),
            tables: slab_ptr(&self.published_tables),
            scroll_offsets: core::ptr::null(),
            dirty_resources: slab_ptr(&self.dirty_resources),
            moved_indices: core::ptr::null(),
            node_to_paragraph: core::ptr::null(),
            paragraphs: core::ptr::null(),
            paragraph_runs: core::ptr::null(),
            paragraph_text: core::ptr::null(),
            commands: core::ptr::null(),
            command_bytes: core::ptr::null(),
            overlays: core::ptr::null(),
            facts: self.facts.as_ptr(),
            fact_count: FACTS as u32,
        };

        Ok(&self.published_view)
    }

    /// Non-destructively enforces `MAX_WIDGET_DEPTH`, `MAX_WIDGET_NODES` (pruning `nve.toggle`
    /// fallback descendants before counting), `MAX_SVG_OP_BYTES`, and the inline raster ban.
    fn validate_budgets(&mut self, store: &NodeStore) -> Result<(), WidgetError> {
        self.walk_stack.clear();
        if !store.is_live(NodeId::ROOT) {
            return Ok(());
        }

        let toggle_slot = store
            .table_slots()
            .find(|&slot| store.table_key(slot) == Some(TOGGLE_TABLE_KEY));
        let resources = store.resources();
        let mut live_count = 0usize;

        self.walk_stack.push((NodeId::ROOT, 0));
        while let Some((node, depth)) = self.walk_stack.pop() {
            if !store.is_live(node) {
                continue;
            }
            if depth > MAX_WIDGET_DEPTH {
                return Err(WidgetError::BudgetExceeded {
                    kind: BudgetKind::Depth,
                    actual: depth,
                    limit: MAX_WIDGET_DEPTH,
                });
            }
            live_count += 1;
            if live_count > MAX_WIDGET_NODES {
                return Err(WidgetError::BudgetExceeded {
                    kind: BudgetKind::Nodes,
                    actual: live_count,
                    limit: MAX_WIDGET_NODES,
                });
            }

            // Enforce inline raw raster bitmap ban on `nve.image`.
            if let Some(img) = store.try_row::<Image>(node) {
                let src_id = img.src();
                if let Some(src) = store.resource::<ImageSrc>(src_id) {
                    match src {
                        ImageSrcView::EncodedBytes(_) => {
                            return Err(WidgetError::InlineRasterForbidden);
                        }
                        ImageSrcView::Url(url) => {
                            let trimmed = url.trim_start();
                            if starts_with_ascii_ci(trimmed, "data:image/")
                                && !starts_with_ascii_ci(trimmed, "data:image/svg+xml")
                            {
                                return Err(WidgetError::InlineRasterForbidden);
                            }
                        }
                    }
                }
            }

            // Enforce `MAX_SVG_OP_BYTES` on any `SvgPicture` resource referenced by this node
            // without depending on `nve-svg`.
            for slot in store.table_slots() {
                if !store.has_slot(node, slot) {
                    continue;
                }
                let Some(desc) = store.table_desc(slot) else {
                    continue;
                };
                let Some(words) = store.words(node, slot) else {
                    continue;
                };
                for field in desc.fields {
                    if field.kind != FieldKind::Resource {
                        continue;
                    }
                    let word_idx = field.word as usize;
                    let Some(&raw_id) = words.get(word_idx) else {
                        continue;
                    };
                    let rid = ResourceId(raw_id);
                    if rid.is_none() {
                        continue;
                    }
                    if resources.is_live_with_kind(rid, SVG_PICTURE_RESOURCE_KIND) {
                        let byte_len = resources.payload_bytes(rid).map_or(0, <[u8]>::len);
                        if byte_len > MAX_SVG_OP_BYTES {
                            return Err(WidgetError::BudgetExceeded {
                                kind: BudgetKind::SvgOpBytes,
                                actual: byte_len,
                                limit: MAX_SVG_OP_BYTES,
                            });
                        }
                    }
                }
            }

            // Prune `nve.toggle` fallback descendants without mutating `store`.
            if toggle_slot.is_some_and(|s| store.has_slot(node, s)) {
                continue;
            }

            let children = store.children(node);
            let next_depth = depth + 1;
            for &child in children.iter().rev() {
                self.walk_stack.push((child, next_depth));
            }
        }

        Ok(())
    }
}

/// Optional `<500 ns` stock Light-theme RGBA token-match fallback for legacy nodes that lack an
/// explicit `nve.adaptive_paint` row.
///
/// Returns `SystemColor::None` when the node already carries `AdaptivePaint` or when `rgba` does
/// not match a known stock Light-theme token.
#[inline]
pub fn fallback_system_color_for_node(
    store: &NodeStore,
    node: NodeId,
    rgba: Rgba,
) -> SystemColor {
    if store.has::<AdaptivePaint>(node) {
        return SystemColor::None;
    }
    match_stock_light_theme_rgba(rgba)
}

/// Constant-time exact-RGBA lookup mapping stock Light-theme surface/text/border/status colors
/// onto semantic [`SystemColor`] roles (`<500 ns`, zero allocations).
#[inline]
pub const fn match_stock_light_theme_rgba(rgba: Rgba) -> SystemColor {
    // Stock Light surface/label/border/status tokens from `Theme::LIGHT` & common light presets.
    match rgba.0 {
        0xFFFF_FFFF => SystemColor::SurfaceBase,
        0xF8FA_FCFF | 0xF9FA_FBFF | 0xF5F7_FAFF | 0xF4F4_F5FF => SystemColor::SurfaceSubtle,
        0xF1F5_F9FF | 0xF3F4_F6FF => SystemColor::SurfaceCanvas,
        0x0F17_2AFF | 0x1118_27FF | 0x1818_1BFF | 0x0000_00FF => SystemColor::LabelPrimary,
        0x4755_69FF | 0x4B55_63FF | 0x5252_5BFF => SystemColor::LabelSecondary,
        0x6474_8BFF | 0x6B72_80FF | 0x7171_7AFF => SystemColor::LabelTertiary,
        0xE2E8_F0FF | 0xE5E7_EBFF | 0xE4E4_E7FF => SystemColor::BorderSubtle,
        0xCBD5_E1FF | 0xD1D5_DBFF | 0xD4D4_D8FF => SystemColor::BorderStrong,
        0x2563_EBFF | 0x007A_FFFF | 0x3B82_F6FF => SystemColor::Accent,
        0x16A3_4AFF | 0x22C5_5EFF => SystemColor::Success,
        0xD977_06FF | 0xF59E_0BFF => SystemColor::Warning,
        0xDC26_26FF | 0xEF44_44FF => SystemColor::Danger,
        0x0284_C7FF | 0x0EA5_E9FF => SystemColor::Info,
        _ => SystemColor::None,
    }
}

#[inline]
fn starts_with_ascii_ci(haystack: &str, prefix: &str) -> bool {
    haystack
        .as_bytes()
        .get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix.as_bytes()))
}

#[inline]
fn slab_ptr<T>(slice: &[T]) -> *const T {
    if slice.is_empty() {
        core::ptr::null()
    } else {
        slice.as_ptr()
    }
}

#[inline]
fn resize_zeroed<T: Copy>(buf: &mut Vec<T>, len: usize, zero: T) {
    buf.clear();
    buf.resize(len, zero);
}

#[inline]
fn per_node_bytes_fact(fact: SceneFact, bytes: &[u8], cap: usize) -> NveSceneFact {
    if cap == 0 {
        fact.entry(0, core::ptr::null())
    } else {
        fact.entry(cap as u32, bytes.as_ptr())
    }
}

#[inline]
fn per_node_typed_fact<T>(fact: SceneFact, slice: &[T], cap: usize) -> NveSceneFact {
    if cap == 0 {
        fact.entry(0, core::ptr::null())
    } else {
        fact.entry(cap as u32, slice.as_ptr().cast::<u8>())
    }
}
