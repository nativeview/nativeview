#pragma once

#include <nv/generated/nv_tables.generated.h>
#include <nv/host/bound_table.hpp>
#include <nv/host/scene_nodes.hpp>
#include <nv/host/scene_reader.hpp>

#include <algorithm>
#include <array>
#include <cmath>
#include <cstdint>
#include <limits>
#include <utility>
#include <vector>

namespace nv::host {

inline constexpr float kStickyAutoInset = std::numeric_limits<float>::quiet_NaN();
inline constexpr uint32_t kStickyMaxWalkDepth = 512u;

struct StickyOffset {
  float dx = 0.0f;
  float dy = 0.0f;
  [[nodiscard]] constexpr bool active() const noexcept { return dx != 0.0f || dy != 0.0f; }
};

/// Resolved normal-flow layout-frame parameters for a CSS `position: sticky` node.
/// `is_sticky` tracks CSS stacking membership independently of whether any inset is non-auto;
/// `active()` is true when clamping applies (at least one finite inset + valid scroller).
/// `parent_sticky_id` links directly to the nearest *active* sticky ancestor (skipping all-auto
/// sticky intermediates) so cumulative displacement never breaks across an all-auto sticky parent.
struct StickyConstraint {
  uint32_t scroller_id = 0u;        // 0 = no active inset clamp
  uint32_t parent_sticky_id = 0u;   // nearest ACTIVE sticky ancestor below `scroller_id` (0 = none)
  uint16_t sticky_depth = 0u;       // count of active sticky ancestors below `scroller_id`
  bool is_sticky = false;           // true whenever node is cascaded Position::Sticky (even all-auto)
  bool is_rtl = false;
  NvLayoutRect item{};
  NvLayoutRect cb{};
  NvLayoutRect vp{};
  float top = kStickyAutoInset;
  float right = kStickyAutoInset;
  float bottom = kStickyAutoInset;
  float left = kStickyAutoInset;

  [[nodiscard]] constexpr bool active() const noexcept { return scroller_id != 0u; }
};

/// Mirrors `nativeview_tables::layout_ext::clamp_sticky_axis` bit-for-bit (CSS Position 3 §3.5).
[[nodiscard]] inline float clamp_sticky_axis(float item_pos, float item_size, float cb_pos, float cb_size, float vp_pos,
                                             float vp_size, float scroll, float min_inset, float max_inset,
                                             bool start_wins) noexcept {
  const bool has_min = std::isfinite(min_inset);
  const bool has_max = std::isfinite(max_inset);
  if (!has_min && !has_max) return 0.0f;
  const float ip = finite_or(item_pos, 0.0f);
  const float isz = extent(item_size);
  const float cp = finite_or(cb_pos, 0.0f);
  const float csz = extent(cb_size);
  const float vp = finite_or(vp_pos, 0.0f);
  const float vsz = extent(vp_size);
  const float sc = finite_or(scroll, 0.0f);

  const float cb_min = cp;
  const float cb_max = std::max(cp + csz - isz, cb_min);
  const float min_delta = std::min(cb_min - ip, 0.0f);
  const float max_delta = std::max(cb_max - ip, 0.0f);
  const float vis_start = vp + sc;
  const float vis_end = vp + vsz + sc;

  float eff_min = min_inset;
  float eff_max = max_inset;
  const float min_r = has_min ? eff_min : 0.0f;
  const float max_r = has_max ? eff_max : 0.0f;
  if (vsz - min_r - max_r < isz) {
    if (start_wins) {
      if (has_min && has_max) return std::clamp((vis_start + min_r) - ip, min_delta, max_delta);
      if (has_max) eff_max = vsz - min_r - isz;
    } else {
      if (has_min && has_max) return std::clamp((vis_end - max_r - isz) - ip, min_delta, max_delta);
      if (has_min) eff_min = vsz - max_r - isz;
    }
  }

  float delta = 0.0f;
  if (has_max) {
    const float want = (vis_end - eff_max - isz) - ip;
    if (delta > want) delta = std::max(want, min_delta);
  }
  if (has_min) {
    const float want = (vis_start + eff_min) - ip;
    if (delta < want) delta = std::min(want, max_delta);
  }
  return delta;
}

[[nodiscard]] inline StickyOffset compute_sticky_offset(const StickyConstraint& c, float scroll_x, float scroll_y,
                                                        float anc_dx = 0.0f, float anc_dy = 0.0f) noexcept {
  if (!c.active()) return {};
  return StickyOffset{
      clamp_sticky_axis(c.item.x + anc_dx, c.item.width, c.cb.x + anc_dx, c.cb.width, c.vp.x, c.vp.width, scroll_x,
                        c.left, c.right, !c.is_rtl),
      clamp_sticky_axis(c.item.y + anc_dy, c.item.height, c.cb.y + anc_dy, c.cb.height, c.vp.y, c.vp.height, scroll_y,
                        c.top, c.bottom, true),
  };
}

/// Core represents RTL horizontal scroll in `[-max_x, 0]`; native OS scrollbars/views use `[0, max_x]`.
[[nodiscard]] inline float core_scroll_x_to_native(float core_x, float max_x, bool is_rtl) noexcept {
  const float m = std::max(0.0f, std::isfinite(max_x) ? max_x : 0.0f);
  const float cx = std::isfinite(core_x) ? core_x : 0.0f;
  return is_rtl ? std::clamp(m + cx, 0.0f, m) : std::clamp(cx, 0.0f, m);
}

/// Converts native OS horizontal scroll offset back to core coordinates (`[-max_x, 0]` in RTL, preserving overscroll).
[[nodiscard]] inline float native_scroll_x_to_core(float native_x, float max_x, bool is_rtl) noexcept {
  const float m = std::max(0.0f, std::isfinite(max_x) ? max_x : 0.0f);
  const float nx = std::isfinite(native_x) ? native_x : 0.0f;
  return is_rtl ? (nx - m) : nx;
}

[[nodiscard]] inline bool is_sticky_node(const SceneReader& scene, const BoundTable& layout, uint32_t index) noexcept {
  const NvNodeRow* row = scene.row(index);
  if (row == nullptr || !scene.is_live(index) || scene.box_kind(index) != NV_BOX_KIND_BOX) return false;
  if (scene.top_layer_state(scene.node_id(index)) == NV_TOP_LAYER_STATE_HOISTED) return false;
  const RowRef l = layout.at(index, *row);
  return l.present() && l.bits(NV_TABLE_LAYOUT_POSITION) == NV_POSITION_STICKY;
}

namespace detail {

[[nodiscard]] inline bool has_published_scroll_offset(const SceneReader& scene, uint32_t nid) noexcept {
  const std::span<const NvScrollOffset> offs = scene.scroll_offsets();
  size_t lo = 0u, hi = offs.size();
  while (lo < hi) {
    const size_t mid = lo + ((hi - lo) >> 1u);
    const uint32_t at = offs[mid].node_id;
    if (at == nid) return true;
    if (at < nid) lo = mid + 1u;
    else hi = mid;
  }
  return false;
}

[[nodiscard]] inline float resolve_sticky_len(std::optional<LengthValue> len, float axis, float vw, float vh) noexcept {
  if (!len.has_value() || !std::isfinite(len->value)) return kStickyAutoInset;
  switch (len->unit) {
    case NV_LENGTH_POINTS: return len->value;
    case NV_LENGTH_PERCENT: return axis * (len->value / 100.0f);
    case NV_LENGTH_VW:
    case NV_LENGTH_CQW:
    case NV_LENGTH_CQI: return vw * (len->value / 100.0f);
    case NV_LENGTH_VH:
    case NV_LENGTH_DVH:
    case NV_LENGTH_SVH:
    case NV_LENGTH_LVH:
    case NV_LENGTH_CQH:
    case NV_LENGTH_CQB: return vh * (len->value / 100.0f);
    case NV_LENGTH_VMIN: return std::min(vw, vh) * (len->value / 100.0f);
    case NV_LENGTH_VMAX: return std::max(vw, vh) * (len->value / 100.0f);
    default: return kStickyAutoInset;
  }
}

[[nodiscard]] inline bool has_finite_sticky_inset(const SceneReader& scene, const BoundTable& layout, uint32_t index,
                                                  NvLayoutRect vp, NvLayoutRect surf) noexcept {
  const NvNodeRow* row = scene.row(index);
  if (row == nullptr) return false;
  const RowRef l = layout.at(index, *row);
  if (!l.present()) return false;
  return std::isfinite(resolve_sticky_len(l.opt_length(NV_TABLE_LAYOUT_INSET_TOP), vp.height, surf.width, surf.height)) ||
         std::isfinite(resolve_sticky_len(l.opt_length(NV_TABLE_LAYOUT_INSET_RIGHT), vp.width, surf.width, surf.height)) ||
         std::isfinite(resolve_sticky_len(l.opt_length(NV_TABLE_LAYOUT_INSET_BOTTOM), vp.height, surf.width, surf.height)) ||
         std::isfinite(resolve_sticky_len(l.opt_length(NV_TABLE_LAYOUT_INSET_LEFT), vp.width, surf.width, surf.height));
}

[[nodiscard]] inline uint32_t sticky_box_parent(const SceneReader& scene, uint32_t index) noexcept {
  const NvNodeRow* row = scene.row(index);
  if (row == nullptr) return 0u;
  const uint32_t pid = box_parent(scene, index, *row);
  return pid != 0u ? node_index(pid) : 0u;
}

/// True when `index` establishes a CSS scroll container (`Scroll` row, `overflow: scroll|auto|hidden`,
/// or a published entry in `scroll_offsets`). `overflow: clip` and `overflow: visible` return false.
[[nodiscard]] inline bool is_sticky_scroll_box(const SceneReader& scene, const BoundTable& visual,
                                               const BoundTable& scroll, uint32_t index) noexcept {
  const NvNodeRow* row = scene.row(index);
  if (row == nullptr || !scene.is_live(index)) return false;
  if (has_published_scroll_offset(scene, scene.node_id(index))) return true;
  if (const RowRef sr = scroll.at(index, *row); sr.present()) {
    if (sr.bits(NV_TABLE_SCROLL_AXES) != NV_SCROLL_AXES_NONE) return true;
  }
  if (const RowRef vr = visual.at(index, *row); vr.present()) {
    const auto traps = [](uint32_t o) noexcept {
      return o == NV_OVERFLOW_SCROLL || o == NV_OVERFLOW_AUTO || o == NV_OVERFLOW_HIDDEN;
    };
    if (traps(vr.bits(NV_TABLE_VISUAL_OVERFLOW_X)) || traps(vr.bits(NV_TABLE_VISUAL_OVERFLOW_Y))) return true;
  }
  return false;
}

/// Computes scrollable content extent of `scroller_idx` matching `extent.rs`: bounded DFS
/// remaining-children slice stack over `display: contents` (no breadth cap, cyclic-tree budget,
/// zero heap allocations) plus `Scroll::virtual_total_*`.
[[nodiscard]] inline NvLayoutRect scroller_content_bounds(const SceneReader& scene, const BoundTable& scroll,
                                                          uint32_t scroller_idx, NvLayoutRect vp,
                                                          bool is_rtl) noexcept {
  float min_x = 0.0f, max_w = vp.width, max_h = vp.height;
  if (const NvNodeRow* srow = scene.row(scroller_idx)) {
    if (const RowRef sr = scroll.at(scroller_idx, *srow); sr.present()) {
      if (const auto vw = sr.opt_f32(NV_TABLE_SCROLL_VIRTUAL_TOTAL_WIDTH); vw && std::isfinite(*vw)) {
        max_w = std::max(max_w, *vw);
      }
      if (const auto vh = sr.opt_f32(NV_TABLE_SCROLL_VIRTUAL_TOTAL_HEIGHT); vh && std::isfinite(*vh)) {
        max_h = std::max(max_h, *vh);
      }
    }
  }
  std::array<std::span<const uint32_t>, kStickyMaxWalkDepth> stack{};
  size_t sp = 0u;
  if (const auto root_kids = scene.node_children(scroller_idx)) stack[sp++] = *root_kids;
  const uint32_t budget = scene.node_capacity();
  uint32_t visited = 0u;
  while (sp > 0u && visited < budget) {
    std::span<const uint32_t>& rest = stack[sp - 1u];
    if (rest.empty()) { --sp; continue; }
    const uint32_t cid = rest.front();
    rest = rest.subspan(1u);
    ++visited;
    if (scene.top_layer_state(cid) == NV_TOP_LAYER_STATE_HOISTED) continue;
    const uint32_t ci = node_index(cid);
    if (!scene.is_live(ci)) continue;
    const uint8_t bk = scene.box_kind(ci);
    if (bk == NV_BOX_KIND_NONE) continue;
    if (bk == NV_BOX_KIND_CONTENTS) {
      if (sp < stack.size()) {
        if (const auto sub = scene.node_children(ci); sub && !sub->empty()) stack[sp++] = *sub;
      }
      continue;
    }
    if (const NvLayoutRect* raw = scene.rect(ci)) {
      const NvLayoutRect cr = sealed_rect(*raw);
      const float rx = cr.x - vp.x;
      if (is_rtl) min_x = std::min(min_x, rx);
      max_w = std::max(max_w, rx + cr.width);
      max_h = std::max(max_h, (cr.y - vp.y) + cr.height);
    }
  }
  const float cw = is_rtl ? std::max(max_w, vp.width - min_x) : max_w;
  return NvLayoutRect{is_rtl ? vp.x + min_x : vp.x, vp.y, std::max(cw, 0.0f), std::max(max_h, 0.0f)};
}

}  // namespace detail

/// Resolves normal-flow `StickyConstraint` for node `index` (zero heap allocations).
/// Links `parent_sticky_id` to the nearest *active* sticky ancestor (skipping all-auto intermediates).
[[nodiscard]] inline StickyConstraint resolve_sticky_constraint_bound(const SceneReader& scene,
                                                                      const BoundTable& layout,
                                                                      const BoundTable& visual,
                                                                      const BoundTable& scroll,
                                                                      uint32_t index) noexcept {
  if (!is_sticky_node(scene, layout, index)) return {};
  StickyConstraint out;
  out.is_sticky = true;
  const NvNodeRow* row = scene.row(index);
  const NvLayoutRect* raw_item = scene.rect(index);
  const uint32_t parent_idx = detail::sticky_box_parent(scene, index);
  if (row == nullptr || raw_item == nullptr || parent_idx == 0u) return out;
  const NvLayoutRect* raw_cb = scene.rect(parent_idx);
  if (raw_cb == nullptr) return out;

  uint32_t scroller_idx = kRootIndex;
  uint32_t cur = parent_idx;
  for (uint32_t step = 0u; step < kStickyMaxWalkDepth && cur != 0u; ++step) {
    if (detail::is_sticky_scroll_box(scene, visual, scroll, cur)) {
      scroller_idx = cur;
      break;
    }
    cur = detail::sticky_box_parent(scene, cur);
  }
  const NvLayoutRect* raw_vp = scene.rect(scroller_idx);
  if (raw_vp == nullptr) return out;
  const NvLayoutRect vp = sealed_rect(*raw_vp);
  const NvLayoutRect surf = scene.rect(kRootIndex) != nullptr ? sealed_rect(*scene.rect(kRootIndex)) : vp;
  const RowRef l = layout.at(index, *row);
  if (!l.present()) return out;

  const float top = detail::resolve_sticky_len(l.opt_length(NV_TABLE_LAYOUT_INSET_TOP), vp.height, surf.width, surf.height);
  const float right = detail::resolve_sticky_len(l.opt_length(NV_TABLE_LAYOUT_INSET_RIGHT), vp.width, surf.width, surf.height);
  const float bottom = detail::resolve_sticky_len(l.opt_length(NV_TABLE_LAYOUT_INSET_BOTTOM), vp.height, surf.width, surf.height);
  const float left = detail::resolve_sticky_len(l.opt_length(NV_TABLE_LAYOUT_INSET_LEFT), vp.width, surf.width, surf.height);
  if (!std::isfinite(top) && !std::isfinite(right) && !std::isfinite(bottom) && !std::isfinite(left)) return out;

  uint32_t parent_sticky = 0u;
  uint16_t depth = 0u;
  cur = parent_idx;
  for (uint32_t step = 0u; step < kStickyMaxWalkDepth && cur != 0u && cur != scroller_idx; ++step) {
    if (is_sticky_node(scene, layout, cur) && detail::has_finite_sticky_inset(scene, layout, cur, vp, surf)) {
      if (parent_sticky == 0u) parent_sticky = scene.node_id(cur);
      ++depth;
    }
    cur = detail::sticky_box_parent(scene, cur);
  }

  const bool rtl = scene.is_rtl(scroller_idx);
  out.scroller_id = scene.node_id(scroller_idx);
  out.parent_sticky_id = parent_sticky;
  out.sticky_depth = depth;
  out.is_rtl = rtl;
  out.item = sealed_rect(*raw_item);
  out.cb = (parent_idx == scroller_idx) ? detail::scroller_content_bounds(scene, scroll, scroller_idx, vp, rtl)
                                        : sealed_rect(*raw_cb);
  out.vp = vp;
  out.top = top;
  out.right = right;
  out.bottom = bottom;
  out.left = left;
  return out;
}

[[nodiscard]] inline StickyConstraint resolve_sticky_constraint(const SceneReader& scene, uint32_t index) noexcept {
  BoundTable layout, visual, scroll;
  layout.bind(scene, NV_TABLE_LAYOUT_DESC);
  visual.bind(scene, NV_TABLE_VISUAL_DESC);
  scroll.bind(scene, NV_TABLE_SCROLL_DESC);
  return resolve_sticky_constraint_bound(scene, layout, visual, scroll, index);
}

/// Evaluates sticky `(dx, dy)` for `index` in `scene`, walking any nested active sticky chain
/// strictly outermost-first (exact for 3+ level chains, zero heap allocations).
template <class ScrollLookup>
[[nodiscard]] inline StickyOffset compute_scene_sticky_offset_with(const SceneReader& scene, const BoundTable& layout,
                                                                   const BoundTable& visual, const BoundTable& scroll,
                                                                   uint32_t index,
                                                                   const ScrollLookup& live_scroll) noexcept {
  const StickyConstraint self = resolve_sticky_constraint_bound(scene, layout, visual, scroll, index);
  if (!self.active()) return {};
  const auto [sx, sy] = live_scroll(self.scroller_id);
  if (self.parent_sticky_id == 0u) return compute_sticky_offset(self, sx, sy);

  // Collect active sticky ancestors innermost->outermost into full-depth stack buffer, then evaluate reverse.
  std::array<uint32_t, kStickyMaxWalkDepth> chain{};
  size_t len = 0u;
  uint32_t anc_id = self.parent_sticky_id;
  while (anc_id != 0u && len < chain.size()) {
    const StickyConstraint ac = resolve_sticky_constraint_bound(scene, layout, visual, scroll, node_index(anc_id));
    if (!ac.active() || ac.scroller_id != self.scroller_id) break;
    chain[len++] = anc_id;
    anc_id = ac.parent_sticky_id;
  }
  float anc_dx = 0.0f, anc_dy = 0.0f;
  for (size_t k = len; k-- > 0u;) {
    const StickyConstraint ac = resolve_sticky_constraint_bound(scene, layout, visual, scroll, node_index(chain[k]));
    const StickyOffset ao = compute_sticky_offset(ac, sx, sy, anc_dx, anc_dy);
    anc_dx += ao.dx;
    anc_dy += ao.dy;
  }
  return compute_sticky_offset(self, sx, sy, anc_dx, anc_dy);
}

[[nodiscard]] inline StickyOffset compute_scene_sticky_offset(const SceneReader& scene, uint32_t index) noexcept {
  BoundTable layout, visual, scroll;
  layout.bind(scene, NV_TABLE_LAYOUT_DESC);
  visual.bind(scene, NV_TABLE_VISUAL_DESC);
  scroll.bind(scene, NV_TABLE_SCROLL_DESC);
  return compute_scene_sticky_offset_with(scene, layout, visual, scroll, index, [&](uint32_t sc_id) noexcept {
    const NvScrollOffset off = scene.scroll_offset(sc_id);
    return std::pair<float, float>{off.x, off.y};
  });
}

/// O(1) slot-indexed per-surface registry of active sticky nodes: lazily ordered by
/// `(scroller_id, sticky_depth)` so live `update_scroller` binary-searches the scroller bucket
/// and evaluates each affected sticky node ONCE outermost-first in O(K) with zero allocations.
class StickyScrollIndex {
 public:
  static constexpr uint32_t kNone = ~uint32_t{0};
  struct Entry {
    uint32_t node_id = 0u;
    StickyConstraint constraint{};
    float applied_dx = 0.0f;
    float applied_dy = 0.0f;
    float cum_dx = 0.0f;
    float cum_dy = 0.0f;
  };

  void clear() noexcept {
    entries_.clear();
    slot_to_entry_.clear();
    order_dirty_ = false;
  }
  [[nodiscard]] bool empty() const noexcept { return entries_.empty(); }

  void set(uint32_t node_id, const StickyConstraint& c, float dx, float dy) {
    if (!c.active()) { erase(node_id); return; }
    const uint32_t slot = node_index(node_id);
    if (slot < slot_to_entry_.size() && slot_to_entry_[slot] != kNone) {
      Entry& e = entries_[slot_to_entry_[slot]];
      const bool key_changed =
          e.constraint.scroller_id != c.scroller_id || e.constraint.sticky_depth != c.sticky_depth;
      e.node_id = node_id; e.constraint = c; e.applied_dx = dx; e.applied_dy = dy;
      e.cum_dx = dx; e.cum_dy = dy;
      if (key_changed) order_dirty_ = true;
      return;
    }
    if (slot >= slot_to_entry_.size()) slot_to_entry_.resize(static_cast<size_t>(slot) + 1u, kNone);
    slot_to_entry_[slot] = static_cast<uint32_t>(entries_.size());
    entries_.push_back(Entry{node_id, c, dx, dy, dx, dy});
    order_dirty_ = true;
  }

  void erase(uint32_t node_id) noexcept {
    const uint32_t slot = node_index(node_id);
    if (slot >= slot_to_entry_.size()) return;
    const uint32_t pos = slot_to_entry_[slot];
    if (pos == kNone || pos >= entries_.size() || entries_[pos].node_id != node_id) return;
    const uint32_t last = static_cast<uint32_t>(entries_.size() - 1u);
    if (pos != last) {
      entries_[pos] = entries_[last];
      const uint32_t moved_slot = node_index(entries_[pos].node_id);
      if (moved_slot < slot_to_entry_.size()) slot_to_entry_[moved_slot] = pos;
      order_dirty_ = true;
    }
    entries_.pop_back();
    slot_to_entry_[slot] = kNone;
  }

  /// Evaluates all sticky entries bound to `scroller_id` in O(log N + K) outermost-first order.
  template <class ApplyFn>
  void update_scroller(uint32_t scroller_id, float scroll_x, float scroll_y, ApplyFn&& apply) {
    if (entries_.empty()) return;
    ensure_ordered();
    auto it = std::lower_bound(entries_.begin(), entries_.end(), scroller_id,
                               [](const Entry& e, uint32_t sid) noexcept { return e.constraint.scroller_id < sid; });
    for (; it != entries_.end() && it->constraint.scroller_id == scroller_id; ++it) {
      Entry& e = *it;
      float anc_dx = 0.0f, anc_dy = 0.0f;
      if (const uint32_t pid = e.constraint.parent_sticky_id; pid != 0u) {
        const uint32_t pslot = node_index(pid);
        if (pslot < slot_to_entry_.size()) {
          const uint32_t ppos = slot_to_entry_[pslot];
          if (ppos != kNone && ppos < entries_.size() && entries_[ppos].node_id == pid) {
            anc_dx = entries_[ppos].cum_dx;
            anc_dy = entries_[ppos].cum_dy;
          }
        }
      }
      const StickyOffset next = compute_sticky_offset(e.constraint, scroll_x, scroll_y, anc_dx, anc_dy);
      e.cum_dx = anc_dx + next.dx;
      e.cum_dy = anc_dy + next.dy;
      if (next.dx != e.applied_dx || next.dy != e.applied_dy) {
        e.applied_dx = next.dx;
        e.applied_dy = next.dy;
        apply(e.node_id, next.dx, next.dy);
      }
    }
  }

  /// Re-resolves every active binding against `scene` (handles ancestor-only resize/overflow/reparent).
  template <class LiveScrollFn, class ApplyFn>
  void refresh_all(const SceneReader& scene, LiveScrollFn&& live_scroll, ApplyFn&& apply) {
    if (entries_.empty()) return;
    BoundTable layout, visual, scroll;
    layout.bind(scene, NV_TABLE_LAYOUT_DESC);
    visual.bind(scene, NV_TABLE_VISUAL_DESC);
    scroll.bind(scene, NV_TABLE_SCROLL_DESC);
    for (size_t i = entries_.size(); i-- > 0u;) {
      Entry& e = entries_[i];
      const uint32_t idx = node_index(e.node_id);
      const StickyConstraint next_c = scene.is_live(idx) && scene.node_id(idx) == e.node_id
                                          ? resolve_sticky_constraint_bound(scene, layout, visual, scroll, idx)
                                          : StickyConstraint{};
      if (!next_c.active()) {
        const uint32_t nid = e.node_id;
        const bool was_moved = e.applied_dx != 0.0f || e.applied_dy != 0.0f;
        erase(nid);
        if (was_moved) apply(nid, next_c, 0.0f, 0.0f);
        continue;
      }
      if (e.constraint.scroller_id != next_c.scroller_id || e.constraint.sticky_depth != next_c.sticky_depth) {
        order_dirty_ = true;
      }
      e.constraint = next_c;
    }
    ensure_ordered();
    for (Entry& e : entries_) {
      const auto [sx, sy] = live_scroll(e.constraint.scroller_id);
      float anc_dx = 0.0f, anc_dy = 0.0f;
      if (const uint32_t pid = e.constraint.parent_sticky_id; pid != 0u) {
        const uint32_t pslot = node_index(pid);
        if (pslot < slot_to_entry_.size()) {
          const uint32_t ppos = slot_to_entry_[pslot];
          if (ppos != kNone && ppos < entries_.size() && entries_[ppos].node_id == pid) {
            anc_dx = entries_[ppos].cum_dx;
            anc_dy = entries_[ppos].cum_dy;
          }
        }
      }
      const StickyOffset next = compute_sticky_offset(e.constraint, sx, sy, anc_dx, anc_dy);
      e.cum_dx = anc_dx + next.dx;
      e.cum_dy = anc_dy + next.dy;
      if (next.dx != e.applied_dx || next.dy != e.applied_dy) {
        e.applied_dx = next.dx;
        e.applied_dy = next.dy;
        apply(e.node_id, e.constraint, next.dx, next.dy);
      }
    }
  }

 private:
  void ensure_ordered() noexcept {
    if (!order_dirty_) return;
    std::sort(entries_.begin(), entries_.end(), [](const Entry& a, const Entry& b) noexcept {
      if (a.constraint.scroller_id != b.constraint.scroller_id) {
        return a.constraint.scroller_id < b.constraint.scroller_id;
      }
      return a.constraint.sticky_depth < b.constraint.sticky_depth;
    });
    for (uint32_t i = 0u; i < static_cast<uint32_t>(entries_.size()); ++i) {
      const uint32_t slot = node_index(entries_[i].node_id);
      if (slot < slot_to_entry_.size()) slot_to_entry_[slot] = i;
    }
    order_dirty_ = false;
  }

  std::vector<Entry> entries_;
  std::vector<uint32_t> slot_to_entry_;
  bool order_dirty_ = false;
};

/// Shared single-source lifecycle helper for C++ backends (GTK, Qt Widgets/Quick, Windows, Apple).
template <class LiveScrollFn>
inline bool refresh_node_sticky(const SceneReader* scene, StickyScrollIndex& index_map, uint32_t node_id,
                                uint32_t node_idx, StickyConstraint& out_c, float& out_dx, float& out_dy,
                                bool& toggled, LiveScrollFn&& live_scroll) {
  const bool was_sticky = out_c.is_sticky;
  const float prev_dx = out_dx, prev_dy = out_dy;
  if (scene != nullptr) {
    BoundTable layout, visual, scroll;
    layout.bind(*scene, NV_TABLE_LAYOUT_DESC);
    visual.bind(*scene, NV_TABLE_VISUAL_DESC);
    scroll.bind(*scene, NV_TABLE_SCROLL_DESC);
    out_c = resolve_sticky_constraint_bound(*scene, layout, visual, scroll, node_idx);
    toggled = (was_sticky != out_c.is_sticky);
    if (out_c.active()) {
      const StickyOffset d = compute_scene_sticky_offset_with(*scene, layout, visual, scroll, node_idx, live_scroll);
      out_dx = d.dx; out_dy = d.dy;
      index_map.set(node_id, out_c, d.dx, d.dy);
    } else {
      out_dx = 0.0f; out_dy = 0.0f;
      index_map.erase(node_id);
    }
  } else {
    out_c = StickyConstraint{};
    toggled = was_sticky;
    out_dx = 0.0f; out_dy = 0.0f;
    index_map.erase(node_id);
  }
  return out_dx != prev_dx || out_dy != prev_dy;
}

}  // namespace nv::host
