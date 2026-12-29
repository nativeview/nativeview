#pragma once

// Apple top layer: the two root layers (content below, hoisted overlays above), the scrim view,
// and `TopLayerHost`, which mounts the open overlays of `nv::host::TopLayerPolicy` (the one
// policy every host shares). Light dismiss is decided on pointer DOWN by the host
// (`-[NvAppleComponentHost pressTopLayerAtPoint:hitView:]`), never by the scrim; Escape is never a
// host close ([INV:close-request-single-path]).

#import <nv/apple/support.h>

#include <nv/host/top_layer_policy.hpp>

#include <algorithm>
#include <cstddef>
#include <functional>
#include <limits>
#include <memory>
#include <optional>
#include <span>
#include <unordered_map>
#include <vector>

NS_ASSUME_NONNULL_BEGIN

/// Bottom layer hosting every non-overlay view. Inert (never disabled) while a modal is open:
/// non-targetable, scroll-locked, hidden from accessibility.
@interface NvAppleContentContainerView : NvPlatformView
@property (nonatomic, assign) BOOL nvInert;
@end

/// Top layer hosting scrims and hoisted overlays; passes hits through its empty space. Subviews
/// below `nvActiveSubviewStart` (the overlays under the topmost modal) are inert like the content.
@interface NvAppleOverlayContainerView : NvPlatformView
@property (nonatomic, assign) NSUInteger nvActiveSubviewStart;
/// Optional external superview (e.g. a presented UIKit zoom transition VC view) hosting this
/// overlay container so `TopLayerHost::ensure` keeps it hoisted without thrashing back to `root`.
@property (nonatomic, weak, nullable) NvPlatformView *nvExternalHost;
/// `view` is (inside) a subview at or above `nvActiveSubviewStart`.
- (BOOL)nvIsInActiveLayer:(NvPlatformView *)view;
/// Runs after the layer (with its root) joins a window: native popovers requested while the
/// root had no window present then.
@property (nonatomic, copy, nullable) void (^nvOnWindowAttach)(void);
@end

/// Full-surface backdrop behind an input-blocking (modal / `BACKDROP_SCRIM`) overlay: paints the
/// item's `backdrop_color` (only with `BACKDROP_SCRIM`, else clear) and absorbs pointer / scroll
/// input so nothing below is reachable.
@interface NvAppleOverlayScrimView : NvPlatformView
/// RGBA8888 `r | g<<8 | b<<16 | a<<24` (0: clear).
@property (nonatomic, assign) uint32_t nvScrimRgba;
@end

#if !TARGET_OS_OSX
/// Removes a host press recognizer from its view, first cancelling the contacts it still holds:
/// UIKit does not reset a `Possible` recognizer it detaches, and core would keep them down.
extern "C" void nv_apple_remove_top_layer_press(UIGestureRecognizer *recognizer);
#endif

NS_ASSUME_NONNULL_END

namespace nv::apple {

/// Stacks `views` bottom to top in `container` (adding the missing ones), touching UIKit / AppKit
/// only when the subviews `managed` selects are not already in that order, and repositioning only
/// views outside the longest already-ordered subsequence. On UIKit `UIScrollView` (or when
/// `force_below_unmanaged` is true), managed subviews are kept strictly below unmanaged subviews
/// (such as `_UIScrollViewScrollIndicator`) so promoted views never cover scroll indicators.
template <class Managed>
void stack_views(NvPlatformView *_Nonnull container, std::span<NvPlatformView *const> views, Managed &&managed,
                 bool force_below_unmanaged = false) {
#if !TARGET_OS_OSX
  const bool keep_below_unmanaged = force_below_unmanaged || [container isKindOfClass:[UIScrollView class]];
#else
  const bool keep_below_unmanaged = force_below_unmanaged;
#endif
  NSArray<NvPlatformView *> *subs = container.subviews;
  NvPlatformView *firstUnmanaged = nil;
  bool unmanagedBeforeManaged = false;
  size_t k = 0u;
  bool same = true;
  for (NvPlatformView *sv in subs) {
    if (!managed(sv)) {
      if (firstUnmanaged == nil) firstUnmanaged = sv;
      continue;
    }
    if (keep_below_unmanaged && firstUnmanaged != nil) unmanagedBeforeManaged = true;
    if (same) {
      if (k >= views.size() || views[k] != sv) same = false;
      else ++k;
    }
  }
  if (same && k == views.size() && !unmanagedBeforeManaged) return;
  if (views.empty()) return;

  // Map current managed subviews (strictly preceding `firstUnmanaged` when `keep_below_unmanaged`)
  // to their bottom-to-top rank in `container`.
  std::unordered_map<const void *, size_t> curPos;
  curPos.reserve(subs.count);
  size_t rank = 0u;
  bool pastUnmanaged = false;
  for (NvPlatformView *sv in subs) {
    if (!managed(sv)) {
      pastUnmanaged = true;
      continue;
    }
    if (keep_below_unmanaged && pastUnmanaged) continue;
    curPos.emplace((__bridge const void *)sv, rank++);
  }

  // Compute Longest Increasing Subsequence (LIS) of already-mounted views in `views`:
  // those views are already in strictly increasing relative order and need zero AppKit/UIKit moves.
  const size_t n = views.size();
  constexpr size_t kMissing = std::numeric_limits<size_t>::max();
  std::vector<size_t> tailsRank;
  std::vector<size_t> tailsIdx;
  std::vector<size_t> pred(n, kMissing);
  tailsRank.reserve(n);
  tailsIdx.reserve(n);
  for (size_t i = 0u; i < n; ++i) {
    const auto it = curPos.find((__bridge const void *)views[i]);
    if (it == curPos.end()) continue;
    const size_t r = it->second;
    const auto pos = std::lower_bound(tailsRank.begin(), tailsRank.end(), r);
    const size_t len = static_cast<size_t>(pos - tailsRank.begin());
    if (len > 0u) pred[i] = tailsIdx[len - 1u];
    if (pos == tailsRank.end()) {
      tailsRank.push_back(r);
      tailsIdx.push_back(i);
    } else {
      *pos = r;
      tailsIdx[len] = i;
    }
  }

  std::vector<uint8_t> inPlace(n, 0u);
  NvPlatformView *firstInPlace = nil;
  if (!tailsIdx.empty()) {
    for (size_t cur = tailsIdx.back(); cur != kMissing; cur = pred[cur]) {
      inPlace[cur] = 1u;
      firstInPlace = views[cur];
    }
  }

  NvPlatformView *previous = nil;
  for (size_t i = 0u; i < n; ++i) {
    NvPlatformView *v = views[i];
    if (!inPlace[i]) {
#if TARGET_OS_OSX
      if (previous != nil) {
        [container addSubview:v positioned:NSWindowAbove relativeTo:previous];
      } else if (firstInPlace != nil) {
        [container addSubview:v positioned:NSWindowBelow relativeTo:firstInPlace];
      } else if (keep_below_unmanaged && firstUnmanaged != nil) {
        [container addSubview:v positioned:NSWindowBelow relativeTo:firstUnmanaged];
      } else {
        [container addSubview:v positioned:NSWindowAbove relativeTo:nil];
      }
#else
      if (previous != nil) {
        [container insertSubview:v aboveSubview:previous];
      } else if (firstInPlace != nil) {
        [container insertSubview:v belowSubview:firstInPlace];
      } else if (keep_below_unmanaged && firstUnmanaged != nil) {
        [container insertSubview:v belowSubview:firstUnmanaged];
      } else {
        [container addSubview:v];
      }
#endif
    }
    previous = v;
  }
  for (NvPlatformView *v : views) sync_outline_layer_host(v.layer);
}

/// Keep separate paint and outline layers with a retained view while it is offscreen.
inline void detach_view(NvPlatformView *_Nonnull view) {
  [view removeFromSuperview];
  sync_outline_layer_host(view.layer);
}

class NativePopoverManager;

/// Lookup result for an active macOS `NSPopover` window.
struct NativePopoverHit {
  uint32_t node_id = 0u;
  NvPlatformView *_Nullable content_view = nil;
  float origin_x = 0.0f;
  float origin_y = 0.0f;
};

/// Host callbacks used by `TopLayerHost`'s native OS popover portals.
struct NativePopoverCallbacks {
  std::function<NvPlatformView *_Nullable(uint32_t anchor_node_id)> resolve_anchor;
  std::function<void(uint32_t overlay_node_id, uint32_t anchor_node_id)> on_os_light_dismiss;
#if !TARGET_OS_OSX
  std::function<UIGestureRecognizer *_Nullable(float origin_x, float origin_y)> make_press_recognizer;
  std::function<void(UIGestureRecognizer *_Nonnull recognizer, float origin_x, float origin_y)>
      update_press_recognizer_offset;
#endif
};

#if TARGET_OS_OSX
/// Maps `OverlayPlacement` (`0..=11`) to AppKit `NSRectEdge`, branching on `anchorIsFlipped`.
[[nodiscard]] NSRectEdge popover_edge_for_placement(uint8_t placement, BOOL anchorIsFlipped) noexcept;
#else
/// Maps `OverlayPlacement` (`0..=11`) to UIKit `UIPopoverArrowDirection`.
[[nodiscard]] UIPopoverArrowDirection popover_arrow_directions_for_placement(uint8_t placement) noexcept;
#endif

/// The two root layers and the mounted top layer of one host.
class TopLayerHost {
 public:
  NvAppleContentContainerView *_Nullable content = nil;
  NvAppleOverlayContainerView *_Nullable overlay = nil;

  TopLayerHost();
  ~TopLayerHost();
  TopLayerHost(TopLayerHost &&) noexcept;
  TopLayerHost &operator=(TopLayerHost &&) noexcept;
  TopLayerHost(const TopLayerHost &) = delete;
  TopLayerHost &operator=(const TopLayerHost &) = delete;

  /// Installs host callbacks for native OS popover portals (`NSPopover` / `UIPopoverPresentationController`).
  void set_native_popover_callbacks(NativePopoverCallbacks callbacks);
  /// Creates / re-frames both layers inside `root` (the overlay layer always on top).
  void ensure(NvPlatformView *_Nullable root);
  /// Mounts `policy.overlays()[i]` (back to front) with `views[i]` (nil: not realized): a scrim
  /// behind every input-blocking overlay, overlays under the topmost modal and all content inert.
  /// Native popover overlays (`NV_OVERLAY_LAYER_POPOVER` + `NV_OVERLAY_FLAG_NATIVE`) are excluded
  /// from `overlay` and hosted in platform-native OS popover portals.
  /// A closed overlay is only detached: its view stays alive in the tree (keep-alive).
  void set(const nv::host::TopLayerPolicy &policy, std::span<NvPlatformView *const> views);
  /// Detaches every overlay, scrim, and native popover portal and lifts inertness.
  void clear();

  void sync_popover_appearance();
  [[nodiscard]] bool has_native_popovers() const noexcept;
#if TARGET_OS_OSX
  [[nodiscard]] std::optional<NativePopoverHit> find_popover_for_window(NSWindow *_Nullable window) const noexcept;
  [[nodiscard]] bool contains_popover_window(NSWindow *_Nullable window) const noexcept;
  [[nodiscard]] bool is_view_in_popover(NSView *_Nullable view) const noexcept;
  [[nodiscard]] NSView *_Nullable focused_popover_view() const noexcept;
#endif
  [[nodiscard]] bool should_suppress_anchor_click(uint32_t anchor_node_id, uint64_t now_us);

 private:
  __weak NvPlatformView *_Nullable root_ = nil;
  std::vector<NvAppleOverlayScrimView *> scrims_;
  /// Scratch: the desired overlay-layer stack of the last `set`.
  std::vector<NvPlatformView *> stack_;
  /// Scratch: active native popover node IDs of the last `set`.
  std::vector<uint32_t> native_ids_;
  /// Shared only so the overlay layer's window-attach block can hold it weakly.
  std::shared_ptr<NativePopoverManager> native_popovers_;
};

}  // namespace nv::apple
