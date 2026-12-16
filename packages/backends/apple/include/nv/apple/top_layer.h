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
#include <limits>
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
/// `view` is (inside) a subview at or above `nvActiveSubviewStart`.
- (BOOL)nvIsInActiveLayer:(NvPlatformView *)view;
@end

/// Full-surface backdrop behind an input-blocking (modal / `BACKDROP_SCRIM`) overlay: paints the
/// item's `backdrop_color` (only with `BACKDROP_SCRIM`, else clear) and absorbs pointer / scroll
/// input so nothing below is reachable.
@interface NvAppleOverlayScrimView : NvPlatformView
/// RGBA8888 `r | g<<8 | b<<16 | a<<24` (0: clear).
@property (nonatomic, assign) uint32_t nvScrimRgba;
@end

NS_ASSUME_NONNULL_END

namespace nv::apple {

/// Stacks `views` bottom to top in `container` (adding the missing ones), touching UIKit / AppKit
/// only when the subviews `managed` selects are not already in that order, and repositioning only
/// views outside the longest already-ordered subsequence.
template <class Managed>
void stack_views(NvPlatformView *_Nonnull container, std::span<NvPlatformView *const> views, Managed &&managed) {
  NSArray<NvPlatformView *> *subs = container.subviews;
  size_t k = 0u;
  bool same = true;
  for (NvPlatformView *sv in subs) {
    if (!managed(sv)) continue;
    if (k >= views.size() || views[k] != sv) {
      same = false;
      break;
    }
    ++k;
  }
  if (same && k == views.size()) return;
  if (views.empty()) return;

  // Map current managed subviews to their bottom-to-top rank in `container`.
  std::unordered_map<const void *, size_t> curPos;
  curPos.reserve(subs.count);
  size_t rank = 0u;
  for (NvPlatformView *sv in subs) {
    if (managed(sv)) curPos.emplace((__bridge const void *)sv, rank++);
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
      } else {
        [container addSubview:v positioned:NSWindowAbove relativeTo:nil];
      }
#else
      if (previous != nil) {
        [container insertSubview:v aboveSubview:previous];
      } else if (firstInPlace != nil) {
        [container insertSubview:v belowSubview:firstInPlace];
      } else {
        [container insertSubview:v atIndex:0];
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

/// The two root layers and the mounted top layer of one host.
class TopLayerHost {
 public:
  NvAppleContentContainerView *_Nullable content = nil;
  NvAppleOverlayContainerView *_Nullable overlay = nil;

  /// Creates / re-frames both layers inside `root` (the overlay layer always on top).
  void ensure(NvPlatformView *_Nullable root);
  /// Mounts `policy.overlays()[i]` (back to front) with `views[i]` (nil: not realized): a scrim
  /// behind every input-blocking overlay, overlays under the topmost modal and all content inert.
  /// A closed overlay is only detached: its view stays alive in the tree (keep-alive).
  void set(const nv::host::TopLayerPolicy &policy, std::span<NvPlatformView *const> views);
  /// Detaches every overlay and scrim and lifts inertness.
  void clear();

 private:
  std::vector<NvAppleOverlayScrimView *> scrims_;
  /// Scratch: the desired overlay-layer stack of the last `set`.
  std::vector<NvPlatformView *> stack_;
};

}  // namespace nv::apple
