#pragma once
#import <nv/apple/scene_reconciler.h>
#import <nv/apple/support.h>
#include <nv/host/retained_tree.hpp>
#include <nv/host/sticky.hpp>
#include <algorithm>
#include <cmath>
#include <cstdint>
#include <optional>
#include <unordered_map>
#include <unordered_set>
#include <vector>

namespace nv::apple {

struct ScrollPrepareRect {
  float x{0.0f};
  float y{0.0f};
  float width{0.0f};
  float height{0.0f};
};

/// Bounded speculative lookahead rect from `cur` toward `target` along allowed `axes`
/// (`NV_SCROLL_AXES_*`), capped at 2 viewport extents ahead of `cur` and clamped to `content`.
/// Returns `std::nullopt` when invalid or when it does not extend beyond the visible rect.
[[nodiscard]] inline std::optional<ScrollPrepareRect> fling_prepare_rect(
    uint8_t axes,
    float cur_x,
    float cur_y,
    float target_x,
    float target_y,
    float viewport_w,
    float viewport_h,
    float content_w,
    float content_h) noexcept {
  if (!std::isfinite(cur_x) || !std::isfinite(cur_y) ||
      !std::isfinite(target_x) || !std::isfinite(target_y) ||
      !std::isfinite(viewport_w) || !std::isfinite(viewport_h) ||
      !std::isfinite(content_w) || !std::isfinite(content_h) ||
      !(viewport_w > 0.0f) || !(viewport_h > 0.0f) ||
      !(content_w > 0.0f) || !(content_h > 0.0f)) {
    return std::nullopt;
  }
  const bool allow_x = axes == NV_SCROLL_AXES_HORIZONTAL || axes == NV_SCROLL_AXES_BOTH;
  const bool allow_y = axes == NV_SCROLL_AXES_VERTICAL || axes == NV_SCROLL_AXES_BOTH;
  const float vis_x0 = std::clamp(cur_x, 0.0f, content_w);
  const float vis_x1 = std::clamp(cur_x + viewport_w, 0.0f, content_w);
  const float vis_y0 = std::clamp(cur_y, 0.0f, content_h);
  const float vis_y1 = std::clamp(cur_y + viewport_h, 0.0f, content_h);

  float prep_x0 = vis_x0, prep_x1 = vis_x1;
  float prep_y0 = vis_y0, prep_y1 = vis_y1;
  if (allow_x) {
    const float capped_x = cur_x + std::clamp(target_x - cur_x, -2.0f * viewport_w, 2.0f * viewport_w);
    prep_x0 = std::clamp(std::min(cur_x, capped_x), 0.0f, content_w);
    prep_x1 = std::clamp(std::max(cur_x, capped_x) + viewport_w, 0.0f, content_w);
  }
  if (allow_y) {
    const float capped_y = cur_y + std::clamp(target_y - cur_y, -2.0f * viewport_h, 2.0f * viewport_h);
    prep_y0 = std::clamp(std::min(cur_y, capped_y), 0.0f, content_h);
    prep_y1 = std::clamp(std::max(cur_y, capped_y) + viewport_h, 0.0f, content_h);
  }

  const bool extends_x = allow_x && ((vis_x0 - prep_x0) > 0.5f || (prep_x1 - vis_x1) > 0.5f);
  const bool extends_y = allow_y && ((vis_y0 - prep_y0) > 0.5f || (prep_y1 - vis_y1) > 0.5f);
  const float w = prep_x1 - prep_x0;
  const float h = prep_y1 - prep_y0;
  if ((!extends_x && !extends_y) || !(w > 0.0f) || !(h > 0.0f)) return std::nullopt;
  return ScrollPrepareRect{prep_x0, prep_y0, w, h};
}

/// Whether node `index` or something around it is `display: none`.
[[nodiscard]] inline bool is_hidden(const nv::host::SceneReader &scene, uint32_t index) noexcept {
  for (uint32_t hops = 0u, cap = scene.node_capacity(); hops < cap && scene.is_live(index); ++hops) {
    if (nv::host::is_display_none(scene, index)) return true;
    const NvNodeRow *row = scene.row(index);
    if (row == nullptr || row->parent == 0u || nv::host::node_index(row->parent) == index) return false;
    index = nv::host::node_index(row->parent);
  }
  return false;
}

template <class Handle, class ContainerFn, class ShiftChildFn>
inline void update_scroll_content_size(id<NvAppleComponentViewAdapter> adapter, Handle &h,
                                       const nv::host::SceneReader *scene,
                                       const std::unordered_map<const void *, uint32_t> &ids,
                                       ContainerFn &&container_of,
                                       ShiftChildFn &&shift_child) {
  if (h.kind != NodeKind::Scroll || h.culled || h.view == nil ||
      ![adapter respondsToSelector:@selector(nvUpdateScrollView:contentSize:)]) return;
  // Layout boxes, not transformed bounding boxes: an animating child transform (`nv.transform`)
  // never resizes the scrollable content. Compute from the scene's layout rects so `contentSize`
  // stays exact even when offscreen scroll descendants are culled.
  CGSize content = untransformed_frame(h.view).size;
  if (scene != nullptr) {
    const uint32_t s_idx = nv::host::node_index(h.node_id);
    // What is hidden has no size, with all that is in it. The system would scroll it to its start.
    if (is_hidden(*scene, s_idx)) return;
    if (const NvLayoutRect *raw_s = scene->rect(s_idx); raw_s != nullptr && scene->is_live(s_idx)) {
      const NvLayoutRect sr = nv::host::sealed_rect(*raw_s);
      const bool is_rtl = scene->is_rtl(s_idx);
      CGFloat min_x = 0.0;
      content.width = std::max<CGFloat>(content.width, sr.width);
      content.height = std::max<CGFloat>(content.height, sr.height);
      std::vector<std::span<const uint32_t>> stack;
      nv::host::detail::for_each_box_child(*scene, s_idx, scene->node_capacity(), stack, [&](uint32_t child_id) {
        if (scene->top_layer_state(child_id) == NV_TOP_LAYER_STATE_HOISTED) return;
        const uint32_t c_idx = nv::host::node_index(child_id);
        if (nv::host::is_display_none(*scene, c_idx)) return;
        if (const NvLayoutRect *raw_c = scene->rect(c_idx)) {
          const NvLayoutRect cr = nv::host::sealed_rect(*raw_c);
          const CGFloat rel_x = cr.x - sr.x;
          if (is_rtl) min_x = std::min(min_x, rel_x);
          content.width = std::max<CGFloat>(content.width, rel_x + cr.width);
          content.height = std::max<CGFloat>(content.height, (cr.y - sr.y) + cr.height);
        }
      });
      const float new_shift = is_rtl ? static_cast<float>(std::max<CGFloat>(0.0, -min_x)) : 0.0f;
      if (is_rtl) content.width = std::max<CGFloat>(content.width, sr.width) + new_shift;
      const float new_max_x = static_cast<float>(std::max<CGFloat>(0.0, content.width - sr.width));
      const bool range_changed = h.last_scroll_max_x < 0.0f || std::abs(h.last_scroll_max_x - new_max_x) > 0.5f;
      const bool dir_changed = h.last_scroll_is_rtl != is_rtl;
      if ((is_rtl && range_changed) || dir_changed) h.scroll_range_dirty = true;
      h.last_scroll_max_x = new_max_x;
      h.last_scroll_is_rtl = is_rtl;
      [adapter nvUpdateScrollView:h.view contentSize:content];
      if (std::abs(h.rtl_origin_shift - new_shift) > 0.5f) {
        const float delta = new_shift - h.rtl_origin_shift;
        h.rtl_origin_shift = new_shift;
        for (NvPlatformView *kv in container_of(h).subviews) {
          const auto it = ids.find((__bridge const void *)kv);
          if (it != ids.end()) shift_child(it->second, delta);
        }
      }
      return;
    }
  }
  for (NvPlatformView *kv in container_of(h).subviews) {
    if (ids.count((__bridge const void *)kv) == 0u) continue;
    const CGRect box = untransformed_frame(kv);
    content.width = std::max(content.width, CGRectGetMaxX(box));
    content.height = std::max(content.height, CGRectGetMaxY(box));
  }
  [adapter nvUpdateScrollView:h.view contentSize:content];
}

template <class Handle, class ContainerFn>
inline void update_scroll_content_size(id<NvAppleComponentViewAdapter> adapter, Handle &h,
                                       const nv::host::SceneReader *scene,
                                       const std::unordered_map<const void *, uint32_t> &ids,
                                       ContainerFn &&container_of) {
  update_scroll_content_size(adapter, h, scene, ids, std::forward<ContainerFn>(container_of),
                             [](uint32_t, float) noexcept {});
}

template <class Handle, class ContainerFn, class Tree, class ExternalFn>
inline void update_scroll_content_size_rebased(id<NvAppleComponentViewAdapter> adapter, Handle &h,
                                               const nv::host::SceneReader *scene,
                                               const std::unordered_map<const void *, uint32_t> &ids,
                                               ContainerFn &&container_of, Tree *tree, ExternalFn &&is_external,
                                               std::vector<uint32_t> &pending_seeks) {
  update_scroll_content_size(adapter, h, scene, ids, std::forward<ContainerFn>(container_of),
                             [&](uint32_t cid, float dx) {
                               if (tree == nullptr || is_external(cid)) return;
                               if (auto *c = tree->find(cid); c != nullptr && !c->culled && c->view != nil) {
                                 CGRect &base = c->stacking_host_id != 0u ? c->promoted_base_frame : c->base_frame;
                                 base.origin.x += dx;
                                 (void)nv::apple::set_view_frame(c->view, CGRectOffset(base, c->sticky_dx, c->sticky_dy));
                                 nv::apple::sync_outline_layer_host(c->view.layer);
                               }
                             });
  if (h.scroll_range_dirty) pending_seeks.push_back(h.node_id);
}

template <class Tree, class OnScrollFn>
inline void flush_scroll_offsets(id<NvAppleComponentViewAdapter> views, const nv::host::SceneReader *active_scene,
                                 Tree *tree, std::vector<uint32_t> &pending_seeks, std::vector<uint32_t> &scrolled,
                                 OnScrollFn &&on_scroll) {
  if (active_scene == nullptr || ![views respondsToSelector:@selector(nvUpdateScrollView:contentOffset:explicitSeek:)]) {
    pending_seeks.clear(); return;
  }
  std::unordered_set<uint32_t> visited;
  std::vector<uint32_t> next_scrolled;
  auto sync_one = [&](uint32_t nid) {
    if (!visited.insert(nid).second) return;
    auto *h = tree->find(nid);
    if (h == nullptr || h->kind != NodeKind::Scroll || h->culled || h->view == nil) return;
    const NvScrollOffset off = active_scene->scroll_offset(nid);
    const bool seek = h->scroll_seek_pending;
    const bool range_dirty = h->scroll_range_dirty;
    h->scroll_seek_pending = false;
    h->scroll_range_dirty = false;
    const bool moved = !h->has_applied_scroll || range_dirty || std::abs(off.x - h->last_applied_scroll_x) > 0.5f ||
                       std::abs(off.y - h->last_applied_scroll_y) > 0.5f;
    bool applied = true;
    if (seek || moved) {
      applied = [views nvUpdateScrollView:h->view contentOffset:CGPointMake(off.x, off.y) explicitSeek:((seek || range_dirty) ? YES : NO)];
      if (applied) {
        h->has_applied_scroll = true; h->last_applied_scroll_x = off.x; h->last_applied_scroll_y = off.y;
        on_scroll(nid, off.x, off.y);
      }
    }
    if (off.x != 0.0f || off.y != 0.0f || !applied) next_scrolled.push_back(nid);
  };
  for (const uint32_t nid : pending_seeks) sync_one(nid);
  pending_seeks.clear();
  for (const uint32_t prev : scrolled) sync_one(prev);
  for (const NvScrollOffset &off : active_scene->scroll_offsets()) sync_one(off.node_id);
  scrolled = std::move(next_scrolled);
}

template <class AppleView, class ContainerOf, class Tree, class ExternalFn>
inline void sync_scroll_view_after_update(id<NvAppleComponentViewAdapter> views, AppleView &h,
                                          const nv::host::SceneReader &s,
                                          const std::unordered_map<const void *, uint32_t> &ids,
                                          ContainerOf &&container_of, Tree *tree, ExternalFn &&is_external,
                                          std::vector<uint32_t> &pending_seeks) {
  update_scroll_content_size_rebased(views, h, &s, ids, std::forward<ContainerOf>(container_of),
                                     tree, std::forward<ExternalFn>(is_external), pending_seeks);
  if ([views respondsToSelector:@selector(nvUpdateScrollView:contentOffset:explicitSeek:)]) {
    const auto [ox, oy] = resolved_scroll_target_offset(s, h.node_id, &h);
    if ([views nvUpdateScrollView:h.view contentOffset:CGPointMake(ox, oy) explicitSeek:YES]) {
      h.has_applied_scroll = true;
      h.last_applied_scroll_x = ox;
      h.last_applied_scroll_y = oy;
      h.scroll_range_dirty = false;
    }
  }
}

template <class Tree, class AppleView>
inline CGRect sync_sticky_on_place(AppleView &h, CGRect local, uint32_t index, uint32_t parent_id,
                                   bool externally_hosted, const nv::host::SceneReader *scene, Tree *tree,
                                   nv::host::StickyScrollIndex &sticky_index, bool &sticky_toggled) {
  if (!externally_hosted && parent_id != 0u && tree != nullptr) {
    if (const AppleView *p = tree->find(parent_id); p != nullptr && p->kind == NodeKind::Scroll) {
      local.origin.x += p->rtl_origin_shift;
    }
  }
  h.base_frame = local;
  (void)nv::host::refresh_node_sticky(
      externally_hosted ? nullptr : scene, sticky_index, h.node_id, index, h.sticky, h.sticky_dx, h.sticky_dy,
      sticky_toggled, [&](uint32_t sc_id) -> std::pair<float, float> {
        if (const AppleView *sc = tree != nullptr ? tree->find(sc_id) : nullptr;
            sc != nullptr && sc->has_applied_scroll) {
          return {sc->last_applied_scroll_x, sc->last_applied_scroll_y};
        }
        const NvScrollOffset off = scene != nullptr ? scene->scroll_offset(sc_id) : NvScrollOffset{};
        return {off.x, off.y};
      });
  return h.sticky.active() ? CGRectOffset(local, h.sticky_dx, h.sticky_dy) : local;
}

template <class Tree, class ExternalFn>
inline void update_sticky_for_scroller(Tree *tree, nv::host::StickyScrollIndex &sticky_index,
                                       uint32_t scroller_id, float sx, float sy, ExternalFn &&is_external) {
  if (sticky_index.empty() || tree == nullptr) return;
  sticky_index.update_scroller(scroller_id, sx, sy, [&](uint32_t nid, float dx, float dy) {
    auto *h = tree->find(nid);
    if (h == nullptr || h->culled || h->view == nil || is_external(nid)) return;
    h->sticky_dx = dx; h->sticky_dy = dy;
    const CGRect base = h->stacking_host_id != 0u ? h->promoted_base_frame : h->base_frame;
    (void)nv::apple::set_view_frame(h->view, CGRectOffset(base, dx, dy));
    nv::apple::sync_outline_layer_host(h->view.layer);
  });
}

}  // namespace nv::apple
