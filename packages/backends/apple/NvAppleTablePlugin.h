#pragma once

#import "NvAppleSupport.h"

#import <CoreGraphics/CoreGraphics.h>
#include <stdint.h>

#ifdef __cplusplus
#include <nv/host/retained_tree_batch.hpp>
#include <nv/host/scene_nodes.hpp>

#include <cstddef>
#include <cstdint>
#include <cstring>
#include <memory>
#include <span>
#include <vector>
#endif

NS_ASSUME_NONNULL_BEGIN

@class NvAppleComponentHost;

/// Returns the canonical payload of a runtime resource (`resource_payload`) whose kind matches
/// `expectedKind`, or `nil`.
typedef NSData *_Nullable (^NvAppleResourceProvider)(uint32_t resourceId, uint64_t expectedKind);

/// Schedules a redraw on the mounted `NvApplePaintHostView` realizing `nodeId` (thread-safe;
/// safe to invoke synchronously inside `prepare_batch` or asynchronously from background decodes).
typedef void (^NvAppleInvalidateNode)(uint32_t nodeId);

NS_ASSUME_NONNULL_END

#ifdef __cplusplus
namespace nv::apple {

/// Capability category of a registered Apple component plugin.
enum class ComponentKind : uint8_t { NativeView = 0u, Paint = 1u };
enum class PaintPhase : uint8_t { BeforeBorders = 0u, Foreground = 1u };

/// Stack-lived context passed to `NativeViewComponent` `create_view` / `update_view` callbacks.
struct TablePluginContext {
  const nv::host::SceneReader *_Nonnull scene{nullptr};
  const nv::host::NodeData *_Nullable node{nullptr};
  const NodeView *_Nullable view_data{nullptr};
  NvAppleComponentHost *_Nullable host{nil};
  NvAppleResourceProvider _Nullable resources{nil};
  uint32_t node_id{0u}, node_index{0u};
  const nv::host::SceneTables *_Nullable tables{nullptr};
};

/// Common base for opt-in Apple component plugins (`PaintComponent` and `NativeViewComponent`).
///
/// Implementations live inside `packages/modules/<cap>/apple/` and bind their own generated table
/// headers via `nv::host::BoundTable`. `packages/backends/apple` never imports or links optional
/// module frameworks (`WebKit`, `AVFoundation`, `CoreMedia`, `ImageIO`, `nv::svg_cxx`, `nv::canvas_cxx`).
class ComponentPlugin {
 public:
  virtual ~ComponentPlugin() = default;

  [[nodiscard]] virtual ComponentKind kind() const noexcept = 0;

  /// Canonical `xxh64` key of the module table this component realizes.
  [[nodiscard]] virtual uint64_t table_key() const noexcept = 0;

  /// Tie-break priority when multiple priority-0 modifier plugins attach to the same node.
  [[nodiscard]] virtual int32_t priority() const noexcept { return 0; }

  /// Rebinds the component's `BoundTable` handles to `scene` at the start of every sync pass.
  virtual void bind(const nv::host::SceneReader &scene) noexcept = 0;

  /// Clears retained plugin caches/state when the host tears down or resets mounted views.
  virtual void clear() noexcept {}

  /// Notifies the plugin of OS memory pressure or backgrounding so it can trim caches.
  virtual void on_memory_pressure(NvMemoryPressureLevel level) noexcept { (void)level; }
};

using nv::host::for_each_unique_owner;

/// Copies `data` into `dst` only when the byte content differs; returns `true` iff `dst` changed.
[[nodiscard]] inline bool assign_nsdata_bytes(std::vector<uint8_t> &dst, NSData *_Nullable data) {
  const uint8_t *src = data != nil && data.length > 0u ? static_cast<const uint8_t *>(data.bytes) : nullptr;
  const size_t len = data != nil ? data.length : 0u;
  if (len == dst.size() && (len == 0u || std::memcmp(src, dst.data(), len) == 0)) return false;
  if (len == 0u) dst.clear(); else dst.assign(src, src + len);
  return true;
}

/// Per-node CoreGraphics paint context handed to `PaintComponent::paint`.
struct PaintContext {
  uint32_t node_id = 0u;
  CGContextRef _Nullable ctx = nullptr;
  CGRect bounds{};
  CGFloat corner_radius = 0.0;
  PaintPhase phase = PaintPhase::BeforeBorders;
};

/// Table-major CoreGraphics painter realized through the shared `NvApplePaintHostView`.
class PaintComponent : public ComponentPlugin {
 public:
  [[nodiscard]] ComponentKind kind() const noexcept final { return ComponentKind::Paint; }
  [[nodiscard]] virtual PaintPhase phase() const noexcept { return PaintPhase::BeforeBorders; }
  [[nodiscard]] virtual bool invalidates_on_children() const noexcept { return false; }
  [[nodiscard]] virtual bool watches_typography() const noexcept { return false; }
  virtual void prepare_batch(const nv::host::SceneReader &scene, const nv::host::SceneTables &tables,
                             const nv::host::TableReader &table, std::span<const uint32_t> dirty_owners,
                             std::span<const uint32_t> detached_owners, std::span<const uint32_t> resource_dirty_owners,
                             nv::host::ResourceBinder &binder, NvAppleResourceProvider _Nullable resources,
                             NvAppleInvalidateNode _Nullable invalidate_node, bool full) = 0;
  virtual void prune_inactive(const nv::host::SceneReader &scene) noexcept { (void)scene; }
  virtual void paint(const PaintContext &paint) const noexcept = 0;
  [[nodiscard]] virtual bool has_payload(uint32_t node_id) const noexcept { (void)node_id; return false; }
  [[nodiscard]] virtual size_t payload_byte_length(uint32_t node_id) const noexcept { (void)node_id; return 0u; }
};

/// Zero-coupling native-view component boundary for OS-widget leaves realized on Apple hosts.
class NativeViewComponent : public ComponentPlugin {
 public:
  [[nodiscard]] ComponentKind kind() const noexcept final { return ComponentKind::NativeView; }
  [[nodiscard]] virtual uint8_t subtag(uint32_t node_index) const noexcept { (void)node_index; return 0u; }
  [[nodiscard]] virtual bool needs_view_data() const noexcept { return false; }
  [[nodiscard]] virtual uint32_t resource_id(uint32_t node_index) const noexcept { (void)node_index; return 0u; }
  [[nodiscard]] virtual NvPlatformView *_Nullable create_view(const TablePluginContext &ctx) = 0;
  virtual void update_view(NvPlatformView *_Nonnull view, const TablePluginContext &ctx) = 0;
  [[nodiscard]] virtual NvPlatformView *_Nullable child_container(NvPlatformView *_Nonnull view) const { return view; }
  virtual void destroy_view(NvPlatformView *_Nonnull view, uint32_t node_id) { (void)view; (void)node_id; }
  /// Requests platform focus on `view`; returns `true` when handled.
  virtual bool focus_view(NvPlatformView *_Nonnull view) { (void)view; return false; }
  /// Releases platform focus from `view`; returns `true` when handled.
  virtual bool blur_view(NvPlatformView *_Nonnull view) { (void)view; return false; }
  /// Returns `true` when `view` currently holds platform focus.
  [[nodiscard]] virtual bool is_view_focused(NvPlatformView *_Nonnull view) const { (void)view; return false; }
};

}  // namespace nv::apple
#endif
