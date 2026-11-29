#pragma once

// Apple top layer: the two root layers (content below, hoisted overlays above), the scrim view,
// and `TopLayerHost`, which mounts the open overlays of `nve::host::TopLayerPolicy` (the one
// policy every host shares). Light dismiss is decided on pointer DOWN by the host
// (`-[NveAppleComponentHost pressTopLayerAtPoint:hitView:]`), never by the scrim; Escape is never a
// host close ([INV:close-request-single-path]).

#import "NveAppleSupport.h"

#include <nve/host/top_layer_policy.hpp>

#include <cstddef>
#include <span>
#include <vector>

NS_ASSUME_NONNULL_BEGIN

/// Bottom layer hosting every non-overlay view. Inert (never disabled) while a modal is open:
/// non-targetable, scroll-locked, hidden from accessibility.
@interface NveAppleContentContainerView : NvePlatformView
@property (nonatomic, assign) BOOL nveInert;
@end

/// Top layer hosting scrims and hoisted overlays; passes hits through its empty space. Subviews
/// below `nveActiveSubviewStart` (the overlays under the topmost modal) are inert like the content.
@interface NveAppleOverlayContainerView : NvePlatformView
@property (nonatomic, assign) NSUInteger nveActiveSubviewStart;
/// `view` is (inside) a subview at or above `nveActiveSubviewStart`.
- (BOOL)nveIsInActiveLayer:(NvePlatformView *)view;
@end

/// Full-surface backdrop behind an input-blocking (modal / `BACKDROP_SCRIM`) overlay: paints the
/// item's `backdrop_color` (only with `BACKDROP_SCRIM`, else clear) and absorbs pointer / scroll
/// input so nothing below is reachable.
@interface NveAppleOverlayScrimView : NvePlatformView
/// RGBA8888 `r | g<<8 | b<<16 | a<<24` (0: clear).
@property (nonatomic, assign) uint32_t nveScrimRgba;
@end

NS_ASSUME_NONNULL_END

namespace nve::apple {

/// Stacks `views` bottom to top in `container` (adding the missing ones), touching UIKit / AppKit
/// only when the subviews `managed` selects are not already in that order.
template <class Managed>
void stack_views(NvePlatformView *_Nonnull container, std::span<NvePlatformView *const> views, Managed &&managed) {
  size_t k = 0u;
  bool same = true;
  for (NvePlatformView *sv in container.subviews) {
    if (!managed(sv)) continue;
    if (k >= views.size() || views[k] != sv) {
      same = false;
      break;
    }
    ++k;
  }
  if (same && k == views.size()) return;
  NvePlatformView *previous = nil;
  for (NvePlatformView *v : views) {
#if TARGET_OS_OSX
    [container addSubview:v positioned:NSWindowAbove relativeTo:previous];
#else
    if (previous == nil) {
      [container insertSubview:v atIndex:0];
    } else {
      [container insertSubview:v aboveSubview:previous];
    }
#endif
    previous = v;
  }
}

/// The two root layers and the mounted top layer of one host.
class TopLayerHost {
 public:
  NveAppleContentContainerView *_Nullable content = nil;
  NveAppleOverlayContainerView *_Nullable overlay = nil;

  /// Creates / re-frames both layers inside `root` (the overlay layer always on top).
  void ensure(NvePlatformView *_Nullable root);
  /// Mounts `policy.overlays()[i]` (back to front) with `views[i]` (nil: not realized): a scrim
  /// behind every input-blocking overlay, overlays under the topmost modal and all content inert.
  /// A closed overlay is only detached: its view stays alive in the tree (keep-alive).
  void set(const nve::host::TopLayerPolicy &policy, std::span<NvePlatformView *const> views);
  /// Detaches every overlay and scrim and lifts inertness.
  void clear();

 private:
  std::vector<NveAppleOverlayScrimView *> scrims_;
  /// Scratch: the desired overlay-layer stack of the last `set`.
  std::vector<NvePlatformView *> stack_;
};

}  // namespace nve::apple
