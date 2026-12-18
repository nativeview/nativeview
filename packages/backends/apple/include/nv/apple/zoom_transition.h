#pragma once

// iOS 18+ UIKit native zoom transition host (`UIViewController.preferredTransition =
// [UIViewControllerTransition zoomWithOptions:sourceViewProvider:]`) for `nv.shared_transition`
// zoom destinations (`role == NV_SHARED_TRANSITION_ROLE_ZOOM_DESTINATION`).
// Clean no-op on macOS, tvOS, and iOS < 18.

#import <nv/apple/top_layer.h>

#include <nv/host/scene_reader.hpp>

#include <cstdint>
#include <functional>
#include <memory>

namespace nv::apple {

struct ZoomTransitionCallbacks {
  /// Resolves the live platform view for `node_id` (`nil` if unmounted).
  std::function<NvPlatformView *_Nullable(uint32_t node_id)> resolve_view;
  /// Invoked when the user interactively dismisses the presented zoom view controller.
  std::function<void(uint32_t destination_node_id)> on_os_dismiss;
#if !TARGET_OS_OSX
  /// Builds the surface's top-layer pointer recognizer for the presented zoom container.
  std::function<UIGestureRecognizer *_Nullable(float origin_x, float origin_y)> make_press_recognizer;
  std::function<void(UIGestureRecognizer *_Nonnull, float origin_x, float origin_y)> update_press_recognizer_offset;
#endif
};

/// Owns the active iOS 18+ UIKit zoom `UIViewController` portal for one `NvAppleSceneReconciler`.
class ZoomTransitionHost {
 public:
  ZoomTransitionHost();
  ~ZoomTransitionHost();
  ZoomTransitionHost(const ZoomTransitionHost &) = delete;
  ZoomTransitionHost &operator=(const ZoomTransitionHost &) = delete;

  void set_callbacks(ZoomTransitionCallbacks callbacks);

  /// Reconciles active `nv.shared_transition` zoom destinations against the synced view tree.
  /// Fast-paths in O(1) when the scene carries no `nv.shared_transition` table or on non-iOS 18+.
  void sync(const nv::host::SceneReader &scene, NvPlatformView *_Nullable root);

  /// Dismisses any presented zoom view controller (`closingFromRust = YES`) and resets state.
  void clear();

  /// Returns whether `node_id` is currently hosted inside an active iOS 18+ zoom view controller.
  [[nodiscard]] bool is_presenting(uint32_t node_id) const noexcept;

 private:
  struct Impl;
  std::shared_ptr<Impl> impl_;
};

}  // namespace nv::apple
