#import "NativePopover.h"

#include <nv/host/clock.hpp>

#include <algorithm>
#include <cmath>

@implementation NvApplePopoverContentView
#if TARGET_OS_OSX
- (BOOL)isFlipped { return YES; }
#endif
@end

namespace nv::apple {

#if TARGET_OS_OSX
NSRectEdge popover_edge_for_placement(uint8_t placement, BOOL anchorIsFlipped) noexcept {
  // OverlayPlacement: 0..=2 Top*, 3..=5 Bottom*, 6..=8 Left*, 9..=11 Right*.
  const uint8_t side = placement / 3u;
  switch (side) {
    case 0u:  // Top*
      return anchorIsFlipped ? NSRectEdgeMinY : NSRectEdgeMaxY;
    case 1u:  // Bottom*
      return anchorIsFlipped ? NSRectEdgeMaxY : NSRectEdgeMinY;
    case 2u:  // Left*
      return NSRectEdgeMinX;
    case 3u:  // Right*
      return NSRectEdgeMaxX;
    default:
      return anchorIsFlipped ? NSRectEdgeMaxY : NSRectEdgeMinY;
  }
}
#else
UIPopoverArrowDirection popover_arrow_directions_for_placement(uint8_t placement) noexcept {
  // OverlayPlacement: 0..=2 Top* (arrow points down), 3..=5 Bottom* (arrow points up),
  // 6..=8 Left* (arrow points right), 9..=11 Right* (arrow points left).
  const uint8_t side = placement / 3u;
  switch (side) {
    case 0u: return UIPopoverArrowDirectionDown;
    case 1u: return UIPopoverArrowDirectionUp;
    case 2u: return UIPopoverArrowDirectionRight;
    case 3u: return UIPopoverArrowDirectionLeft;
    default: return UIPopoverArrowDirectionAny;
  }
}
#endif

namespace {

#if !TARGET_OS_OSX
UIViewController *_Nullable find_presenting_view_controller(UIView *_Nullable view) {
  UIResponder *r = view;
  while (r != nil) {
    if ([r isKindOfClass:[UIViewController class]]) return (UIViewController *)r;
    r = r.nextResponder;
  }
  return nil;
}
#endif

void mount_overlay_view_in_content(NvPlatformView *contentView, NvPlatformView *view, CGSize size) {
  const CGRect bounds = CGRectMake(0.0, 0.0, size.width, size.height);
  if (!CGRectEqualToRect(contentView.frame, bounds)) contentView.frame = bounds;
  if (view.superview != contentView) {
    [view removeFromSuperview];
    [contentView addSubview:view];
  }
  if (nv::apple::set_view_frame(view, bounds)) {
    nv::apple::sync_clip_path_mask(view.layer, bounds.size);
    nv::apple::sync_box_paint(view.layer, bounds.size);
    nv::apple::sync_outline_layer_host(view.layer);
  }
}

}  // namespace

}  // namespace nv::apple

@implementation NvAppleNativePopoverPortal {
  __weak NvPlatformView *_hostedView;
  __weak NvPlatformView *_root;
  NvOverlayItem _item;
  BOOL _lightDismiss;
  BOOL _presented;
  /// The OS closed it (light dismiss): never re-presented before Rust closes or reopens it.
  BOOL _dismissedByOs;
}

- (instancetype)initWithNodeId:(uint32_t)nodeId {
  if ((self = [super init])) {
    _nodeId = nodeId;
    _contentView = [[NvApplePopoverContentView alloc] initWithFrame:CGRectZero];
#if TARGET_OS_OSX
    _contentView.wantsLayer = YES;
    _popover = [[NSPopover alloc] init];
    _popover.delegate = self;
    _popover.animates = YES;
    NSViewController *vc = [[NSViewController alloc] init];
    vc.view = _contentView;
    _popover.contentViewController = vc;
#else
    _viewController = [[UIViewController alloc] init];
    _viewController.view = _contentView;
    _viewController.modalPresentationStyle = UIModalPresentationPopover;
#endif
  }
  return self;
}

- (void)dealloc {
  [self closeFromRust];
}

#if TARGET_OS_OSX
- (nullable NSWindow *)popoverWindow {
  return _popover.shown ? _contentView.window : nil;
}
#endif

- (void)openOrUpdateWithOverlay:(const NvOverlayItem &)ov
                           view:(NvPlatformView *)view
                           root:(nullable NvPlatformView *)root
                     anchorView:(nullable NvPlatformView *)anchorView {
  _item = ov;
  _root = root;
  _anchorNodeId = ov.anchor_node_id;
  _viewportOrigin = CGPointMake(ov.x, ov.y);
  _lightDismiss = (ov.flags & NV_OVERLAY_FLAG_LIGHT_DISMISS) != 0u ? YES : NO;
  _hostedView = view;

  const CGFloat w = std::max<CGFloat>(1.0, std::isfinite(ov.width) ? static_cast<CGFloat>(ov.width) : 1.0);
  const CGFloat h = std::max<CGFloat>(1.0, std::isfinite(ov.height) ? static_cast<CGFloat>(ov.height) : 1.0);
  const CGSize contentSize = CGSizeMake(w, h);
  nv::apple::mount_overlay_view_in_content(_contentView, view, contentSize);

#if TARGET_OS_OSX
  _popover.behavior = _lightDismiss ? NSPopoverBehaviorTransient : NSPopoverBehaviorApplicationDefined;
  _popover.animates = YES;
  if (!CGSizeEqualToSize(_popover.contentSize, contentSize)) {
    _popover.contentSize = contentSize;
  }
  NSAppearance *appearance = root.window.appearance ?: root.effectiveAppearance;
  if (appearance != nil && _popover.appearance != appearance) {
    _popover.appearance = appearance;
  }
  if (!_popover.shown && !_dismissedByOs) {
    NSView *posView = (anchorView != nil && anchorView.window != nil) ? anchorView : root;
    // Without a visible window there is nothing to attach to: stays pending until the root joins
    // one (`NativePopoverManager::present_pending`).
    if (posView != nil && posView.window.visible) {
      const NSRect posRect =
          (posView == anchorView) ? anchorView.bounds : NSMakeRect(ov.x, ov.y, 1.0, 1.0);
      const NSRectEdge edge = nv::apple::popover_edge_for_placement(ov.placement, posView.isFlipped);
      _presented = YES;
      [_popover showRelativeToRect:posRect ofView:posView preferredEdge:edge];
    }
  }
#else
  view.accessibilityViewIsModal = NO;
  view.accessibilityElementsHidden = NO;
  view.userInteractionEnabled = YES;
  if (!CGSizeEqualToSize(_viewController.preferredContentSize, contentSize)) {
    _viewController.preferredContentSize = contentSize;
  }
  if (root != nil) {
    _viewController.overrideUserInterfaceStyle = root.traitCollection.userInterfaceStyle;
  }
  UIPopoverPresentationController *ppc = _viewController.popoverPresentationController;
  if (ppc != nil) {
    ppc.delegate = self;
    UIView *srcView = (anchorView != nil && anchorView.window != nil) ? anchorView : root;
    ppc.sourceView = srcView;
    ppc.sourceRect = (srcView == anchorView && anchorView != nil)
                         ? anchorView.bounds
                         : CGRectMake(ov.x, ov.y, 1.0, 1.0);
    ppc.permittedArrowDirections = nv::apple::popover_arrow_directions_for_placement(ov.placement);
  }
  if (!_presented && !_dismissedByOs && _viewController.presentingViewController == nil) {
    UIViewController *presenter = nv::apple::find_presenting_view_controller(root);
    // A presenter outside a window refuses to present: stays pending until the root joins one
    // (`NativePopoverManager::present_pending`).
    if (presenter != nil && presenter.viewIfLoaded.window != nil && presenter.presentedViewController == nil) {
      [presenter presentViewController:_viewController animated:YES completion:nil];
      // UIKit rejects a presentation while the presenter is still transitioning in.
      _presented = _viewController.presentingViewController != nil;
    }
  }
#endif
}

- (BOOL)isPendingPresentation {
  if (_hostedView == nil || _closingFromRust || _dismissedByOs) return NO;
#if TARGET_OS_OSX
  return !_popover.shown;
#else
  return !_presented;
#endif
}

/// The OS closed the popover. Only a light-dismiss popover closes on its own (transient
/// `NSPopover`, `presentationControllerShouldDismiss`): that is the OS's light dismiss, reported
/// once. Any other OS close leaves it open in Rust, so the next sync presents it again.
- (void)_osDidClose {
  _presented = NO;
  if (_closingFromRust || !_lightDismiss) return;
  _dismissedByOs = YES;
  void (^cb)(uint32_t, uint32_t) = _onOsLightDismiss;
  if (cb != nil) cb(_nodeId, _anchorNodeId);
}

- (void)closeFromRust {
  _closingFromRust = YES;
  _onOsLightDismiss = nil;
#if TARGET_OS_OSX
  _popover.delegate = nil;
  if (_popover.shown) {
    [_popover close];
  }
#else
  _viewController.popoverPresentationController.delegate = nil;
  if (_pressRecognizer != nil) {
    nv_apple_remove_top_layer_press(_pressRecognizer);
    _pressRecognizer = nil;
  }
  if (_viewController.presentingViewController != nil) {
    [_viewController dismissViewControllerAnimated:YES completion:nil];
  }
#endif
  _presented = NO;
  NvPlatformView *hosted = _hostedView;
  if (hosted != nil && hosted.superview == _contentView) {
    nv::apple::detach_view(hosted);
  }
  _hostedView = nil;
}

#if TARGET_OS_OSX
- (void)popoverWillClose:(NSNotification *)notification {
  (void)notification;
  if (!_closingFromRust) _osCloseBeganUs = nv::host::steady_now_us();
}

- (void)popoverDidClose:(NSNotification *)notification {
  (void)notification;
  [self _osDidClose];
}
#else
- (UIModalPresentationStyle)adaptivePresentationStyleForPresentationController:(UIPresentationController *)controller {
  (void)controller;
  return UIModalPresentationNone;
}

- (BOOL)presentationControllerShouldDismiss:(UIPresentationController *)presentationController {
  (void)presentationController;
  return _lightDismiss;
}

- (void)presentationControllerDidDismiss:(UIPresentationController *)presentationController {
  (void)presentationController;
  [self _osDidClose];
}
#endif

@end

namespace nv::apple {

void NativePopoverManager::open_or_update(const NvOverlayItem &ov,
                                          NvPlatformView *view,
                                          NvPlatformView *root) {
  NvAppleNativePopoverPortal *portal = nil;
  for (Entry &e : portals_) {
    if (e.node_id == ov.node_id) {
      portal = e.portal;
      break;
    }
  }
  if (portal == nil) {
    portal = [[NvAppleNativePopoverPortal alloc] initWithNodeId:ov.node_id];
    __weak NvAppleNativePopoverPortal *weakPortal = portal;
    portal.onOsLightDismiss = ^(uint32_t nodeId, uint32_t anchorNodeId) {
      if (anchorNodeId != 0u) {
        // The click to ignore is the one that dismissed the popover, not one after the fade.
        uint64_t began = 0u;
#if TARGET_OS_OSX
        began = weakPortal.osCloseBeganUs;
#else
        (void)weakPortal;
#endif
        record_os_dismiss(anchorNodeId, began != 0u ? began : nv::host::steady_now_us());
      }
      if (callbacks_.on_os_light_dismiss) {
        callbacks_.on_os_light_dismiss(nodeId, anchorNodeId);
      }
    };
#if !TARGET_OS_OSX
    if (callbacks_.make_press_recognizer) {
      UIGestureRecognizer *rec = callbacks_.make_press_recognizer(ov.x, ov.y);
      if (rec != nil) {
        [portal.contentView addGestureRecognizer:rec];
        portal.pressRecognizer = rec;
      }
    }
#endif
    portals_.push_back(Entry{ov.node_id, portal});
  } else {
#if !TARGET_OS_OSX
    if (callbacks_.update_press_recognizer_offset && portal.pressRecognizer != nil) {
      callbacks_.update_press_recognizer_offset(portal.pressRecognizer, ov.x, ov.y);
    }
#endif
  }

  NvPlatformView *anchorView =
      (ov.anchor_node_id != 0u && callbacks_.resolve_anchor) ? callbacks_.resolve_anchor(ov.anchor_node_id) : nil;
  [portal openOrUpdateWithOverlay:ov view:view root:root anchorView:anchorView];
}

bool NativePopoverManager::present_pending() {
  bool waiting = false;
  for (Entry &e : portals_) {
    NvAppleNativePopoverPortal *portal = e.portal;
    NvPlatformView *view = portal.hostedView;
    NvPlatformView *root = portal.root;
    if (!portal.isPendingPresentation || view == nil || root.window == nil) continue;
    const NvOverlayItem ov = portal.item;
    NvPlatformView *anchorView =
        (ov.anchor_node_id != 0u && callbacks_.resolve_anchor) ? callbacks_.resolve_anchor(ov.anchor_node_id) : nil;
    [portal openOrUpdateWithOverlay:ov view:view root:root anchorView:anchorView];
    waiting = waiting || portal.isPendingPresentation;
  }
  return waiting;
}

void NativePopoverManager::prune(std::span<const uint32_t> active_ids) {
  for (size_t i = portals_.size(); i-- > 0u;) {
    const uint32_t id = portals_[i].node_id;
    const bool still_active =
        std::find(active_ids.begin(), active_ids.end(), id) != active_ids.end();
    if (!still_active) {
      [portals_[i].portal closeFromRust];
      portals_.erase(portals_.begin() + static_cast<std::ptrdiff_t>(i));
    }
  }
}

void NativePopoverManager::clear() {
  for (Entry &e : portals_) {
    [e.portal closeFromRust];
  }
  portals_.clear();
  recent_os_dismiss_us_.clear();
}

#if TARGET_OS_OSX
std::optional<NativePopoverHit> NativePopoverManager::find_for_window(NSWindow *window) const noexcept {
  if (window == nil) return std::nullopt;
  for (const Entry &e : portals_) {
    if ([e.portal popoverWindow] == window) {
      const CGPoint o = e.portal.viewportOrigin;
      return NativePopoverHit{e.node_id, e.portal.contentView, static_cast<float>(o.x), static_cast<float>(o.y)};
    }
  }
  return std::nullopt;
}

bool NativePopoverManager::contains_window(NSWindow *window) const noexcept {
  return find_for_window(window).has_value();
}

bool NativePopoverManager::is_view_inside(NSView *view) const noexcept {
  if (view == nil) return false;
  for (const Entry &e : portals_) {
    if ([view isDescendantOf:e.portal.contentView]) return true;
  }
  return false;
}

NSView *NativePopoverManager::focused_view() const noexcept {
  for (const Entry &e : portals_) {
    NSWindow *w = [e.portal popoverWindow];
    if (w == nil || !w.isKeyWindow) continue;
    NSResponder *fr = w.firstResponder;
    if ([fr isKindOfClass:[NSText class]] && [((NSText *)fr).delegate isKindOfClass:[NSView class]]) {
      fr = (NSView *)((NSText *)fr).delegate;
    }
    if ([fr isKindOfClass:[NSView class]]) return (NSView *)fr;
  }
  return nil;
}
#endif

void NativePopoverManager::record_os_dismiss(uint32_t anchor_node_id, uint64_t now_us) {
  if (anchor_node_id == 0u) return;
  recent_os_dismiss_us_[anchor_node_id] = now_us;
}

bool NativePopoverManager::should_suppress_anchor_click(uint32_t anchor_node_id, uint64_t now_us) {
  if (anchor_node_id == 0u) return false;
  const auto it = recent_os_dismiss_us_.find(anchor_node_id);
  if (it == recent_os_dismiss_us_.end()) return false;
  const bool suppress = now_us >= it->second && (now_us - it->second) < kAnchorBounceSuppressUs;
  recent_os_dismiss_us_.erase(it);
  return suppress;
}

}  // namespace nv::apple
