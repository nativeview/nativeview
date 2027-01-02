#pragma once

// Shared UIKit scene-walker helpers for native shared-element transitions (`ZoomTransition.mm`
// and `DockedSheet.mm`): single-sourced so neither file duplicates tree-visibility or presenter
// lookup logic.

#import <nv/apple/top_layer.h>

#include <nv/host/scene_reader.hpp>

#include <memory>

#if !TARGET_OS_OSX && !TARGET_OS_TV

namespace nv::apple::detail {

inline UIViewController *_Nullable find_presenting_vc(UIView *_Nullable view) {
  UIResponder *r = view;
  while (r != nil) {
    if ([r isKindOfClass:[UIViewController class]]) {
      UIViewController *vc = (UIViewController *)r;
      while (vc.presentedViewController != nil && !vc.presentedViewController.isBeingDismissed) {
        vc = vc.presentedViewController;
      }
      return vc;
    }
    r = r.nextResponder;
  }
  return nil;
}

/// Presents what `impl` still has to present a moment later, because no view controller can do it
/// now. At most one retry waits, and `attempts` limits how often it starts again.
template <class Impl>
void schedule_pending_retry(const std::shared_ptr<Impl> &impl, int attempts) {
  if (impl->retry_scheduled || attempts <= 0) return;
  impl->retry_scheduled = true;
  std::weak_ptr<Impl> weakImpl = impl;
  dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 50 * static_cast<int64_t>(NSEC_PER_MSEC)),
                 dispatch_get_main_queue(), ^{
    auto shared = weakImpl.lock();
    if (!shared) return;
    shared->retry_scheduled = false;
    if (shared->pending.dest_id == 0u || shared->presented_vc != nil) return;
    shared->present_pending(attempts - 1);
  });
}

inline bool is_subtree_hidden(const nv::host::SceneReader &scene, uint32_t startIdx) noexcept {
  uint32_t idx = startIdx;
  const uint32_t cap = scene.node_capacity();
  for (uint32_t hop = 0u; hop <= cap; ++hop) {
    if (!scene.is_live(idx) || scene.box_kind(idx) == NV_BOX_KIND_NONE) return true;
    const NvNodeRow *row = scene.row(idx);
    if (row == nullptr || row->parent == 0u) break;
    const uint32_t pIdx = nv::host::node_index(row->parent);
    if (pIdx == idx || pIdx >= cap) break;
    idx = pIdx;
  }
  return false;
}

inline bool is_descendant_of(const nv::host::SceneReader &scene, uint32_t startIdx, uint32_t ancestorId) noexcept {
  uint32_t idx = startIdx;
  const uint32_t cap = scene.node_capacity();
  for (uint32_t hop = 0u; hop <= cap; ++hop) {
    const NvNodeRow *row = scene.is_live(idx) ? scene.row(idx) : nullptr;
    if (row == nullptr) return false;
    if (nv::host::make_node_id(idx, row->generation) == ancestorId) return true;
    if (row->parent == 0u) break;
    const uint32_t pIdx = nv::host::node_index(row->parent);
    if (pIdx == idx || pIdx >= cap) break;
    idx = pIdx;
  }
  return false;
}

}  // namespace nv::apple::detail

#endif
