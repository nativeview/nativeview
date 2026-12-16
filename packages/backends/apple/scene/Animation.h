#pragma once

#import <QuartzCore/QuartzCore.h>
#import <nv/apple/support.h>

#include <nv/host/scene_reader.hpp>

#include <cstdint>
#include <functional>
#include <unordered_map>
#include <vector>

namespace nv::apple {

inline CALayer *anim_layer_for_view(NvPlatformView *view) {
  if (view == nil) return nil;
#if TARGET_OS_OSX
  if (!view.wantsLayer) view.wantsLayer = YES;
#endif
  return view.layer;
}

/// Thin Core Animation applier for `NvSceneView::compositor_animations`.
///
/// Diffs active tracks by `(node_id, track_id, generation)` against `CALayer` animation keys
/// (`"nv.anim.<track_id>"`) and removes stale keys when tracks settle or nodes unmount.
class CompositorAnimApplier {
 public:
  void sync(const nv::host::SceneReader &scene,
            const std::function<CALayer *(uint32_t node_id)> &layer_for_node);
  void sync(std::span<const NvCompositorAnimation> anims,
            std::span<const NvAnimKeyframe> all_kfs,
            const std::function<CALayer *(uint32_t node_id)> &layer_for_node);
  void remove_node(uint32_t node_id, CALayer *layer);
  void clear();

 private:
  struct ActiveTrack {
    uint32_t track_id = 0u;
    uint32_t generation = 0u;
    uint64_t stamp = 0u;
  };
  std::unordered_map<uint32_t, std::vector<ActiveTrack>> active_;
  uint64_t sync_stamp_ = 0u;
};

}  // namespace nv::apple
