#pragma once

#import "NveAppleSupport.h"

#import <CoreGraphics/CoreGraphics.h>
#include <stdint.h>

#ifdef __cplusplus
#include <nve/host/retained_tree_batch.hpp>
#include <nve/host/scene_nodes.hpp>

#include <cstddef>
#include <cstdint>
#include <memory>
#include <span>
#endif

NS_ASSUME_NONNULL_BEGIN

@class NveAppleComponentHost;

/// Returns the canonical payload of a runtime resource (`resource_payload`) whose kind matches
/// `expectedKind`, or `nil`.
typedef NSData *_Nullable (^NveAppleResourceProvider)(uint32_t resourceId, uint64_t expectedKind);

/// Schedules a redraw on the mounted `NveApplePaintHostView` realizing `nodeId` (thread-safe;
/// safe to invoke synchronously inside `prepare_batch` or asynchronously from background decodes).
typedef void (^NveAppleInvalidateNode)(uint32_t nodeId);

NS_ASSUME_NONNULL_END

#ifdef __cplusplus
namespace nve::apple {

/// Capability category of a registered Apple component plugin.
enum class ComponentKind : uint8_t {
  NativeView = 0u,
  Paint = 1u,
};

/// Paint order of a `PaintComponent` relative to `CALayer.borderWidth` and child views.
enum class PaintPhase : uint8_t {
  /// Drawn in `NveApplePaintHostView::drawRect:` behind `CALayer.borderWidth` and subviews.
  BeforeBorders = 0u,
  /// Drawn in a lazily attached transparent overlay subview above children.
  Foreground = 1u,
};

/// Context passed to a registered `NativeViewComponent` during view lifecycle callbacks.
///
/// Stack-lived for the duration of a single `create_view` / `update_view` callback.
struct TablePluginContext {
  const nve::host::SceneReader *_Nonnull scene{nullptr};
  const nve::host::NodeData *_Nullable node{nullptr};
  const NodeView *_Nullable view_data{nullptr};
  NveAppleComponentHost *_Nullable host{nil};
  NveAppleResourceProvider _Nullable resources{nil};
  uint32_t node_id{0u};
  uint32_t node_index{0u};
};

/// Common base for opt-in Apple component plugins (`PaintComponent` and `NativeViewComponent`).
///
/// Implementations live inside `packages/modules/<cap>/apple/` and bind their own generated table
/// headers via `nve::host::BoundTable`. `packages/backends/apple` never imports or links optional
/// module frameworks (`WebKit`, `AVFoundation`, `CoreMedia`, `nve::svg_cxx`, `nve::canvas_cxx`).
class ComponentPlugin {
 public:
  virtual ~ComponentPlugin() = default;

  [[nodiscard]] virtual ComponentKind kind() const noexcept = 0;

  /// Canonical `xxh64` key of the module table this component realizes.
  [[nodiscard]] virtual uint64_t table_key() const noexcept = 0;

  /// Tie-break priority when multiple priority-0 modifier plugins attach to the same node.
  [[nodiscard]] virtual int32_t priority() const noexcept { return 0; }

  /// Rebinds the component's `BoundTable` handles to `scene` at the start of every sync pass.
  virtual void bind(const nve::host::SceneReader &scene) noexcept = 0;
};

/// Table-major CoreGraphics painter realized through the shared container-capable
/// `NveApplePaintHostView` (zero per-module view subclasses).
class PaintComponent : public ComponentPlugin {
 public:
  [[nodiscard]] ComponentKind kind() const noexcept final { return ComponentKind::Paint; }

  /// Paint phase relative to borders & children (default: `BeforeBorders`).
  [[nodiscard]] virtual PaintPhase phase() const noexcept { return PaintPhase::BeforeBorders; }

  /// Table-major prep driven by `RetainedTree` (`dirty_owners`, `detached_owners`, and
  /// `resource_dirty_owners`). Implementations bind resource dependencies via `binder` and
  /// schedule redraws on changed nodes via `invalidate_node(node_id)`.
  virtual void prepare_batch(const nve::host::SceneReader &scene,
                             const nve::host::SceneTables &tables,
                             const nve::host::TableReader &table,
                             std::span<const uint32_t> dirty_owners,
                             std::span<const uint32_t> detached_owners,
                             std::span<const uint32_t> resource_dirty_owners,
                             nve::host::ResourceBinder &binder,
                             NveAppleResourceProvider _Nullable resources,
                             NveAppleInvalidateNode _Nullable invalidate_node) = 0;

  /// Paints prepared state for `node_id` into `ctx` over `bounds` during `phase`.
  virtual void paint(uint32_t node_id,
                     CGContextRef _Nullable ctx,
                     CGRect bounds,
                     PaintPhase phase) const noexcept = 0;

  /// Drops all per-node cached payloads when the host tears down its realized views.
  virtual void clear() noexcept {}

  /// Optional inspection helpers (used by parity tests; never called on hot paths).
  [[nodiscard]] virtual bool has_payload(uint32_t node_id) const noexcept {
    (void)node_id;
    return false;
  }
  [[nodiscard]] virtual size_t payload_byte_length(uint32_t node_id) const noexcept {
    (void)node_id;
    return 0u;
  }
};

/// Zero-coupling native-view component boundary for OS-widget leaves (`nve.blur_surface`,
/// `nve.video_player`, `nve.web_view`, `nve.camera.preview`, etc.) realized on Apple hosts.
class NativeViewComponent : public ComponentPlugin {
 public:
  [[nodiscard]] ComponentKind kind() const noexcept final { return ComponentKind::NativeView; }

  /// Optional 8-bit sub-tag (`0..0xFF`); changing it recreates the realized view cleanly.
  [[nodiscard]] virtual uint16_t subtag(uint32_t node_index) const noexcept {
    (void)node_index;
    return 0u;
  }

  /// Optional runtime resource id read by this component for `node_index` (`0` if none).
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

  /// Called immediately before `view` is detached from its superview and released.
  virtual void destroy_view(NvePlatformView *_Nonnull view, uint32_t node_id) {
    (void)view;
    (void)node_id;
  }
};

/// Existing Apple native-view plugin alias (`NativeViewComponent`).
using TablePlugin = NativeViewComponent;

}  // namespace nve::apple
#endif
