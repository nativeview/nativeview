#pragma once

#import "NveAppleSupport.h"

#include <stdint.h>

#ifdef __cplusplus
#include <nve/host/scene_nodes.hpp>

#include <cstdint>
#include <memory>
#include <span>
#endif

NS_ASSUME_NONNULL_BEGIN

@class NveAppleComponentHost;

/// Returns the canonical payload of a runtime resource (`resource_payload`) whose kind matches
/// `expectedKind`, or `nil`.
typedef NSData *_Nullable (^NveAppleResourceProvider)(uint32_t resourceId, uint64_t expectedKind);

NS_ASSUME_NONNULL_END

#ifdef __cplusplus
namespace nve::apple {

/// Context passed to a registered `TablePlugin` during view lifecycle and command dispatch.
///
/// Stack-lived for the duration of a single callback; `node` and `view_data` are populated for
/// `create_view` / `update_view` and `nullptr` during `handle_command`.
struct TablePluginContext {
  const nve::host::SceneReader *_Nonnull scene{nullptr};
  const nve::host::NodeData *_Nullable node{nullptr};
  const NodeView *_Nullable view_data{nullptr};
  NveAppleComponentHost *_Nullable host{nil};
  NveAppleResourceProvider _Nullable resources{nil};
  uint32_t node_id{0u};
  uint32_t node_index{0u};
};

/// Zero-coupling plugin boundary for opt-in module tables (e.g. `nve.blur_surface`,
/// `nve.video_player`, `nve.web_view`, `nve.camera.preview`) realized on Apple hosts.
///
/// Implementations live inside `packages/modules/<cap>/apple/` and bind their own generated table
/// headers via `nve::host::BoundTable`. `hosts/apple-common` never imports or links optional
/// module frameworks (`WebKit`, `AVFoundation`, `CoreMedia`, VisionCamera).
class TablePlugin {
 public:
  virtual ~TablePlugin() = default;

  /// Canonical `xxh64` key of the module table this plugin realizes.
  [[nodiscard]] virtual uint64_t table_key() const noexcept = 0;

  /// Tie-break priority when multiple registered plugin tables attach to the same node (higher wins).
  [[nodiscard]] virtual int32_t priority() const noexcept { return 0; }

  /// Rebinds the plugin's `BoundTable` handles to `scene` at the start of every sync pass.
  virtual void bind(const nve::host::SceneReader &scene) noexcept = 0;

  /// Returns `true` when this plugin realizes live node index `node_index` in the bound scene.
  [[nodiscard]] virtual bool matches(uint32_t node_index) const noexcept = 0;

  /// Optional 16-bit sub-tag (`0..0xFFFF`); changing it recreates the realized view cleanly.
  [[nodiscard]] virtual uint16_t subtag(uint32_t node_index) const noexcept {
    (void)node_index;
    return 0u;
  }

  /// Optional runtime resource id read by this plugin for `node_index` (`0` if none).
  [[nodiscard]] virtual uint32_t resource_id(uint32_t node_index) const noexcept {
    (void)node_index;
    return 0u;
  }

  /// Creates the platform view realizing a matched node.
  [[nodiscard]] virtual NvePlatformView *_Nullable create_view(const TablePluginContext &ctx) = 0;

  /// Applies module-table props (and any plugin-specific layer composition) to `view`.
  ///
  /// The reconciler has already applied `apply_common_layer_style` and `apply_node_accessibility`
  /// directly (without calling platform `nveUpdateNativeView:`, preserving UIKit
  /// `userInteractionEnabled` on interactive native views such as `WKWebView`).
  virtual void update_view(NvePlatformView *_Nonnull view, const TablePluginContext &ctx) = 0;

  /// Container subview receiving realized NVE children (defaults to `view` itself; UIKit
  /// `UIVisualEffectView` returns `contentView`).
  [[nodiscard]] virtual NvePlatformView *_Nullable child_container(NvePlatformView *_Nonnull view) const {
    return view;
  }

  /// Handles one imperative `NveTableCommand` targeting this plugin's `table_key()`.
  virtual bool handle_command(NvePlatformView *_Nonnull view,
                              uint32_t op,
                              std::span<const uint8_t> payload,
                              const TablePluginContext &ctx) {
    (void)view;
    (void)op;
    (void)payload;
    (void)ctx;
    return false;
  }

  /// Called immediately before `view` is detached from its superview and released.
  virtual void destroy_view(NvePlatformView *_Nonnull view, uint32_t node_id) {
    (void)view;
    (void)node_id;
  }
};

}  // namespace nve::apple
#endif
