#pragma once
#import <nv/apple/scene_reconciler.h>
#import <nv/apple/support.h>
#include <nv/host/retained_tree.hpp>
#include <algorithm>
#include <cmath>
#include <cstdint>
#include <unordered_map>
#include <unordered_set>
#include <vector>

namespace nv::apple {

template <class Handle, class ContainerFn>
inline void update_scroll_content_size(id<NvAppleComponentViewAdapter> adapter, const Handle &h,
                                       const std::unordered_map<const void *, uint32_t> &ids, ContainerFn &&container_of) {
  if (h.kind != NodeKind::Scroll || ![adapter respondsToSelector:@selector(nvUpdateScrollView:contentSize:)]) return;
  // Layout boxes, not transformed bounding boxes: an animating child transform (`nv.transform`)
  // never resizes the scrollable content.
  CGSize content = untransformed_frame(h.view).size;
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
    if (h == nullptr || h->kind != NodeKind::Scroll) return;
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

}  // namespace nv::apple
