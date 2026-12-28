#pragma once

#import <nv/apple/support.h>

#import <CoreGraphics/CoreGraphics.h>
#include <stdint.h>

#ifdef __cplusplus
#include <nv/host/detail/retained_tree_batch.hpp>
#include <nv/host/scene_nodes.hpp>

#include <atomic>
#include <cstddef>
#include <cstdint>
#include <cstring>
#include <memory>
#include <span>
#include <unordered_set>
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

/// Implemented by native Apple views that own continuous pointer drags directly (e.g. sliders),
/// allowing host gesture/scroll arbiters to yield without coupling to widget classes.
@protocol NvContinuousDragView <NSObject>
- (BOOL)nvOwnsContinuousDrag;
@end

/// Implemented by native Apple views that own primary pointer handling directly (e.g. segmented
/// controls, color wells), letting host raw-pointer dispatch yield without blocking scroll cancel.
@protocol NvNativePointerView <NSObject>
- (BOOL)nvOwnsNativePointer;
@end

NS_ASSUME_NONNULL_END

#ifdef __cplusplus
namespace nv::apple {

/// Capability category of a registered Apple component plugin.
enum class PluginKind : uint8_t { NativeView = 0u, Paint = 1u };
enum class PaintPhase : uint8_t { BeforeBorders = 0u, Foreground = 1u };

/// Zero-copy borrowed resource lookup valid only while the runtime scene guard is held.
struct ResourceSpanProvider {
  std::span<const uint8_t> (*_Nullable lookup)(void *_Nullable ctx, uint32_t resource_id, uint64_t expected_kind) =
      nullptr;
  void *_Nullable ctx = nullptr;

  [[nodiscard]] explicit operator bool() const noexcept { return lookup != nullptr; }
  [[nodiscard]] std::span<const uint8_t> operator()(uint32_t resource_id, uint64_t expected_kind) const noexcept {
    return lookup != nullptr ? lookup(ctx, resource_id, expected_kind) : std::span<const uint8_t>{};
  }
};

/// Stack-lived context passed to `NativeViewComponent` `create_view` / `update_view` callbacks.
struct TablePluginContext {
  const nv::host::SceneReader *_Nonnull scene{nullptr};
  const nv::host::NodeData *_Nullable node{nullptr};
  const NodeView *_Nullable view_data{nullptr};
  NvAppleComponentHost *_Nullable host{nil};
  NvAppleResourceProvider _Nullable resources{nil};
  uint32_t node_id{0u}, node_index{0u};
  const nv::host::SceneTables *_Nullable tables{nullptr};
  ResourceSpanProvider span_resources{};
};

/// Common base for opt-in Apple component plugins (`PaintComponent` and `NativeViewComponent`).
///
/// Implementations live inside `packages/modules/<cap>/apple/` and bind their own generated table
/// headers via `nv::host::BoundTable`. `packages/backends/apple` never imports or links optional
/// module frameworks (`WebKit`, `AVFoundation`, `CoreMedia`, `ImageIO`, `nv::svg_cxx`, `nv::canvas_cxx`).
class ComponentPlugin {
 public:
  virtual ~ComponentPlugin() = default;

  [[nodiscard]] virtual PluginKind kind() const noexcept = 0;

  /// Canonical `xxh64` key of the module table this component realizes.
  [[nodiscard]] virtual uint64_t table_key() const noexcept = 0;

  /// Tie-break priority when multiple priority-0 modifier plugins attach to the same node.
  [[nodiscard]] virtual int32_t priority() const noexcept { return 0; }
  /// `true` when child visibility/list mutations require re-evaluating this component's paint or subtag.
  [[nodiscard]] virtual bool invalidates_on_children() const noexcept { return false; }

  /// Rebinds the component's `BoundTable` handles to `scene` at the start of every sync pass.
  virtual void bind(const nv::host::SceneReader &scene) noexcept = 0;

  /// Clears retained plugin caches/state when the host tears down or resets mounted views.
  virtual void clear() noexcept {}

  /// Current system animation preference, replayed on lazy attachment.
  virtual void set_reduced_motion(bool) noexcept {}

  /// Notifies the plugin of OS memory pressure or backgrounding so it can trim caches.
  virtual void on_memory_pressure(NvMemoryPressureLevel level) noexcept { (void)level; }
  /// `true` when this plugin overrides `measure_leaf` and registers a runtime leaf measurer.
  [[nodiscard]] virtual bool has_leaf_measurer() const noexcept { return false; }
  /// Optional intrinsic leaf measurement callback registered on `NvRuntimeApi::set_leaf_measurer`.
  [[nodiscard]] virtual bool measure_leaf(const NvLeafMeasureInput &input, float &out_w, float &out_h) const noexcept {
    (void)input; (void)out_w; (void)out_h; return false;
  }
};

/// Lightweight lazy descriptor for an opt-in Apple `ComponentPlugin` (`PaintComponent` or
/// `NativeViewComponent`). Registering a descriptor performs zero heap allocations and zero
/// Objective-C class loading; `factory(ctx)` is invoked at most once when a live scene contains
/// a table matching `table_key`.
struct LazyPluginDescriptor {
  uint64_t table_key = 0u;
  int32_t priority = 0;
  std::shared_ptr<ComponentPlugin> (*_Nullable factory)(void *_Nullable ctx) = nullptr;
  void *_Nullable ctx = nullptr;
  /// Optional stateless C leaf measurer registered directly on `NvRuntimeApi::set_leaf_measurer`
  /// (`ctx = nullptr`) so Frame-0 layout works without instantiating the plugin object.
  NvRuntimeMeasureLeafFn _Nullable leaf_measurer = nullptr;
};

/// Shared C trampoline turning a stateless `bool(const NvLeafMeasureInput&, float&, float&) noexcept`
/// measurer into an `NvRuntimeMeasureLeafFn` without instantiating the owning plugin object.
template <bool (*MeasureFn)(const NvLeafMeasureInput &, float &, float &) noexcept>
inline uint32_t leaf_measure_c_thunk(void *_Nullable, const NvLeafMeasureInput *_Nullable input,
                                     float *_Nullable out_w, float *_Nullable out_h) noexcept {
  if (input == nullptr || out_w == nullptr || out_h == nullptr) return 0u;
  @autoreleasepool {
    return MeasureFn(*input, *out_w, *out_h) ? 1u : 0u;
  }
}

/// Opt-in compile-time traits linking a module factory function to its lazy descriptor so
/// `register_view_plugins` registers it without eager heap allocation or ObjC class loading.
template <auto FactoryFn>
struct LazyPluginTraits {
  static constexpr bool kHasDescriptor = false;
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
  [[nodiscard]] PluginKind kind() const noexcept final { return PluginKind::Paint; }
  [[nodiscard]] virtual PaintPhase phase() const noexcept { return PaintPhase::BeforeBorders; }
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
  [[nodiscard]] PluginKind kind() const noexcept final { return PluginKind::NativeView; }
  [[nodiscard]] virtual uint8_t subtag(uint32_t node_index) const noexcept { (void)node_index; return 0u; }
  [[nodiscard]] virtual bool needs_view_data() const noexcept { return false; }
  /// Returns `true` when this component is a surface/container view (such as `nv.glass`) that
  /// delegates `Pressable` / click recognition to the host's `NvAppleNodePressRecognizer` instead
  /// of handling `UIControl`/`NSControl` target-actions itself.
  [[nodiscard]] virtual bool uses_host_press_recognizer() const noexcept { return false; }
  [[nodiscard]] virtual uint32_t resource_id(uint32_t node_index) const noexcept { (void)node_index; return 0u; }
  virtual void bind_resources(uint32_t node_id, uint32_t node_index, nv::host::ResourceBinder &binder) const {
    binder.set_one(node_id, resource_id(node_index));
  }
  [[nodiscard]] virtual NvPlatformView *_Nullable create_view(const TablePluginContext &ctx) = 0;
  virtual void update_view(NvPlatformView *_Nonnull view, const TablePluginContext &ctx) = 0;
  [[nodiscard]] virtual NvPlatformView *_Nullable child_container(NvPlatformView *_Nonnull view) const { return view; }
  virtual void destroy_view(NvPlatformView *_Nonnull view, uint32_t node_id) { (void)view; (void)node_id; }
  virtual bool focus_view(NvPlatformView *_Nonnull view) { (void)view; return false; }
  virtual bool blur_view(NvPlatformView *_Nonnull view) { (void)view; return false; }
  [[nodiscard]] virtual bool is_view_focused(NvPlatformView *_Nonnull view) const { (void)view; return false; }
};

/// Platform first-responder focus helpers shared across Apple `NativeViewComponent` leaves.
#if TARGET_OS_OSX
[[nodiscard]] inline bool focus_platform_view(NvPlatformView *_Nonnull view) { return view.window != nil && [view.window makeFirstResponder:view]; }
[[nodiscard]] inline bool is_platform_view_focused(NvPlatformView *_Nonnull view) { return view.window != nil && view.window.firstResponder == view; }
inline bool blur_platform_view(NvPlatformView *_Nonnull view) { return is_platform_view_focused(view) && [view.window makeFirstResponder:nil]; }
#else
[[nodiscard]] inline bool focus_platform_view(NvPlatformView *_Nonnull view) { return [view becomeFirstResponder]; }
[[nodiscard]] inline bool is_platform_view_focused(NvPlatformView *_Nonnull view) { return [view isFirstResponder]; }
inline bool blur_platform_view(NvPlatformView *_Nonnull view) { return [view resignFirstResponder]; }
#endif

/// Returns true when `view` is or sits inside a native view implementing `NvContinuousDragView`
/// that currently owns continuous pointer tracking directly without core raw-pointer capture.
[[nodiscard]] inline bool owns_continuous_drag(NvPlatformView *_Nullable view) noexcept {
  for (NvPlatformView *v = view; v != nil; v = v.superview) {
    if ([v conformsToProtocol:@protocol(NvContinuousDragView)]) {
      return [(id<NvContinuousDragView>)v nvOwnsContinuousDrag] ? true : false;
    }
  }
  return false;
}

/// Returns true when `view` is or sits inside a native view that owns primary pointer handling
/// directly (`NvNativePointerView` or `NvContinuousDragView`), suppressing fallback raw-pointer down.
[[nodiscard]] inline bool owns_native_pointer(NvPlatformView *_Nullable view) noexcept {
  for (NvPlatformView *v = view; v != nil; v = v.superview) {
    if ([v conformsToProtocol:@protocol(NvContinuousDragView)] &&
        [(id<NvContinuousDragView>)v nvOwnsContinuousDrag]) {
      return true;
    }
    if ([v conformsToProtocol:@protocol(NvNativePointerView)] &&
        [(id<NvNativePointerView>)v nvOwnsNativePointer]) {
      return true;
    }
  }
  return false;
}

/// Returns `it->second.bytes.size()` when `node_id` is cached in `nodes`, else `0`.
template <typename NodeMap>
[[nodiscard]] inline size_t payload_byte_length_for(const NodeMap &nodes, uint32_t node_id) noexcept {
  const auto it = nodes.find(node_id); return it != nodes.end() ? it->second.bytes.size() : 0u;
}

/// Main-queue repaint timer. Calendar and progress plugins default to one tick per second.
class LiveNodeTicker final {
 public:
  explicit LiveNodeTicker(uint64_t period_ns = NSEC_PER_SEC, uint64_t leeway_ns = 50u * NSEC_PER_MSEC)
      : period_ns_(period_ns), leeway_ns_(leeway_ns) {}
  ~LiveNodeTicker() { alive_->store(false, std::memory_order_release); cancel(); }
  LiveNodeTicker(const LiveNodeTicker &) = delete;
  LiveNodeTicker &operator=(const LiveNodeTicker &) = delete;

  void set_invalidate(NvAppleInvalidateNode _Nullable cb) noexcept { if (cb != nil) invalidate_node_ = [cb copy]; }
  void set_live(uint32_t nid, bool live) { if (live) live_nodes_.insert(nid); else live_nodes_.erase(nid); }
  void erase(uint32_t nid) noexcept { live_nodes_.erase(nid); }
  void clear() noexcept { live_nodes_.clear(); cancel(); }
  template <typename NodeMap>
  void prune_against(const NodeMap &nodes, bool enabled) noexcept {
    std::erase_if(live_nodes_, [&](uint32_t nid) { return nodes.find(nid) == nodes.end(); });
    sync(enabled);
  }
  void sync(bool enabled) noexcept {
    if (!enabled || live_nodes_.empty() || invalidate_node_ == nil) { cancel(); return; }
    if (timer_ != nil) return;
    timer_ = dispatch_source_create(DISPATCH_SOURCE_TYPE_TIMER, 0, 0, dispatch_get_main_queue());
    if (timer_ == nil) return;
    dispatch_source_set_timer(timer_, dispatch_time(DISPATCH_TIME_NOW, static_cast<int64_t>(period_ns_)),
                              period_ns_, leeway_ns_);
    std::shared_ptr<std::atomic<bool>> alive = alive_; LiveNodeTicker *self = this;
    dispatch_source_set_event_handler(timer_, ^{ if (alive->load(std::memory_order_acquire)) self->on_tick(); });
    dispatch_resume(timer_);
  }

 private:
  void cancel() noexcept { if (timer_ != nil) { dispatch_source_cancel(timer_); timer_ = nil; } }
  void on_tick() noexcept {
    if (live_nodes_.empty() || invalidate_node_ == nil) { cancel(); return; }
    std::shared_ptr<std::atomic<bool>> alive = alive_;
    NvAppleInvalidateNode cb = invalidate_node_;
    // A redraw can remove a node or tear down its host. Hold the snapshot
    // through the callbacks and reuse its capacity on subsequent frames.
    const auto snap = snapshot_;
    snap->assign(live_nodes_.begin(), live_nodes_.end());
    for (const uint32_t nid : *snap) {
      if (!alive->load(std::memory_order_acquire)) return;
      if (live_nodes_.contains(nid)) cb(nid);
    }
  }

  const uint64_t period_ns_, leeway_ns_;
  std::shared_ptr<std::vector<uint32_t>> snapshot_ = std::make_shared<std::vector<uint32_t>>();
  std::unordered_set<uint32_t> live_nodes_;
  NvAppleInvalidateNode _Nullable invalidate_node_ = nil;
  dispatch_source_t _Nullable timer_ = nil;
  std::shared_ptr<std::atomic<bool>> alive_ = std::make_shared<std::atomic<bool>>(true);
};

}  // namespace nv::apple

#define NV_APPLE_DEFINE_LAZY_PLUGIN(FACTORY_FN, TABLE_KEY, LEAF_MEASURER_FN)              \
  namespace nv::apple {                                                                   \
  template <>                                                                             \
  struct LazyPluginTraits<&FACTORY_FN> {                                                  \
    static constexpr bool kHasDescriptor = true;                                          \
    static constexpr uint64_t kTableKey = (TABLE_KEY);                                    \
    static constexpr int32_t kPriority = 0;                                               \
    static constexpr NvRuntimeMeasureLeafFn _Nullable kLeafMeasurer = (LEAF_MEASURER_FN); \
    static std::shared_ptr<ComponentPlugin> create(void *_Nullable) { return FACTORY_FN(); } \
  };                                                                                      \
  }

#define NV_APPLE_DEFINE_LAZY_PLUGIN_WITH_ARG(FACTORY_FN, TABLE_KEY, LEAF_MEASURER_FN)     \
  namespace nv::apple {                                                                   \
  template <>                                                                             \
  struct LazyPluginTraits<&FACTORY_FN> {                                                  \
    static constexpr bool kHasDescriptor = true;                                          \
    static constexpr uint64_t kTableKey = (TABLE_KEY);                                    \
    static constexpr int32_t kPriority = 0;                                               \
    static constexpr NvRuntimeMeasureLeafFn _Nullable kLeafMeasurer = (LEAF_MEASURER_FN); \
  };                                                                                      \
  }
#endif
