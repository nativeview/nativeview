#pragma once

// Shared CSS 2.1 Appendix E / CSS Transforms / CSS Positioned Layout stacking classification and
// cross-parent `z-index` promotion resolution for native view hosts (UIKit, AppKit, etc.).
// Mirrors `packages/core/layout/src/scene/stacking/style.rs` so native view trees match core.

#include <nv/generated/nv_tables.generated.h>
#include <nv/host/bound_table.hpp>
#include <nv/host/detail/retained_tree_helpers.hpp>
#include <nv/host/scene_nodes.hpp>
#include <nv/host/scene_reader.hpp>
#include <nv/host/sticky.hpp>
#include <nv/host/transform.hpp>

#include <algorithm>
#include <array>
#include <cmath>
#include <cstdint>
#include <optional>
#include <span>
#include <unordered_map>
#include <unordered_set>
#include <utility>
#include <vector>

namespace nv::host {

inline constexpr Key64 kGlassStackingTableKey = Key64::of("nv.glass");

/// Returns `true` when `index` carries a table registered with `table_flags::STACKING_CONTEXT`
/// (resolved once per scene into `SceneTables::stacking_context_slots`).
[[nodiscard]] inline bool has_stacking_context_table(const SceneReader& scene,
                                                     const SceneTables& tables,
                                                     uint32_t index) noexcept {
  const NvNodeRow* row = scene.row(index);
  return row != nullptr && tables.has_stacking_context_table(*row);
}

/// Returns `true` when compositor-offloaded animation channel `prop` animates a CSS transform.
[[nodiscard]] constexpr bool compositor_anim_is_transform(uint8_t prop) noexcept {
  return prop == NV_COMP_ANIM_PROP_TRANSLATE_X || prop == NV_COMP_ANIM_PROP_TRANSLATE_Y ||
         prop == NV_COMP_ANIM_PROP_SCALE_X || prop == NV_COMP_ANIM_PROP_SCALE_Y ||
         prop == NV_COMP_ANIM_PROP_ROTATE_DEG;
}

/// Returns `true` when compositor-offloaded animation channel `prop` creates a stacking context
/// (`opacity` or any CSS transform channel, matching `packages/core/layout/src/scene/stacking/style.rs`).
[[nodiscard]] constexpr bool compositor_anim_creates_sc(uint8_t prop) noexcept {
  return compositor_anim_is_transform(prop) || prop == NV_COMP_ANIM_PROP_OPACITY;
}

/// Resolved stacking & containment role of one live box node in a published scene.
struct StackingNodeInfo {
  bool creates_sc = false;
  bool is_positioned = false;
  bool has_explicit_z = false;
  int32_t effective_z = 0;
  bool clips_or_scrolls = false;
  bool has_transform = false;

  /// True for CSS 2.1 Appendix E Step 8 boxes: positioned or stacking-context boxes with `effective_z == 0`.
  [[nodiscard]] constexpr bool is_step8() const noexcept {
    return effective_z == 0 && (is_positioned || creates_sc);
  }

  /// CSS 2.1 Appendix E paint rank:
  /// `effective_z < 0` (< 0) < static in-flow non-SC (0) < Step 8 (1) < `effective_z > 0` (>= 2).
  [[nodiscard]] constexpr int64_t paint_rank() const noexcept {
    if (effective_z != 0) return static_cast<int64_t>(effective_z) * 2;
    return is_step8() ? int64_t{1} : int64_t{0};
  }
};

/// Returns `true` when `index` is a CSS Flex/InlineFlex/Grid container (whose items obey `order`).
[[nodiscard]] inline bool is_ordered_layout_container(const SceneReader& scene,
                                                      const SceneTables& tables,
                                                      uint32_t index) noexcept {
  const NvNodeRow* row = scene.row(index);
  if (row == nullptr || !scene.is_live(index)) return false;
  const RowRef lr = tables.layout.at(index, *row);
  const uint32_t d = lr.present() ? lr.bits(NV_TABLE_LAYOUT_DISPLAY) : NV_DISPLAY_FLEX;
  return d == NV_DISPLAY_FLEX || d == NV_DISPLAY_INLINE_FLEX || d == NV_DISPLAY_GRID;
}

/// Returns the CSS Flexbox/Grid `order` of `index` (defaults to `0`).
[[nodiscard]] inline int32_t node_layout_order(const SceneReader& scene,
                                               const SceneTables& tables,
                                               uint32_t index) noexcept {
  const NvNodeRow* row = scene.row(index);
  if (row == nullptr || !scene.is_live(index)) return 0;
  const RowRef lr = tables.layout.at(index, *row);
  return lr.present() ? lr.i32(NV_TABLE_LAYOUT_ORDER) : 0;
}

[[nodiscard]] inline bool is_translucent_opacity(float opacity) noexcept {
  return std::isfinite(opacity) && opacity < (1.0f - 1e-4f);
}

[[nodiscard]] inline bool overflow_clips_children(uint32_t overflow) noexcept {
  return overflow != NV_OVERFLOW_VISIBLE;
}

/// Nearest box ancestor index of `index` (skipping `display: contents` wrappers), or `0` at root.
[[nodiscard]] inline uint32_t stacking_box_parent_index(const SceneReader& scene, uint32_t index) noexcept {
  const NvNodeRow* row = scene.row(index);
  if (row == nullptr || index == kRootIndex) return 0u;
  const uint32_t pid = box_parent(scene, index, *row);
  return pid != 0u ? node_index(pid) : 0u;
}

/// Classifies stacking-context creation, CSS effective `z-index`, and clip/scroll containment for
/// `index`, matching `classify_node_sc_with_parent_display` in `packages/core/layout`.
[[nodiscard]] inline StackingNodeInfo classify_stacking_node(const SceneReader& scene,
                                                             const SceneTables& tables,
                                                             uint32_t index) noexcept {
  StackingNodeInfo out{};
  const NvNodeRow* row = scene.row(index);
  if (row == nullptr || !scene.is_live(index)) return out;
  const uint32_t nid = scene.node_id(index);
  const bool is_root = (index == kRootIndex);
  const bool is_top_layer = scene.top_layer_state(nid) == NV_TOP_LAYER_STATE_HOISTED;

  const RowRef lr = tables.layout.at(index, *row);
  const RowRef vr = tables.visual.at(index, *row);
  const RowRef sr = tables.scroll.at(index, *row);
  const RowRef tr = tables.transform.at(index, *row);

  const uint32_t pos = lr.present() ? lr.bits(NV_TABLE_LAYOUT_POSITION) : NV_POSITION_STATIC;
  uint32_t parent_display = NV_DISPLAY_BLOCK;
  if (!is_root && !is_top_layer) {
    const uint32_t p_idx = stacking_box_parent_index(scene, index);
    if (p_idx != 0u) {
      if (const NvNodeRow* prow = scene.row(p_idx)) {
        const RowRef plr = tables.layout.at(p_idx, *prow);
        parent_display = plr.present() ? plr.bits(NV_TABLE_LAYOUT_DISPLAY) : NV_DISPLAY_FLEX;
      }
    }
  }

  const bool is_positioned = (pos != NV_POSITION_STATIC);
  out.is_positioned = is_positioned;
  const bool parent_is_flex_or_grid = (parent_display == NV_DISPLAY_FLEX ||
                                       parent_display == NV_DISPLAY_INLINE_FLEX ||
                                       parent_display == NV_DISPLAY_GRID);
  const bool z_applies = is_positioned || parent_is_flex_or_grid;
  const std::optional<int32_t> explicit_z =
      (z_applies && vr.present()) ? vr.opt_i32(NV_TABLE_VISUAL_Z_INDEX) : std::nullopt;
  out.has_explicit_z = explicit_z.has_value();
  out.effective_z = explicit_z.value_or(0);

  const float opacity = vr.present() ? vr.f32(NV_TABLE_VISUAL_OPACITY) : 1.0f;
  const uint32_t isolation = vr.present() ? vr.bits(NV_TABLE_VISUAL_ISOLATION) : NV_ISOLATION_AUTO;
  const uint32_t blend = vr.present() ? vr.bits(NV_TABLE_VISUAL_MIX_BLEND_MODE) : NV_BLEND_MODE_NORMAL;
  const uint32_t clip_path = vr.present() ? vr.bits(NV_TABLE_VISUAL_CLIP_PATH) : 0u;
  const uint32_t filter = vr.present() ? vr.bits(NV_TABLE_VISUAL_FILTER) : 0u;
  const uint32_t backdrop_filter = vr.present() ? vr.bits(NV_TABLE_VISUAL_BACKDROP_FILTER) : 0u;
  const uint32_t mask_image = vr.present() ? vr.bits(NV_TABLE_VISUAL_MASK_IMAGE) : 0u;
  const uint32_t ov_x = vr.present() ? vr.bits(NV_TABLE_VISUAL_OVERFLOW_X) : NV_OVERFLOW_VISIBLE;
  const uint32_t ov_y = vr.present() ? vr.bits(NV_TABLE_VISUAL_OVERFLOW_Y) : NV_OVERFLOW_VISIBLE;

  bool anim_transform = false, anim_opacity = false;
  if (const auto anims = scene.compositor_animations(); !anims.empty()) {
    for (const NvCompositorAnimation& a : anims) {
      if (a.node_id != nid) continue;
      if (compositor_anim_is_transform(a.property)) anim_transform = true;
      else if (a.property == NV_COMP_ANIM_PROP_OPACITY) anim_opacity = true;
    }
  }

  const Transform2D tf = Transform2D::read(tr);
  out.has_transform = !tf.is_identity() || anim_transform;

  out.creates_sc = is_root || is_top_layer || out.has_explicit_z ||
                   pos == NV_POSITION_FIXED || pos == NV_POSITION_STICKY ||
                   is_translucent_opacity(opacity) || anim_opacity || out.has_transform ||
                   isolation == NV_ISOLATION_ISOLATE || blend != NV_BLEND_MODE_NORMAL ||
                   clip_path != 0u || filter != 0u || backdrop_filter != 0u || mask_image != 0u ||
                   tables.has_stacking_context_table(*row);

  out.clips_or_scrolls = sr.present() || overflow_clips_children(ov_x) || overflow_clips_children(ov_y) ||
                         clip_path != 0u || mask_image != 0u;
  return out;
}

/// Host policy for an ancestor visited while walking upward from a node with non-zero `z_index`.
enum class StackingAncestorPolicy : uint8_t {
  PassThrough = 0,  ///< Hostable non-barrier ancestor; continue walking upward.
  StopAtHost = 1,   ///< Valid hostable boundary (e.g. scroll view); stop and host at this ancestor.
  Abort = 2,        ///< Unhostable barrier (culled/null container/external/plugin); abort promotion (`0`).
};

/// Resolves the packed `NodeId` of the stacking host container that `index` should be promoted into
/// when it has non-zero CSS `paint_rank()` inside non-barrier ancestors:
/// - `effective_z != 0`: walks past any non-SC, non-clipping, non-scrolling ancestor.
/// - `is_step8()`: walks past any non-SC, non-positioned, non-clipping, non-scrolling ancestor.
/// Returns `0` when `index` stays in its normal layout parent (`paint_rank() == 0` or `cur == imm`).
///
/// `ancestor_policy(ancestor_index)` distinguishes a valid hostable boundary (`StopAtHost`) from an
/// unhostable barrier (`Abort`) so promotion never falls back to root with mismatched coordinates.
template <class PolicyFn>
[[nodiscard]] inline uint32_t resolve_stacking_host_parent_if(const SceneReader& scene,
                                                              const SceneTables& tables,
                                                              uint32_t index,
                                                              PolicyFn&& ancestor_policy) noexcept {
  if (index == kRootIndex || !scene.is_live(index)) return 0u;
  const uint32_t nid = scene.node_id(index);
  if (scene.top_layer_state(nid) == NV_TOP_LAYER_STATE_HOISTED) return 0u;
  const StackingNodeInfo self = classify_stacking_node(scene, tables, index);
  if (self.paint_rank() == 0) return 0u;
  const bool step8 = self.is_step8();

  const uint32_t imm = stacking_box_parent_index(scene, index);
  if (imm == 0u || imm == kRootIndex) return 0u;

  uint32_t cur = imm;
  for (uint32_t step = 0u; step < NV_MAX_TREE_DEPTH && cur != 0u; ++step) {
    if (cur == kRootIndex) return scene.node_id(kRootIndex);
    const StackingAncestorPolicy pol = ancestor_policy(cur);
    if (pol == StackingAncestorPolicy::Abort) return 0u;
    const StackingNodeInfo anc = classify_stacking_node(scene, tables, cur);
    if (pol == StackingAncestorPolicy::StopAtHost || anc.creates_sc || anc.clips_or_scrolls ||
        (step8 && anc.is_positioned)) {
      return cur == imm ? 0u : scene.node_id(cur);
    }
    const uint32_t next = stacking_box_parent_index(scene, cur);
    if (next == 0u || next == cur) return cur == imm ? 0u : scene.node_id(cur);
    cur = next;
  }
  return 0u;
}

[[nodiscard]] inline uint32_t resolve_stacking_host_parent(const SceneReader& scene,
                                                           const SceneTables& tables,
                                                           uint32_t index) noexcept {
  return resolve_stacking_host_parent_if(
      scene, tables, index, [](uint32_t) noexcept { return StackingAncestorPolicy::PassThrough; });
}

/// Compares two live nodes in document DFS pre-order (`< 0` if `a_id` precedes `b_id`, `0` if equal,
/// `> 0` if `a_id` follows `b_id`). Zero heap allocations; O(depth + LCA sibling scan).
[[nodiscard]] inline int compare_scene_tree_order(const SceneReader& scene, uint32_t a_id, uint32_t b_id) noexcept {
  if (a_id == b_id) return 0;
  std::array<uint32_t, NV_MAX_TREE_DEPTH> pa{}, pb{};
  auto collect = [&](uint32_t id, std::array<uint32_t, NV_MAX_TREE_DEPTH>& out) noexcept -> size_t {
    size_t len = 0u;
    uint32_t cur = id;
    while (cur != 0u && len < out.size()) {
      out[len++] = cur;
      const uint32_t idx = node_index(cur);
      const NvNodeRow* r = scene.row(idx);
      if (r == nullptr || idx == kRootIndex || r->parent == 0u || r->parent == cur) break;
      cur = r->parent;
    }
    return len;
  };
  const size_t la = collect(a_id, pa), lb = collect(b_id, pb);
  size_t ia = la, ib = lb;
  while (ia > 0u && ib > 0u && pa[ia - 1u] == pb[ib - 1u]) {
    --ia;
    --ib;
  }
  if (ia == 0u) return -1;  // `a` is an ancestor of `b`
  if (ib == 0u) return 1;   // `b` is an ancestor of `a`
  if (ia < la && ib < lb && pa[ia] == pb[ib]) {
    const uint32_t lca_idx = node_index(pa[ia]);
    const uint32_t child_a = pa[ia - 1u], child_b = pb[ib - 1u];
    if (const auto kids = scene.node_children(lca_idx)) {
      for (const uint32_t k : *kids) {
        if (k == child_a) return -1;
        if (k == child_b) return 1;
      }
    }
  }
  return a_id < b_id ? -1 : 1;
}

/// Compares two live nodes in CSS paint tree order (`< 0` if `a_id` precedes `b_id`, `0` if equal,
/// `> 0` if `a_id` follows `b_id`), honoring CSS Flexbox §4 / Grid §5.4 `order` at flex/grid LCAs
/// (including flattened `display: contents` items) before DOM child order. Zero heap allocations.
[[nodiscard]] inline int compare_scene_tree_order(const SceneReader& scene,
                                                  const SceneTables& tables,
                                                  uint32_t a_id,
                                                  uint32_t b_id) noexcept {
  if (a_id == b_id) return 0;
  std::array<uint32_t, NV_MAX_TREE_DEPTH> pa{}, pb{};
  bool skipped_contents = false;
  auto collect_box = [&](uint32_t id, std::array<uint32_t, NV_MAX_TREE_DEPTH>& out) noexcept -> size_t {
    size_t len = 0u;
    uint32_t cur = id;
    while (cur != 0u && len < out.size()) {
      out[len++] = cur;
      const uint32_t idx = node_index(cur);
      const NvNodeRow* r = scene.row(idx);
      if (r == nullptr || idx == kRootIndex || r->parent == 0u || r->parent == cur) break;
      const uint32_t bp = box_parent(scene, idx, *r);
      if (bp != r->parent) skipped_contents = true;
      if (bp == 0u || bp == cur) break;
      cur = bp;
    }
    return len;
  };
  const size_t la = collect_box(a_id, pa), lb = collect_box(b_id, pb);
  size_t ia = la, ib = lb;
  while (ia > 0u && ib > 0u && pa[ia - 1u] == pb[ib - 1u]) {
    --ia;
    --ib;
  }
  if (ia == 0u) return -1;  // `a` is an ancestor of `b`
  if (ib == 0u) return 1;   // `b` is an ancestor of `a`
  if (ia < la && ib < lb && pa[ia] == pb[ib]) {
    const uint32_t lca_idx = node_index(pa[ia]);
    const uint32_t child_a = pa[ia - 1u], child_b = pb[ib - 1u];
    if (is_ordered_layout_container(scene, tables, lca_idx)) {
      const int32_t oa = node_layout_order(scene, tables, node_index(child_a));
      const int32_t ob = node_layout_order(scene, tables, node_index(child_b));
      if (oa != ob) return oa < ob ? -1 : 1;
    }
    if (!skipped_contents) {
      if (const auto kids = scene.node_children(lca_idx)) {
        for (const uint32_t k : *kids) {
          if (k == child_a) return -1;
          if (k == child_b) return 1;
        }
      }
    }
  }
  return compare_scene_tree_order(scene, a_id, b_id);
}

/// Diffs active opacity/transform compositor-animation SC nodes against `prev_nodes`, invoking
/// `on_changed(node_id, node_index)` for every live node whose animation SC state flipped.
/// Returns `true` when any node's compositor-animation SC state changed.
template <class Set, class Fn>
inline bool sync_compositor_anim_sc_nodes(const SceneReader& scene, Set& prev_nodes, Fn&& on_changed) {
  const auto anims = scene.compositor_animations();
  if (anims.empty() && prev_nodes.empty()) return false;
  Set next_nodes;
  next_nodes.reserve(anims.size());
  for (const NvCompositorAnimation& item : anims) {
    if (compositor_anim_creates_sc(item.property)) next_nodes.insert(item.node_id);
  }
  if (next_nodes == prev_nodes) return false;
  const auto notify = [&](uint32_t nid) {
    const uint32_t idx = node_index(nid);
    if (scene.is_live(idx) && scene.node_id(idx) == nid) on_changed(nid, idx);
  };
  for (const uint32_t nid : prev_nodes) {
    if (!next_nodes.contains(nid)) notify(nid);
  }
  for (const uint32_t nid : next_nodes) {
    if (!prev_nodes.contains(nid)) notify(nid);
  }
  prev_nodes = std::move(next_nodes);
  return true;
}

/// Computes `idx`'s sealed layout rect relative to `ref_id` (`0` or `root_id` means `kRootIndex`).
[[nodiscard]] inline NvLayoutRect stacking_relative_rect(const SceneReader& scene, uint32_t idx, uint32_t ref_id,
                                                         const NvLayoutRect& fallback,
                                                         uint32_t root_id = 0u) noexcept {
  const uint32_t ref_idx = (ref_id != 0u && ref_id != root_id) ? node_index(ref_id) : kRootIndex;
  const NvLayoutRect* nr = scene.rect(idx);
  const NvLayoutRect* rr = scene.rect(ref_idx);
  if (nr == nullptr || rr == nullptr) return fallback;
  const NvLayoutRect sn = sealed_rect(*nr);
  const NvLayoutRect sr = sealed_rect(*rr);
  return NvLayoutRect{sn.x - sr.x, sn.y - sr.y, sn.width, sn.height};
}

/// Updates a node's promoted-host membership in `promoted_nodes` and `promoted_by_host`.
template <class Set, class Map>
inline void set_promoted_host_in(uint32_t node_id, uint32_t& host_slot, uint32_t next_host, Set& promoted_nodes,
                                 Map& promoted_by_host) {
  const uint32_t prev_host = host_slot;
  if (prev_host == next_host) return;
  if (prev_host != 0u) {
    if (const auto it = promoted_by_host.find(prev_host); it != promoted_by_host.end()) {
      auto& vec = it->second;
      vec.erase(std::remove(vec.begin(), vec.end(), node_id), vec.end());
      if (vec.empty()) promoted_by_host.erase(it);
    }
  }
  host_slot = next_host;
  if (next_host != 0u) {
    promoted_nodes.insert(node_id);
    auto& vec = promoted_by_host[next_host];
    if (std::find(vec.begin(), vec.end(), node_id) == vec.end()) vec.push_back(node_id);
  } else {
    promoted_nodes.erase(node_id);
  }
}

/// Removes `node_id` from `promoted_nodes`, `promoted_by_host`, and `stacking_candidates`,
/// invoking `on_host_affected(host_id)` for any host bucket modified.
template <class Set, class Map, class OnHostAffected>
inline void forget_stacking_node_in(uint32_t node_id, uint32_t* host_slot, Set& promoted_nodes, Map& promoted_by_host,
                                    Set& stacking_candidates, OnHostAffected&& on_host_affected) {
  if (host_slot != nullptr) {
    const uint32_t prev = *host_slot;
    set_promoted_host_in(node_id, *host_slot, 0u, promoted_nodes, promoted_by_host);
    if (prev != 0u) on_host_affected(prev);
  } else if (promoted_nodes.erase(node_id) > 0u) {
    for (auto it = promoted_by_host.begin(); it != promoted_by_host.end();) {
      auto& vec = it->second;
      const size_t before = vec.size();
      vec.erase(std::remove(vec.begin(), vec.end(), node_id), vec.end());
      const uint32_t hid = it->first;
      if (vec.empty()) {
        it = promoted_by_host.erase(it);
        if (before != 0u) on_host_affected(hid);
      } else {
        if (vec.size() != before) on_host_affected(hid);
        ++it;
      }
    }
  }
  stacking_candidates.erase(node_id);
}

/// What a host with native views remembers about CSS `z-index` promotion between two frames. A host
/// derives from it; its node handle has an `id` and a `stacking_host_id`.
struct StackingState {
  std::unordered_set<uint32_t> promoted_nodes_;
  std::unordered_map<uint32_t, std::vector<uint32_t>> promoted_by_host_;
  std::unordered_set<uint32_t> stacking_candidates_;
  std::vector<uint32_t> stacking_candidates_scratch_;
  std::unordered_set<uint32_t> comp_anim_sc_nodes_;
  bool any_stacking_dirty_in_sync_ = false;

  /// `true` while a node is promoted or could be: only then can another change move one.
  [[nodiscard]] bool has_stacking() const noexcept {
    return !promoted_nodes_.empty() || !stacking_candidates_.empty();
  }

  /// The promotions have to be worked out again in this sync, if there are any.
  void mark_stacking_dirty() noexcept {
    if (has_stacking()) any_stacking_dirty_in_sync_ = true;
  }

  /// Starts a sync: moved and removed nodes change the promotions.
  void begin_stacking_sync(const SceneReader& scene) {
    any_stacking_dirty_in_sync_ = false;
    if (!scene.moved_indices().empty() || !scene.removed_ids().empty()) mark_stacking_dirty();
  }

  template <class Node>
  void set_promoted_host(Node& v, uint32_t next_host) {
    set_promoted_host_in(v.id, v.stacking_host_id, next_host, promoted_nodes_, promoted_by_host_);
  }

  /// Forgets the removed node `nid` (`v` if its view still exists) and tells `on_host_affected`
  /// every host that loses a promoted child.
  template <class Node, class OnHostAffected>
  void forget_stacking_node(uint32_t nid, Node* v, OnHostAffected&& on_host_affected) {
    forget_stacking_node_in(nid, v != nullptr ? &v->stacking_host_id : nullptr, promoted_nodes_, promoted_by_host_,
                            stacking_candidates_, std::forward<OnHostAffected>(on_host_affected));
    comp_anim_sc_nodes_.erase(nid);
  }
  template <class Node>
  void forget_stacking_node(uint32_t nid, Node* v) {
    forget_stacking_node(nid, v, [](uint32_t) {});
  }

  /// Forgets everything (the scene goes away).
  void clear_stacking() { *this = StackingState{}; }
};

/// Classifies `idx`, updates `(paint_rank, layout_order, barrier_bits)`, maintains candidate /
/// dirty tracking, and returns `true` iff `paint_rank` or `layout_order` changed.
template <class Set>
inline bool classify_and_track_stacking(const SceneReader* scene, const SceneTables* tables, uint32_t node_id,
                                        uint32_t idx, bool track_candidate, uint8_t extra_barrier_bits,
                                        int64_t& paint_rank, int32_t& layout_order, uint8_t& barrier_bits,
                                        uint32_t host_id, Set& stacking_candidates, const Set& promoted_nodes,
                                        bool& any_dirty) {
  int64_t next_rank = 0;
  int32_t next_order = 0;
  uint8_t next_barrier = extra_barrier_bits;
  if (scene != nullptr && tables != nullptr) {
    const StackingNodeInfo info = classify_stacking_node(*scene, *tables, idx);
    next_rank = info.paint_rank();
    next_order = node_layout_order(*scene, *tables, idx);
    next_barrier = static_cast<uint8_t>((info.creates_sc ? 1u : 0u) | (info.clips_or_scrolls ? 2u : 0u) |
                                        (info.is_positioned ? 4u : 0u) | (is_display_none(*scene, idx) ? 8u : 0u) |
                                        extra_barrier_bits);
  }
  const bool rank_changed = paint_rank != next_rank || layout_order != next_order;
  const bool barrier_changed = barrier_bits != next_barrier;
  paint_rank = next_rank;
  layout_order = next_order;
  barrier_bits = next_barrier;
  if (track_candidate) {
    if (next_rank != 0) {
      if (stacking_candidates.insert(node_id).second || rank_changed) any_dirty = true;
    } else {
      stacking_candidates.erase(node_id);
      if (host_id != 0u) any_dirty = true;
    }
  }
  if (barrier_changed && (!stacking_candidates.empty() || !promoted_nodes.empty())) any_dirty = true;
  return rank_changed;
}

/// Tracks `is_ordered_layout_container` flips for container `idx`, calling `on_child(child_id)`
/// across direct box children (flattening `display: contents`). Returns `true` when flipped.
template <class OnChild>
inline bool sync_ordered_container_in(const SceneReader& scene, const SceneTables& tables, uint32_t idx, bool& ordered,
                                      bool& known, bool& any_dirty, OnChild&& on_child) {
  const bool next_ordered = is_ordered_layout_container(scene, tables, idx);
  if (!known) {
    known = true;
    ordered = next_ordered;
    return false;
  }
  if (ordered == next_ordered) return false;
  ordered = next_ordered;
  any_dirty = true;
  std::vector<std::span<const uint32_t>> flat;
  detail::for_each_box_child(scene, idx, scene.node_capacity(), flat, std::forward<OnChild>(on_child));
  return true;
}

/// Populates scratch `out` with the union of `stacking_candidates` and `promoted_nodes`.
template <class Set>
inline void collect_stacking_candidates(const Set& stacking_candidates, const Set& promoted_nodes,
                                        std::vector<uint32_t>& out) {
  out.clear();
  out.reserve(stacking_candidates.size() + promoted_nodes.size());
  for (const uint32_t nid : stacking_candidates) out.push_back(nid);
  for (const uint32_t nid : promoted_nodes) {
    if (!stacking_candidates.contains(nid)) out.push_back(nid);
  }
}

}  // namespace nv::host
