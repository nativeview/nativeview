//! Zero-Taffy exhaustive [`WidgetScenePublisher`] publishing standard `NveSceneView` frames
//! (`[INV:single-scene-abi]`) with hard cross-platform widget budgets enforced non-destructively.

use nve_abi::table::{NveTableView, TableKey};
use nve_abi::{
    slab_ptr, ByteLen, NveLayoutRect, NveNodeRow, NveSceneFact, NveSceneView, SceneFact,
    NVE_BOX_KIND_BOX, NVE_BOX_KIND_CONTENTS, NVE_BOX_KIND_NONE, NVE_RUNTIME_SCHEMA_HASH,
};
use nve_adaptive_paint::{AdaptivePaint, SystemColor};
use nve_hash::Key64;
use nve_store::{ChangeSet, NodeId, NodeStore, ResourceId, Rgba, TableSlot};
use nve_tables::tables::{Display, Layout};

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

/// Canonical `FlatResource::KIND` key of `nve-image`'s `ImageSrc` resource (referenced by key
/// so `nve-widgets` stays zero-dependency on `nve-image`).
pub const IMAGE_SRC_RESOURCE_KIND: Key64 = Key64::of("nve.res.image_src");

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
    published_dirty_buf: Vec<NodeId>,
    box_kinds: Vec<u8>,
    zero_u8_slab: Vec<u8>,
    zero_u32_slab: Vec<u32>,
    resource_fields: Vec<(TableSlot, usize)>,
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
            box_kinds: Vec::new(),
            zero_u8_slab: Vec::new(),
            zero_u32_slab: Vec::new(),
            resource_fields: Vec::new(),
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

    /// Validates widget budgets non-destructively and publishes `store` as a valid `NveSceneView`.
    ///
    /// The returned `&'a NveSceneView` ties both `self` and `store` to `'a`, preventing `store`
    /// from being mutated or dropped while the published view is borrowed.
    pub fn publish<'a>(&'a mut self, store: &'a NodeStore) -> Result<&'a NveSceneView, WidgetError> {
        self.validate_budgets(store)?;

        let rows_slice = store.node_rows();
        let cap = rows_slice.len();

        ensure_zero_slab(&mut self.rects, cap, NveLayoutRect::default());
        ensure_zero_slab(&mut self.box_kinds, cap, NVE_BOX_KIND_BOX);
        ensure_zero_slab(&mut self.zero_u8_slab, cap, 0u8);
        ensure_zero_slab(&mut self.zero_u32_slab, cap, 0u32);

        if cap > 0 {
            self.box_kinds[0] = NVE_BOX_KIND_BOX;
        }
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
                SceneFact::ValueGeneration => per_node_typed_fact(fact, &self.zero_u32_slab, cap),
            };
        }

        store.publish_table_views(
            &self.empty_changes,
            &mut self.published_tables,
            &mut self.published_dirty_buf,
        );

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
            dirty_resource_count: 0,
            moved_count: 0,
            paragraph_count: 0,
            paragraph_run_count: 0,
            paragraph_text_len: ByteLen(0),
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
            dirty_resources: core::ptr::null(),
            moved_indices: core::ptr::null(),
            node_to_paragraph: core::ptr::null(),
            paragraphs: core::ptr::null(),
            paragraph_runs: core::ptr::null(),
            paragraph_text: core::ptr::null(),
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
        self.resource_fields.clear();
        for slot in store.table_slots() {
            let Some(desc) = store.table_desc(slot) else {
                continue;
            };
            let mut mask = desc.resource_words;
            while mask != 0 {
                let word_idx = mask.trailing_zeros() as usize;
                self.resource_fields.push((slot, word_idx));
                mask &= mask - 1;
            }
        }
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

            // Enforce inline raw raster ban (`nve.res.image_src`) and `MAX_SVG_OP_BYTES`
            // (`nve.res.svg_picture`) on any resource referenced by this node without depending
            // on `nve-image` or `nve-svg`.
            for &(slot, word_idx) in &self.resource_fields {
                if !store.has_slot(node, slot) {
                    continue;
                }
                let Some(words) = store.words(node, slot) else {
                    continue;
                };
                let Some(&raw_id) = words.get(word_idx) else {
                    continue;
                };
                let rid = ResourceId(raw_id);
                if rid.is_none() {
                    continue;
                }
                if resources.is_live_with_kind(rid, IMAGE_SRC_RESOURCE_KIND) {
                    let bytes = resources.payload_bytes(rid).ok_or_else(|| {
                        WidgetError::Codec("nve.res.image_src resource has no payload".into())
                    })?;
                    if bytes.len() < 8 {
                        return Err(WidgetError::Codec(format!(
                            "nve.res.image_src payload truncated ({} < 8 bytes)",
                            bytes.len()
                        )));
                    }
                    let tag = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
                    match tag {
                        1 => return Err(WidgetError::InlineRasterForbidden),
                        0 => {
                            let len = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]])
                                as usize;
                            let url_bytes = 8usize
                                .checked_add(len)
                                .and_then(|end| bytes.get(8..end))
                                .ok_or_else(|| {
                                    WidgetError::Codec(format!(
                                        "nve.res.image_src URL length {len} exceeds payload ({} bytes)",
                                        bytes.len()
                                    ))
                                })?;
                            let url = core::str::from_utf8(url_bytes).map_err(|_| {
                                WidgetError::Codec("nve.res.image_src URL is not valid UTF-8".into())
                            })?;
                            let trimmed = url.trim_start();
                            if starts_with_ascii_ci(trimmed, "data:image/svg+xml") {
                                if trimmed.len() > MAX_SVG_OP_BYTES {
                                    return Err(WidgetError::BudgetExceeded {
                                        kind: BudgetKind::SvgOpBytes,
                                        actual: trimmed.len(),
                                        limit: MAX_SVG_OP_BYTES,
                                    });
                                }
                            } else if starts_with_ascii_ci(trimmed, "data:image/") {
                                return Err(WidgetError::InlineRasterForbidden);
                            }
                        }
                        other => {
                            return Err(WidgetError::Codec(format!(
                                "nve.res.image_src has unknown tag {other}"
                            )));
                        }
                    }
                } else if resources.is_live_with_kind(rid, SVG_PICTURE_RESOURCE_KIND) {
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
    // Stock Light tokens aligned with `default_system_fallbacks` in `nve-adaptive-paint` + common light
    // presets. Matched by `(r, g, b, a)` channels because `Rgba` stores `r | g<<8 | b<<16 | a<<24`.
    match (rgba.r(), rgba.g(), rgba.b(), rgba.a()) {
        (0xFF, 0xFF, 0xFF, 0xFF) => SystemColor::SurfaceBase,
        (0xF8, 0xFA, 0xFC, 0xFF)
        | (0xF9, 0xFA, 0xFB, 0xFF)
        | (0xF5, 0xF7, 0xFA, 0xFF) => SystemColor::SurfaceCanvas,
        (0xF1, 0xF5, 0xF9, 0xFF)
        | (0xF3, 0xF4, 0xF6, 0xFF)
        | (0xF4, 0xF4, 0xF5, 0xFF) => SystemColor::SurfaceSubtle,
        (0x0F, 0x17, 0x2A, 0xFF)
        | (0x11, 0x18, 0x27, 0xFF)
        | (0x18, 0x18, 0x1B, 0xFF)
        | (0x00, 0x00, 0x00, 0xFF) => SystemColor::LabelPrimary,
        (0x47, 0x55, 0x69, 0xFF)
        | (0x4B, 0x55, 0x63, 0xFF)
        | (0x52, 0x52, 0x5B, 0xFF) => SystemColor::LabelSecondary,
        (0x64, 0x74, 0x8B, 0xFF)
        | (0x6B, 0x72, 0x80, 0xFF)
        | (0x71, 0x71, 0x7A, 0xFF) => SystemColor::LabelTertiary,
        (0xE2, 0xE8, 0xF0, 0xFF)
        | (0xE5, 0xE7, 0xEB, 0xFF)
        | (0xE4, 0xE4, 0xE7, 0xFF) => SystemColor::BorderSubtle,
        (0x94, 0xA3, 0xB8, 0xFF)
        | (0xCB, 0xD5, 0xE1, 0xFF)
        | (0xD1, 0xD5, 0xDB, 0xFF)
        | (0xD4, 0xD4, 0xD8, 0xFF) => SystemColor::BorderStrong,
        (0x25, 0x63, 0xEB, 0xFF)
        | (0x00, 0x7A, 0xFF, 0xFF)
        | (0x3B, 0x82, 0xF6, 0xFF) => SystemColor::Accent,
        (0xDB, 0xEA, 0xFE, 0xFF) => SystemColor::AccentSubtle,
        (0x16, 0xA3, 0x4A, 0xFF) | (0x22, 0xC5, 0x5E, 0xFF) => SystemColor::Success,
        (0xD9, 0x77, 0x06, 0xFF) | (0xF5, 0x9E, 0x0B, 0xFF) => SystemColor::Warning,
        (0xDC, 0x26, 0x26, 0xFF) | (0xEF, 0x44, 0x44, 0xFF) => SystemColor::Danger,
        (0x02, 0x84, 0xC7, 0xFF) | (0x0E, 0xA5, 0xE9, 0xFF) => SystemColor::Info,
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
fn ensure_zero_slab<T: Copy>(buf: &mut Vec<T>, len: usize, zero: T) {
    if buf.len() != len {
        buf.resize(len, zero);
    }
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

#[cfg(test)]
mod tests {
    use nve_store::{FlatResource, NveTable, Res, ValidatedWords};

    use super::*;

    /// Test-only unvalidated `nve.res.image_src` resource allowing injection of arbitrary raw
    /// words so `WidgetScenePublisher` fail-closed parsing is exercised directly.
    #[derive(Clone)]
    struct RawImageSrc(Vec<u32>);

    impl FlatResource for RawImageSrc {
        const KIND: Key64 = IMAGE_SRC_RESOURCE_KIND;
        type View<'a> = &'a [u32];

        fn write_words(&self, out: &mut Vec<u32>) -> bool {
            out.extend_from_slice(&self.0);
            true
        }

        fn validate(_words: &[u32]) -> bool {
            true
        }

        fn view(words: ValidatedWords<'_, Self>) -> Self::View<'_> {
            words.as_slice()
        }
    }

    #[derive(NveTable)]
    #[nve_table(name = "nve.test.raw_image", storage = "sparse", flags = "publish")]
    struct RawImageTable {
        #[effect(paint)]
        #[allow(dead_code)]
        src: Res<RawImageSrc>,
    }

    fn publish_raw_image_src(words: Vec<u32>) -> Result<(), WidgetError> {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        {
            let mut tx = store.tx();
            let n = tx.create();
            tx.set_children(NodeId::ROOT, &[n]);
            tx.edit::<RawImageTable>(n).src(Some(RawImageSrc(words)));
            tx.commit_into(&mut changes);
        }
        let mut publisher = WidgetScenePublisher::new();
        publisher.publish(&store).map(|_| ())
    }

    #[test]
    fn malformed_image_src_payloads_fail_closed() {
        // 1. Truncated header (< 8 bytes).
        assert!(matches!(
            publish_raw_image_src(vec![0u32]),
            Err(WidgetError::Codec(ref m)) if m.contains("truncated")
        ));
        // 2. Invalid tag (> 1).
        assert!(matches!(
            publish_raw_image_src(vec![2u32, 0u32]),
            Err(WidgetError::Codec(ref m)) if m.contains("unknown tag")
        ));
        // 3. Out-of-bounds URL length.
        assert!(matches!(
            publish_raw_image_src(vec![0u32, 64u32, 0x6162_6364]),
            Err(WidgetError::Codec(ref m)) if m.contains("exceeds payload")
        ));
        // 4. `len = u32::MAX` (would overflow `8 + len` on 32-bit `usize`).
        assert!(matches!(
            publish_raw_image_src(vec![0u32, u32::MAX, 0u32]),
            Err(WidgetError::Codec(ref m)) if m.contains("exceeds payload")
        ));
        // 5. Invalid UTF-8 bytes in URL.
        assert!(matches!(
            publish_raw_image_src(vec![0u32, 2u32, 0x0000_FFFF]),
            Err(WidgetError::Codec(ref m)) if m.contains("UTF-8")
        ));
        // 6. Inline raster (`tag == 1`) remains forbidden.
        assert_eq!(publish_raw_image_src(vec![1u32, 0u32]), Err(WidgetError::InlineRasterForbidden));
        // 7. Valid URL passes cleanly.
        assert!(publish_raw_image_src(vec![0u32, 4u32, u32::from_le_bytes(*b"http")]).is_ok());
    }
}
