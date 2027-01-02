// Shared namespaced test fixture (`<nv/host/testing/sticky_fixture.hpp>`) for C++ and Apple
// `Position::Sticky` and scroll-snap test suites: dense table builder initialized from `NvTableDesc::defaults`
// plus typed `NvSceneView` / `SceneFactsTable` assembly.
#pragma once

#include <nv/generated/nv_tables.generated.h>
#include <nv/host/scene_reader.hpp>
#include <nv/host/table_word.h>

#include <bit>
#include <cstdint>
#include <cstring>
#include <vector>

namespace nv::host::testing {

inline uint32_t length_points_word(float px) noexcept {
  return (std::bit_cast<uint32_t>(px) & ~NV_LENGTH_TAG_MASK) | NV_LENGTH_TAG_POINTS;
}

/// Reusable dense table buffer initialized from `NvTableDesc::defaults`.
struct DenseTableBuf {
  NvTableDesc desc{};
  uint32_t slot = 0u;
  uint32_t cap = 0u;
  std::vector<uint32_t> words;

  DenseTableBuf(const NvTableDesc& d, uint32_t s, uint32_t capacity) : desc(d), slot(s), cap(capacity) {
    words.resize(static_cast<size_t>(cap) * desc.words, 0u);
    if (desc.defaults != nullptr) {
      for (uint32_t i = 0u; i < cap; ++i) {
        std::memcpy(words.data() + static_cast<size_t>(i) * desc.words, desc.defaults,
                    static_cast<size_t>(desc.words) * sizeof(uint32_t));
      }
    }
  }

  void set(uint32_t idx, NvFieldSpec f, uint32_t val) {
    uint32_t wb = 0u, vw = 0u;
    (void)nv_field_opt_encode(f, 1, val, &wb, &vw);
    const uint32_t mask = f.bits >= 32u ? ~uint32_t{0} : ((uint32_t{1} << f.bits) - 1u);
    uint32_t* row = words.data() + static_cast<size_t>(idx) * desc.words;
    row[f.word] = (row[f.word] & ~(mask << f.shift)) | ((wb & mask) << f.shift);
    if (f.opt == NV_OPT_WIDE_BIT) row[f.val_word] = vw;
  }

  void set_f32(uint32_t idx, NvFieldSpec f, float val) { set(idx, f, std::bit_cast<uint32_t>(val)); }

  NvTableView view() const {
    NvTableView tv{};
    tv.key_lo = static_cast<uint32_t>(desc.key);
    tv.key_hi = static_cast<uint32_t>(desc.key >> 32u);
    tv.slot = slot;
    tv.words = desc.words;
    tv.row_count = cap;
    tv.rows = words.data();
    return tv;
  }
};

/// The `NV_BOX_KIND_*` the runtime publishes for a node with this effective `display`.
[[nodiscard]] inline uint8_t box_kind_of_display(uint32_t display) noexcept {
  switch (display) {
    case NV_DISPLAY_NONE: return NV_BOX_KIND_NONE;
    case NV_DISPLAY_CONTENTS: return NV_BOX_KIND_CONTENTS;
    case NV_DISPLAY_BLOCK:
    case NV_DISPLAY_INLINE:
    case NV_DISPLAY_INLINE_BLOCK: return NV_BOX_KIND_FLOW;
    default: return NV_BOX_KIND_BOX;
  }
}

/// Shared typed scene builder with Layout / Visual / Scroll tables, facts, and scroll offsets.
struct StickySceneFixture {
  uint32_t cap;
  std::vector<NvNodeRow> rows;
  std::vector<NvLayoutRect> rects;
  std::vector<uint32_t> children;
  std::vector<uint32_t> dirty;
  std::vector<NvScrollOffset> scrolls;
  DenseTableBuf layout;
  DenseTableBuf visual;
  DenseTableBuf scroll;
  DenseTableBuf transform;
  std::vector<NvTableView> extra_tables;
  std::vector<NvCompositorAnimation> compositor_anims;
  mutable SceneFactsTable facts;
  mutable std::vector<NvTableView> table_views;

  explicit StickySceneFixture(uint32_t capacity)
      : cap(capacity),
        rows(capacity, NvNodeRow{}),
        rects(capacity, NvLayoutRect{}),
        layout(NV_TABLE_LAYOUT_DESC, 0u, capacity),
        visual(NV_TABLE_VISUAL_DESC, 1u, capacity),
        scroll(NV_TABLE_SCROLL_DESC, 2u, capacity),
        transform(NV_TABLE_TRANSFORM_DESC, 3u, capacity) {
    facts.top_layer_states.assign(capacity, NV_TOP_LAYER_STATE_NONE);
    facts.box_kinds.assign(capacity, NV_BOX_KIND_BOX);
    facts.layout_direction.assign(capacity, NV_LAYOUT_DIR_LTR);
  }

  static uint32_t nid(uint32_t idx, uint32_t gen = 1u) noexcept { return (gen << 24u) | idx; }

  void node(uint32_t idx, uint32_t parent_idx, const std::vector<uint32_t>& kids, NvLayoutRect r) {
    NvNodeRow& row = rows[idx];
    row.flags = static_cast<uint8_t>(NV_NODE_ROW_FLAG_LIVE);
    row.generation = 1u;
    row.parent = parent_idx != 0u ? nid(parent_idx) : 0u;
    row.child_off = static_cast<uint32_t>(children.size());
    row.child_len = static_cast<uint32_t>(kids.size());
    row.primary_slot = NV_PRIMARY_SLOT_NONE;
    for (uint32_t k : kids) children.push_back(nid(k));
    rects[idx] = r;
    if (idx > 1u) dirty.push_back(idx);
  }

  void mark_table(uint32_t idx, uint32_t slot) { rows[idx].table_set[slot >> 5u] |= (uint32_t{1} << (slot & 31u)); }
  void set_layout(uint32_t idx, NvFieldSpec f, uint32_t val) {
    layout.set(idx, f, val);
    mark_table(idx, layout.slot);
    if (f.word == NV_TABLE_LAYOUT_DISPLAY.word && f.shift == NV_TABLE_LAYOUT_DISPLAY.shift)
      facts.box_kinds[idx] = box_kind_of_display(val);
  }
  void set_visual(uint32_t idx, NvFieldSpec f, uint32_t val) { visual.set(idx, f, val); mark_table(idx, visual.slot); }
  void set_scroll(uint32_t idx, NvFieldSpec f, uint32_t val) { scroll.set(idx, f, val); mark_table(idx, scroll.slot); }
  void set_scroll_f32(uint32_t idx, NvFieldSpec f, float val) { scroll.set_f32(idx, f, val); mark_table(idx, scroll.slot); }
  void set_transform(uint32_t idx, NvFieldSpec f, uint32_t val) { transform.set(idx, f, val); mark_table(idx, transform.slot); }
  void set_transform_f32(uint32_t idx, NvFieldSpec f, float val) { transform.set_f32(idx, f, val); mark_table(idx, transform.slot); }
  void add_scroll_offset(uint32_t idx, float sx, float sy) { scrolls.push_back(NvScrollOffset{nid(idx), sx, sy}); }
  void add_compositor_anim(uint32_t idx, uint8_t prop) {
    NvCompositorAnimation a{};
    a.node_id = nid(idx);
    a.property = prop;
    compositor_anims.push_back(a);
  }

  NvSceneView view() const {
    table_views = {layout.view(), visual.view(), scroll.view(), transform.view()};
    table_views.insert(table_views.end(), extra_tables.begin(), extra_tables.end());
    NvSceneView v{};
    v.schema_hash = NV_RUNTIME_SCHEMA_HASH;
    v.frame_id = 1u;
    v.node_capacity = cap;
    v.rows = rows.data();
    v.rects = rects.data();
    facts.bind(v);
    v.children_slab = children.data();
    v.children_slab_len = static_cast<uint32_t>(children.size());
    v.dirty_indices = dirty.data();
    v.dirty_count = static_cast<uint32_t>(dirty.size());
    v.scroll_offsets = scrolls.data();
    v.scroll_count = static_cast<uint32_t>(scrolls.size());
    v.tables = table_views.data();
    v.table_count = static_cast<uint32_t>(table_views.size());
    v.compositor_animations = compositor_anims.empty() ? nullptr : compositor_anims.data();
    v.compositor_animation_count = static_cast<uint32_t>(compositor_anims.size());
    return v;
  }
};

}  // namespace nv::host::testing
