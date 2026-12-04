#pragma once
#import "NveAppleSceneReconciler.h"
#include <nve/host/retained_tree.hpp>
#include <algorithm>
#include <cmath>
#include <cstdint>
#include <unordered_map>
#include <unordered_set>
#include <vector>

namespace nve::apple {

template <class Handle, class ContainerFn>
inline void update_scroll_content_size(id<NveAppleComponentViewAdapter> adapter, const Handle &h,
                                       const std::unordered_map<const void *, uint32_t> &ids, ContainerFn &&container_of) {
  if (h.kind != NodeKind::Scroll || ![adapter respondsToSelector:@selector(nveUpdateScrollView:contentSize:)]) return;
  CGSize content = h.view.frame.size;
  for (NvePlatformView *kv in container_of(h).subviews) {
    if (ids.count((__bridge const void *)kv) == 0u) continue;
    content.width = std::max(content.width, CGRectGetMaxX(kv.frame));
    content.height = std::max(content.height, CGRectGetMaxY(kv.frame));
  }
  [adapter nveUpdateScrollView:h.view contentSize:content];
}

template <class Tree>
inline void flush_scroll_offsets(id<NveAppleComponentViewAdapter> views, const nve::host::SceneReader *active_scene,
                                 Tree *tree, std::vector<uint32_t> &pending_seeks, std::vector<uint32_t> &scrolled) {
  if (active_scene == nullptr || ![views respondsToSelector:@selector(nveUpdateScrollView:contentOffset:explicitSeek:)]) {
    pending_seeks.clear(); return;
  }
  std::unordered_set<uint32_t> visited;
  std::vector<uint32_t> next_scrolled;
  auto sync_one = [&](uint32_t nid) {
    if (!visited.insert(nid).second) return;
    auto *h = tree->find(nid);
    if (h == nullptr || h->kind != NodeKind::Scroll) return;
    const NveScrollOffset off = active_scene->scroll_offset(nid);
    if (off.x != 0.0f || off.y != 0.0f) next_scrolled.push_back(nid);
    const bool seek = h->scroll_seek_pending;
    h->scroll_seek_pending = false;
    const bool moved = !h->has_applied_scroll || std::abs(off.x - h->last_applied_scroll_x) > 0.5f ||
                       std::abs(off.y - h->last_applied_scroll_y) > 0.5f;
    if (seek || moved) {
      h->has_applied_scroll = true; h->last_applied_scroll_x = off.x; h->last_applied_scroll_y = off.y;
      [views nveUpdateScrollView:h->view contentOffset:CGPointMake(off.x, off.y) explicitSeek:(seek ? YES : NO)];
    }
  };
  for (const uint32_t nid : pending_seeks) sync_one(nid);
  pending_seeks.clear();
  for (const uint32_t prev : scrolled) sync_one(prev);
  for (const NveScrollOffset &off : active_scene->scroll_offsets()) sync_one(off.node_id);
  scrolled = std::move(next_scrolled);
}

}  // namespace nve::apple
