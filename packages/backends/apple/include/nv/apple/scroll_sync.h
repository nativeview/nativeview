#pragma once
#import <nv/apple/scene_reconciler.h>
#import <nv/apple/support.h>
#include <nv/host/retained_tree.hpp>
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

template <class Handle, class ContainerFn>
inline void update_scroll_content_size(id<NvAppleComponentViewAdapter> adapter, const Handle &h,
                                       const nv::host::SceneReader *scene,
                                       const std::unordered_map<const void *, uint32_t> &ids,
                                       ContainerFn &&container_of) {
  if (h.kind != NodeKind::Scroll || h.culled || h.view == nil ||
      ![adapter respondsToSelector:@selector(nvUpdateScrollView:contentSize:)]) return;
  // Layout boxes, not transformed bounding boxes: an animating child transform (`nv.transform`)
  // never resizes the scrollable content. Compute from the scene's layout rects so `contentSize`
  // stays exact even when offscreen scroll descendants are culled.
  CGSize content = untransformed_frame(h.view).size;
  if (scene != nullptr) {
    const uint32_t s_idx = nv::host::node_index(h.node_id);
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
      if (is_rtl) content.width = std::max<CGFloat>(content.width, sr.width - min_x);
      [adapter nvUpdateScrollView:h.view contentSize:content];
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

template <class Tree>
inline void flush_scroll_offsets(id<NvAppleComponentViewAdapter> views, const nv::host::SceneReader *active_scene,
                                 Tree *tree, std::vector<uint32_t> &pending_seeks, std::vector<uint32_t> &scrolled) {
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
    h->scroll_seek_pending = false;
    const bool moved = !h->has_applied_scroll || std::abs(off.x - h->last_applied_scroll_x) > 0.5f ||
                       std::abs(off.y - h->last_applied_scroll_y) > 0.5f;
    bool applied = true;
    if (seek || moved) {
      applied = [views nvUpdateScrollView:h->view contentOffset:CGPointMake(off.x, off.y) explicitSeek:(seek ? YES : NO)];
      if (applied) {
        h->has_applied_scroll = true; h->last_applied_scroll_x = off.x; h->last_applied_scroll_y = off.y;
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

template <class AppleView, class ContainerOf>
inline void sync_scroll_view_after_update(id<NvAppleComponentViewAdapter> views, AppleView &h,
                                          const nv::host::SceneReader &s,
                                          const std::unordered_map<const void *, uint32_t> &ids,
                                          ContainerOf container_of) {
  update_scroll_content_size(views, h, &s, ids, container_of);
  if ([views respondsToSelector:@selector(nvUpdateScrollView:contentOffset:explicitSeek:)]) {
    const auto [ox, oy] = resolved_scroll_target_offset(s, h.node_id, &h);
    if ([views nvUpdateScrollView:h.view contentOffset:CGPointMake(ox, oy) explicitSeek:YES]) {
      h.has_applied_scroll = true;
      h.last_applied_scroll_x = ox;
      h.last_applied_scroll_y = oy;
    }
  }
}

}  // namespace nv::apple
