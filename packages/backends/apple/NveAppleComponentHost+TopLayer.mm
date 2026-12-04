#import "NveAppleComponentHostInternal.h"
#import "NveAppleTopLayer.h"

#include <nve/host/bound_table.hpp>
#include <nve/host/owned_events.hpp>
#include <nve/host/top_layer_scene.hpp>

#if !TARGET_OS_OSX
#import <UIKit/UIGestureRecognizerSubclass.h>
#endif

// Top-layer input of one host, on the shared `nve::host::TopLayerPolicy`:
// - press: primary pointer DOWN (AppKit local event monitor, UIKit recognizer that never
//   recognizes) through `top_layer_press`; a modal swallows it, a non-modal light dismiss lets it
//   through. The scrim view only paints and absorbs.
// - close request: `Escape` / `GoBack` are forwarded as a `KeyDown` like any key; the runtime sends
//   `close` ([INV:close-request-single-path]).
// - focus: Tab cycles inside the topmost modal and the overlays above it; focus moves into an
//   opened modal and back to its opener when it closes (`OverlayFocusRestore`).

namespace {

/// Visits `view` and its descendants in key order (document order), stopping when `f` returns true.
template <class F>
bool visit_key_views(NvePlatformView *view, F &&f) {
#if TARGET_OS_OSX
  if (!view.hidden && view.canBecomeKeyView && f(view)) return true;
#else
  if (!view.hidden && view.canBecomeFirstResponder && f(view)) return true;
#endif
  for (NvePlatformView *child in view.subviews) {
    if (visit_key_views(child, f)) return true;
  }
  return false;
}

#if TARGET_OS_OSX
NvePlatformView *first_key_view(NvePlatformView *view) {
  NvePlatformView *found = nil;
  visit_key_views(view, [&](NvePlatformView *v) {
    found = v;
    return true;
  });
  return found;
}
#endif

}  // namespace

#if !TARGET_OS_OSX
/// Evaluates the top-layer press on touch DOWN, then fails so the touched view and every other
/// recognizer proceed untouched.
@interface NveAppleTopLayerPressRecognizer : UIGestureRecognizer
@property (nonatomic, weak) NveAppleComponentHost *nveHost;
@end

@implementation NveAppleTopLayerPressRecognizer
- (void)touchesBegan:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
  [super touchesBegan:touches withEvent:event];
  UITouch *touch = touches.anyObject;
  if (touch != nil && self.view != nil && touches.count == event.allTouches.count) {  // first finger only
    [self.nveHost pressTopLayerAtPoint:[touch locationInView:self.view] hitView:touch.view];
  }
  self.state = UIGestureRecognizerStateFailed;
}
@end
#endif

@implementation NveAppleComponentHost (TopLayer)

- (BOOL)hasOpenModalOverlay { return [_reconciler topLayer].topmost_modal() != 0u ? YES : NO; }
- (uint32_t)closeRequestTargetNodeId { return [_reconciler topLayer].close_target(); }
- (nullable NvePlatformView *)contentContainerView { return _reconciler.contentContainerView; }
- (nullable NvePlatformView *)overlayContainerView { return _reconciler.overlayContainerView; }

- (uint32_t)_nodeIdAtOrAbove:(nullable NvePlatformView *)view {
  for (NvePlatformView *v = view; v != nil; v = v.superview) {
    if (const uint32_t node = [_reconciler nodeIdForNativeView:v]; node != 0u) return node;
  }
  return 0u;
}

#if TARGET_OS_OSX
/// The focused view: a text field edits through the window's field editor, whose delegate is it.
- (nullable NSView *)_focusedView {
  NSResponder *fr = [_adapter nveHostRootView].window.firstResponder;
  if ([fr isKindOfClass:[NSText class]] && [((NSText *)fr).delegate isKindOfClass:[NSView class]]) {
    fr = (NSView *)((NSText *)fr).delegate;
  }
  return [fr isKindOfClass:[NSView class]] ? (NSView *)fr : nil;
}
#endif

- (uint32_t)_focusedNodeId {
#if TARGET_OS_OSX
  return [self _nodeIdAtOrAbove:[self _focusedView]];
#else
  if (const uint32_t pluginFocused = [_reconciler focusedPluginNodeId]; pluginFocused != 0u) {
    return pluginFocused;
  }
  return _trackedFocusedNodeId;
#endif
}

- (void)_focusView:(nullable NvePlatformView *)view {
  if (view != nil) {
    const uint32_t nodeId = [_reconciler nodeIdForNativeView:view];
    if (nodeId != 0u && [_reconciler focusNodeId:nodeId]) {
#if !TARGET_OS_OSX
      UIAccessibilityPostNotification(UIAccessibilityScreenChangedNotification, view);
#endif
      return;
    }
  } else if (const uint32_t cur = [self _focusedNodeId]; cur != 0u) {
    (void)[_reconciler blurNodeId:cur];
  }
#if TARGET_OS_OSX
  NSWindow *window = [_adapter nveHostRootView].window;
  if (window != nil) [window makeFirstResponder:view];  // nil: the window itself, off inert content
#else
  if (view != nil) {
    [view becomeFirstResponder];
    UIAccessibilityPostNotification(UIAccessibilityScreenChangedNotification, view);
  } else {
    [[_adapter nveHostRootView] endEditing:YES];
  }
#endif
}

/// `host::settle_overlay_focus`'s trap: focus moves into the topmost modal `modal`. Only when it
/// changed or a node holds focus: VoiceOver focus is not observable, so iOS announces the modal
/// once, and AppKit leaves a window-level first responder alone.
- (void)_trapFocusInModal:(uint32_t)modal changed:(BOOL)changed {
  NvePlatformView *modalView = [_reconciler nativeViewForNodeId:modal];
  if (modalView == nil || (!changed && [self _focusedNodeId] == 0u)) return;
#if TARGET_OS_OSX
  [self _focusView:first_key_view(modalView)];
#else
  UIAccessibilityPostNotification(UIAccessibilityScreenChangedNotification, modalView);
#endif
}

- (void)_settleOverlayFocusFrom:(uint32_t)focusedBefore {
  if (_settlingFocus) return;
  _settlingFocus = YES;
  _modalFocus.update([_reconciler topLayer], focusedBefore);
  const uint32_t modal = [_reconciler topLayer].topmost_modal();
  const BOOL changed = modal != _focusModal ? YES : NO;
  _focusModal = modal;
  // Focus callbacks run synchronously and may re-render (`_settlingFocus` stops a nested settle).
  nve::host::settle_overlay_focus(
      _session, _modalFocus, [self] { return [self _focusedNodeId]; },
      [self](uint32_t node) {
        [self _focusView:node != 0u ? [self->_reconciler nativeViewForNodeId:node] : nil];
        return true;
      },
      [self, modal, changed] {
        [self _trapFocusInModal:modal changed:changed];
        return true;
      });
  _settlingFocus = NO;
}

- (BOOL)forwardCloseKey:(NSString *)key down:(BOOL)down repeat:(BOOL)repeat {
  const char *utf8 = key.UTF8String;
  if (utf8 == nullptr || !nve::host::is_close_request_key(utf8)) return NO;
  const std::string_view k{utf8};
  bool consumed = false;
  if (down) {
    consumed = _closeKeyPress.down(k, repeat, [_reconciler topLayer].close_target());
  } else {
    // AppKit's field editor turns Escape into `cancelOperation:` (a whole DOWN + UP) before the
    // real `keyUp:` arrives: that UP has no recorded DOWN and is dropped.
    const nve::host::CloseKeyPress::Up up = _closeKeyPress.up(k);
    if (!up.forward) return NO;
    consumed = up.consumed;
  }
  const uint32_t focused = [self _focusedNodeId];
  const uint32_t target = focused != 0u ? focused : nve::host::kRootIndex;
  _keyEvents.clear();  // reused: no per-key allocation
  if (_keyEvents.push_key(_surfaceId, target, nve::host::EventFactory::now_us(),
                          down ? NVE_INTERACTION_EVENT_KEY_DOWN : NVE_INTERACTION_EVENT_KEY_UP, k, {},
                          repeat ? NVE_EVENT_FLAG_MOD_REPEAT : 0u)) {
    [self _dispatchBatch:_keyEvents.batch()];
  }
  return consumed ? YES : NO;
}

- (BOOL)forwardCloseKeyPress:(NSString *)key {
  const BOOL consumed = [self forwardCloseKey:key down:YES repeat:NO];
  [self forwardCloseKey:key down:NO repeat:NO];
  return consumed;
}

- (BOOL)pressTopLayerAtPoint:(CGPoint)point hitView:(nullable NvePlatformView *)hitView {
  if (_reconciling || [_reconciler topLayer].empty()) return NO;
  const nve::host::PressResult r =
      nve::host::top_layer_press(_session, static_cast<float>(point.x), static_cast<float>(point.y),
                                 [self _nodeIdAtOrAbove:hitView], _pressCloses, _surfaceId, nve::host::EventFactory::now_us());
  if (!_pressCloses.empty()) [self _dispatchBatch:_pressCloses.batch()];  // every light-dismissed overlay, one batch
  return r.modal_barrier ? YES : NO;
}

#if TARGET_OS_OSX
- (BOOL)_pressTopLayerForEvent:(NSEvent *)event {
  NSView *root = [_adapter nveHostRootView];
  NveAppleOverlayContainerView *overlay = _reconciler.overlayContainerView;
  if (overlay == nil || event.window == nil || event.window != root.window) return NO;
  const NSPoint p = [overlay convertPoint:event.locationInWindow fromView:nil];  // flipped: viewport space
  if (!NSPointInRect(p, overlay.bounds)) return NO;
  NSView *hit = root.superview != nil ? [root hitTest:[root.superview convertPoint:event.locationInWindow fromView:nil]] : nil;
  return [self pressTopLayerAtPoint:p hitView:hit];
}

/// Tab / Shift-Tab while a modal is open: the next / previous key view inside the active layer,
/// wrapping; never a view under the modal.
- (BOOL)_trapTabForEvent:(NSEvent *)event {
  constexpr unsigned short kTabKeyCode = 48u;  // kVK_Tab
  NSView *root = [_adapter nveHostRootView];
  NveAppleOverlayContainerView *overlay = _reconciler.overlayContainerView;
  if (event.keyCode != kTabKeyCode || overlay == nil || event.window != root.window ||
      [_reconciler topLayer].topmost_modal() == 0u) {
    return NO;
  }
  NSView *start = [self _focusedView];
  NSView *first = nil, *last = nil, *before = nil, *after = nil;
  bool seen = false;
  NSArray<NSView *> *layers = overlay.subviews;
  for (NSUInteger i = overlay.nveActiveSubviewStart; i < layers.count; ++i) {
    visit_key_views(layers[i], [&](NSView *v) {
      if (v == start) {
        seen = true;
        before = last;
      } else if (seen && after == nil) {
        after = v;
      }
      if (first == nil) first = v;
      last = v;
      return false;
    });
  }
  const bool back = (event.modifierFlags & NSEventModifierFlagShift) != 0u;
  NSView *target = back ? (seen && before != nil ? before : last) : (seen && after != nil ? after : first);
  if (target != nil && target != start) [self _focusView:target];
  return YES;
}
#endif

- (void)_installTopLayerInput {
  __weak NveAppleComponentHost *weakSelf = self;
#if TARGET_OS_OSX
  _topLayerPressMonitor = [NSEvent addLocalMonitorForEventsMatchingMask:NSEventMaskLeftMouseDown
                                                                handler:^NSEvent *(NSEvent *event) {
                                                                  NveAppleComponentHost *host = weakSelf;
                                                                  return host != nil && [host _pressTopLayerForEvent:event] ? nil : event;
                                                                }];
  _topLayerTabMonitor = [NSEvent addLocalMonitorForEventsMatchingMask:NSEventMaskKeyDown
                                                              handler:^NSEvent *(NSEvent *event) {
                                                                NveAppleComponentHost *host = weakSelf;
                                                                return host != nil && [host _trapTabForEvent:event] ? nil : event;
                                                              }];
#else
  NveAppleTopLayerPressRecognizer *recognizer = [[NveAppleTopLayerPressRecognizer alloc] initWithTarget:nil action:nil];
  recognizer.nveHost = self;
  recognizer.cancelsTouchesInView = NO;
  recognizer.delaysTouchesBegan = NO;
  recognizer.delaysTouchesEnded = NO;
  [[_adapter nveHostRootView] addGestureRecognizer:recognizer];
  _topLayerPressRecognizer = recognizer;
  (void)weakSelf;
#endif
}

- (void)_removeTopLayerInput {
#if TARGET_OS_OSX
  if (_topLayerPressMonitor != nil) [NSEvent removeMonitor:_topLayerPressMonitor];
  if (_topLayerTabMonitor != nil) [NSEvent removeMonitor:_topLayerTabMonitor];
  _topLayerPressMonitor = nil;
  _topLayerTabMonitor = nil;
#else
  [_topLayerPressRecognizer.view removeGestureRecognizer:_topLayerPressRecognizer];
  _topLayerPressRecognizer = nil;
#endif
  _modalFocus.clear();
  _focusModal = 0u;
}

@end
