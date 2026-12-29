#pragma once

// iOS UIKit native docked-sheet transition host (`UISheetPresentationController` + runtime-probed
// `_UISheetAnimationController` via `NativeViewAppleCore/sheet_anim_core.h`) for
// `nv.shared_transition` sheet destinations (`role == NV_SHARED_TRANSITION_ROLE_SHEET_DESTINATION`).
// Clean no-op on macOS, tvOS, watchOS, and builds or processes with `NV_ALLOW_PRIVATE_APIS=0`.

#import <nv/apple/top_layer.h>

#include <nv/host/scene_reader.hpp>

#include <cstdint>
#include <functional>
#include <memory>

namespace nv::apple {

struct DockedSheetCallbacks {
  /// Resolves the live platform view for `node_id` (`nil` if unmounted).
  std::function<NvPlatformView *_Nullable(uint32_t node_id)> resolve_view;
  /// Invoked when the user interactively dismisses the presented UIKit sheet (`docked == true`
  /// when a matching dock anchor view exists, else `false` for plain dismissal).
  std::function<void(uint32_t destination_node_id, bool docked)> on_os_dismiss;
  /// Optional synchronous content measurer invoked before frame-1 sheet presentation so sheets
  /// open at their exact content height with zero pop/jump.
  std::function<CGSize(uint32_t destination_node_id, CGSize max_size)> measure_sheet_content;
#if !TARGET_OS_OSX
  /// Builds / updates the surface's top-layer pointer recognizer for the presented sheet view.
  std::function<UIGestureRecognizer *_Nullable(float origin_x, float origin_y)> make_press_recognizer;
  std::function<void(UIGestureRecognizer *_Nonnull, float origin_x, float origin_y)> update_press_recognizer_offset;
#endif
};

/// Owns the active iOS UIKit docked-sheet `UIViewController` portal for one `NvAppleSceneReconciler`.
class DockedSheetHost {
 public:
  DockedSheetHost();
  ~DockedSheetHost();
  DockedSheetHost(const DockedSheetHost &) = delete;
  DockedSheetHost &operator=(const DockedSheetHost &) = delete;

  void set_callbacks(DockedSheetCallbacks callbacks);

  /// Captures a dismiss snapshot of any currently hosted sheet content when `scene` is about to
  /// unmount or close it, keeping programmatic dock/dismiss animations crisp instead of blank.
  void prepare_unmount(const nv::host::SceneReader &scene);

  /// Reconciles active `nv.shared_transition` sheet destinations against the synced view tree.
  /// Fast-paths in O(1) when the scene carries no `nv.shared_transition` table or SPI is disabled.
  void sync(const nv::host::SceneReader &scene, NvPlatformView *_Nullable root);

  /// Retries any deferred presentation once the host root joins a window or a prior dismissal ends.
  void retry_pending_present();

  /// Returns `true` when a presentation is waiting for a window or prior dismissal to complete.
  [[nodiscard]] bool has_pending() const noexcept;

  /// Dismisses any presented docked-sheet view controller (`closingFromRust = YES`) and resets state.
  void clear();

  /// Returns whether `node_id` is currently hosted inside an active native docked-sheet controller.
  [[nodiscard]] bool is_presenting(uint32_t node_id) const noexcept;

 private:
  struct Impl;
  std::shared_ptr<Impl> impl_;
};

}  // namespace nv::apple
