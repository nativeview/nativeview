#import "ComponentHostInternal.h"
#import <nv/apple/component_view_base.h>
#import <nv/apple/top_layer.h>

#include <nv/generated/nv_tables.generated.h>
#include <nv/host/bound_table.hpp>
#include <nv/host/owned_events.hpp>
#include <nv/host/top_layer_scene.hpp>

#if !TARGET_OS_OSX
#import <UIKit/UIGestureRecognizerSubclass.h>
#endif

// Top-layer input of one host, on the shared `nv::host::TopLayerPolicy`:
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
bool visit_key_views(NvPlatformView *view, F &&f) {
#if TARGET_OS_OSX
  if (!view.hidden && view.canBecomeKeyView && f(view)) return true;
#else
  if (!view.hidden && view.canBecomeFirstResponder && f(view)) return true;
#endif
  for (NvPlatformView *child in view.subviews) {
    if (visit_key_views(child, f)) return true;
  }
  return false;
}

NvPlatformView *first_key_view(NvPlatformView *view) {
  NvPlatformView *found = nil;
  visit_key_views(view, [&](NvPlatformView *v) {
    found = v;
    return true;
  });
  return found;
}

#if !TARGET_OS_OSX
/// Nearest focusable ancestor-or-self of `hit` (or `current` if `keep_focus_on_press` hits first),
/// mirroring `nativeview_engine::press_focus_target`.
uint32_t press_focus_target(const nv::host::SceneReader &scene, uint32_t hit, uint32_t current) noexcept {
  const auto inter = scene.find_table(nv::host::Key64{NV_TABLE_INTERACTION_KEY});
  uint32_t cur = hit;
  for (uint32_t depth = 0u; cur != 0u && depth < scene.node_capacity(); ++depth) {
    const uint32_t idx = nv::host::node_index(cur);
    const NvNodeRow *row = scene.is_live(idx) ? scene.row(idx) : nullptr;
    if (row == nullptr || row->generation != nv::host::node_generation(cur)) return 0u;
    if (scene.facts().focusable_at(idx) != 0u) return cur;
    if (inter) {
      if (const auto r = inter->row_of_node(idx);
          r && inter->bits(*r, NV_TABLE_INTERACTION_KEEP_FOCUS_ON_PRESS).value_or(0u) != 0u) {
        return current;
      }
    }
    if (idx == nv::host::kRootIndex || row->parent == cur) return 0u;
    cur = row->parent;
  }
  return 0u;
}
#endif

}  // namespace

#if !TARGET_OS_OSX
/// Evaluates the top-layer press on touch DOWN, then fails so the touched view and every other
/// recognizer proceed untouched.
@interface NvAppleTopLayerPressRecognizer : UIGestureRecognizer
@property (nonatomic, weak) NvAppleComponentHost *nvHost;
@end

@implementation NvAppleTopLayerPressRecognizer
- (void)touchesBegan:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
  [super touchesBegan:touches withEvent:event];
  UITouch *touch = touches.anyObject;
  if (touch != nil && self.view != nil && touches.count == event.allTouches.count) {  // first finger only
    [self.nvHost pressTopLayerAtPoint:[touch locationInView:self.view] hitView:touch.view];
  }
  self.state = UIGestureRecognizerStateFailed;
}
@end
#endif

@implementation NvAppleComponentHost (TopLayer)

- (BOOL)hasOpenModalOverlay { return [_reconciler topLayer].topmost_modal() != 0u ? YES : NO; }
- (uint32_t)closeRequestTargetNodeId { return [_reconciler topLayer].close_target(); }
- (nullable NvPlatformView *)contentContainerView { return _reconciler.contentContainerView; }
- (nullable NvPlatformView *)overlayContainerView { return _reconciler.overlayContainerView; }

- (uint32_t)_nodeIdAtOrAbove:(nullable NvPlatformView *)view {
  for (NvPlatformView *v = view; v != nil; v = v.superview) {
    if (const uint32_t node = [_reconciler nodeIdForNativeView:v]; node != 0u) return node;
  }
  return 0u;
}

#if TARGET_OS_OSX
/// The focused view: a text field edits through the window's field editor, whose delegate is it.
- (nullable NSView *)_focusedView {
  NSResponder *fr = [_adapter nvHostRootView].window.firstResponder;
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

#if !TARGET_OS_OSX
- (void)_setTrackedFocusNodeId:(uint32_t)nodeId {
  const uint32_t prev = _trackedFocusedNodeId;
  if (nodeId == prev) return;
  _trackedFocusedNodeId = nodeId;
  _keyEvents.clear();
  const uint64_t ts = nv::host::EventFactory::now_us();
  if (prev != 0u) (void)_keyEvents.push_blur(_surfaceId, prev, ts);
  if (nodeId != 0u) (void)_keyEvents.push_focus(_surfaceId, nodeId, ts);
  if (!_keyEvents.empty()) [self _dispatchBatch:_keyEvents.batch()];
}
#endif

- (BOOL)_focusView:(nullable NvPlatformView *)view {
  if (view != nil) {
    const uint32_t nodeId = [_reconciler nodeIdForNativeView:view];
    if (nodeId != 0u && [_reconciler focusNodeId:nodeId]) {
#if !TARGET_OS_OSX
      const uint32_t prev = _trackedFocusedNodeId;
      _trackedFocusedNodeId = nodeId;
      if (prev != 0u && prev != nodeId) {
        _keyEvents.clear();
        if (_keyEvents.push_blur(_surfaceId, prev, nv::host::EventFactory::now_us())) {
          [self _dispatchBatch:_keyEvents.batch()];
        }
      }
      UIAccessibilityPostNotification(UIAccessibilityScreenChangedNotification, view);
#endif
      return YES;
    }
  } else if (const uint32_t cur = [self _focusedNodeId]; cur != 0u) {
    (void)[_reconciler blurNodeId:cur];
  }
#if TARGET_OS_OSX
  NSWindow *window = [_adapter nvHostRootView].window;
  return window != nil && [window makeFirstResponder:view];  // nil: the window itself, off inert content
#else
  if (view != nil) {
    const uint32_t nodeId = [_reconciler nodeIdForNativeView:view];
    if (!view.canBecomeFirstResponder && !view.canBecomeFocused) return NO;
    if ([_reconciler focusedPluginNodeId] != 0u) [[_adapter nvHostRootView] endEditing:YES];
    (void)[view becomeFirstResponder];
    if (nodeId != 0u) [self _setTrackedFocusNodeId:nodeId];
    UIAccessibilityPostNotification(UIAccessibilityScreenChangedNotification, view);
    return YES;
  }
  [[_adapter nvHostRootView] endEditing:YES];
  [self _setTrackedFocusNodeId:0u];
  return YES;
#endif
}

/// `host::settle_overlay_focus`'s trap: focus moves into the topmost modal `modal`. Only when it
/// changed or a node holds focus: leaves an unfocused window alone once settled.
- (void)_trapFocusInModal:(uint32_t)modal changed:(BOOL)changed {
  NvPlatformView *modalView = [_reconciler nativeViewForNodeId:modal];
  if (modalView == nil || (!changed && [self _focusedNodeId] == 0u)) return;
#if TARGET_OS_OSX
  [self _focusView:first_key_view(modalView)];
#else
  uint32_t targetId = 0u, outFlags = 0u;
  if (_session.focus_traverse(0u, NV_FOCUS_DIR_FIRST, NV_FOCUS_TRAVERSE_SCROLL_INTO_VIEW, &targetId, &outFlags) ==
      NV_RUNTIME_OK) {
    if ((outFlags & NV_FOCUS_TRAVERSE_OUT_SCROLLED) != 0u) [self renderFrame];
    if (targetId != 0u) {
      if (NvPlatformView *mapped = [_reconciler nativeViewForNodeId:targetId]; mapped != nil && [self _focusView:mapped]) {
        return;
      }
    }
  }
  if (NvPlatformView *first = first_key_view(modalView); first != nil && [self _focusView:first]) return;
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
  nv::host::settle_overlay_focus(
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

- (BOOL)forwardKey:(NSString *)key
              code:(nullable NSString *)code
           keyCode:(uint32_t)keyCode
             flags:(uint32_t)flags
              down:(BOOL)down {
  const char *utf8 = key.UTF8String;
  if (utf8 == nullptr) return NO;
  const std::string_view k{utf8};
  bool consumed = false;
  if (nv::host::is_close_request_key(k)) {
    if (down) {
      consumed = _closeKeyPress.down(k, (flags & NV_EVENT_FLAG_MOD_REPEAT) != 0u, [_reconciler topLayer].close_target());
    } else {
      // AppKit's field editor turns Escape into `cancelOperation:` (a whole DOWN + UP) before the
      // real `keyUp:` arrives: that UP has no recorded DOWN and is dropped.
      const nv::host::CloseKeyPress::Up up = _closeKeyPress.up(k);
      if (!up.forward) return NO;
      consumed = up.consumed;
    }
  }
  const uint32_t focused = [self _focusedNodeId];
  const uint32_t target = focused != 0u ? focused : nv::host::kRootIndex;
  const char *code_utf8 = code.UTF8String;
  _keyEvents.clear();  // reused: no per-key allocation
  if (_keyEvents.push_key(_surfaceId, target, nv::host::EventFactory::now_us(),
                          down ? NV_INTERACTION_EVENT_KEY_DOWN : NV_INTERACTION_EVENT_KEY_UP, k,
                          code_utf8 != nullptr ? std::string_view{code_utf8} : std::string_view{}, flags, keyCode)) {
    [self _dispatchBatch:_keyEvents.batch()];
  }
  return consumed ? YES : NO;
}

- (BOOL)forwardCloseKeyPress:(NSString *)key {
  const BOOL consumed = [self forwardKey:key code:nil keyCode:0u flags:0u down:YES];
  [self forwardKey:key code:nil keyCode:0u flags:0u down:NO];
  return consumed;
}

- (BOOL)pressTopLayerAtPoint:(CGPoint)point hitView:(nullable NvPlatformView *)hitView {
  if (_reconciling) return NO;
  const uint32_t hitNode = [self _nodeIdAtOrAbove:hitView];
  BOOL blocked = NO;
  if (![_reconciler topLayer].empty()) {
    const nv::host::PressResult r =
        nv::host::top_layer_press(_session, static_cast<float>(point.x), static_cast<float>(point.y),
                                   hitNode, _pressCloses, _surfaceId, nv::host::EventFactory::now_us());
    if (!_pressCloses.empty()) [self _dispatchBatch:_pressCloses.batch()];  // every light-dismissed overlay, one batch
    blocked = r.modal_barrier ? YES : NO;
  }
#if !TARGET_OS_OSX
  if (!blocked && hitNode != 0u) {
    uint32_t target = 0u;
    const uint32_t cur = [self _focusedNodeId];
    if (auto guard = _session.acquire_scene()) target = press_focus_target(guard->reader(), hitNode, cur);
    if (target != cur) {
      if (target == 0u) {
        [self _focusView:nil];
      } else if (NvPlatformView *v = [_reconciler nativeViewForNodeId:target]; v != nil && [v isKindOfClass:[NvAppleContainerView class]]) {
        [self _focusView:v];
      }
    }
  }
#endif
  return blocked;
}

- (BOOL)handleTabKeyReverse:(BOOL)reverse {
  const BOOL hasModal = [_reconciler topLayer].topmost_modal() != 0u ? YES : NO;
  const uint8_t dir = reverse ? NV_FOCUS_DIR_PREV : NV_FOCUS_DIR_NEXT;
  const uint32_t flags = hasModal ? NV_FOCUS_TRAVERSE_SCROLL_INTO_VIEW
                                  : (NV_FOCUS_TRAVERSE_NO_WRAP | NV_FOCUS_TRAVERSE_SCROLL_INTO_VIEW);
  uint32_t targetId = 0u, outFlags = 0u;
  if (_session.focus_traverse([self _focusedNodeId], dir, flags, &targetId, &outFlags) != NV_RUNTIME_OK) return NO;
  if ((outFlags & NV_FOCUS_TRAVERSE_OUT_SCROLLED) != 0u) [self renderFrame];
  const BOOL trapped = (outFlags & NV_FOCUS_TRAVERSE_OUT_TRAPPED) != 0u ? YES : NO;
  if (targetId == 0u) {
    if (!trapped) [self _focusView:nil];
    return trapped;
  }
  NvPlatformView *mapped = [_reconciler nativeViewForNodeId:targetId];
  if (mapped != nil) (void)[self _focusView:mapped];
  return YES;
}

#if TARGET_OS_OSX
- (BOOL)_pressTopLayerForEvent:(NSEvent *)event {
  NSView *root = [_adapter nvHostRootView];
  NvAppleOverlayContainerView *overlay = _reconciler.overlayContainerView;
  if (overlay == nil || event.window == nil || event.window != root.window) return NO;
  const NSPoint p = [overlay convertPoint:event.locationInWindow fromView:nil];  // flipped: viewport space
  if (!NSPointInRect(p, overlay.bounds)) return NO;
  NSView *hit = root.superview != nil ? [root hitTest:[root.superview convertPoint:event.locationInWindow fromView:nil]] : nil;
  return [self pressTopLayerAtPoint:p hitView:hit];
}

/// Tab / Shift-Tab while a modal is open: queries the runtime's unified `focus_traverse` policy
/// and focuses the mapped native `NSView` (falling back to AppKit key-view order only for native
/// subviews without a scene focusable); never escapes beneath the modal.
- (BOOL)_trapTabForEvent:(NSEvent *)event {
  constexpr unsigned short kTabKeyCode = 48u;  // kVK_Tab
  constexpr NSEventModifierFlags kDisallowedModifiers =
      NSEventModifierFlagCommand | NSEventModifierFlagControl | NSEventModifierFlagOption;
  NSView *root = [_adapter nvHostRootView];
  NvAppleOverlayContainerView *overlay = _reconciler.overlayContainerView;
  if (event.keyCode != kTabKeyCode || (event.modifierFlags & kDisallowedModifiers) != 0u ||
      overlay == nil || event.window != root.window ||
      [_reconciler topLayer].topmost_modal() == 0u) {
    return NO;
  }
  const bool back = (event.modifierFlags & NSEventModifierFlagShift) != 0u;
  NSView *start = [self _focusedView];
  uint32_t targetId = 0u;
  uint32_t outFlags = 0u;
  const uint8_t dir = back ? NV_FOCUS_DIR_PREV : NV_FOCUS_DIR_NEXT;
  if (_session.focus_traverse([self _focusedNodeId], dir, NV_FOCUS_TRAVERSE_SCROLL_INTO_VIEW,
                              &targetId, &outFlags) == NV_RUNTIME_OK) {
    if ((outFlags & NV_FOCUS_TRAVERSE_OUT_SCROLLED) != 0u) {
      [self renderFrame];
    }
    if (targetId != 0u) {
      NSView *mapped = [_reconciler nativeViewForNodeId:targetId];
      if (mapped != nil && mapped != start && [self _focusView:mapped]) {
        return YES;
      }
    }
  }
  NSView *first = nil, *last = nil, *before = nil, *after = nil;
  bool seen = false;
  NSArray<NSView *> *layers = overlay.subviews;
  for (NSUInteger i = overlay.nvActiveSubviewStart; i < layers.count; ++i) {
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
  NSView *target = back ? (seen && before != nil ? before : last) : (seen && after != nil ? after : first);
  if (target != nil && target != start) [self _focusView:target];
  return YES;
}
#endif

- (void)_installTopLayerInput {
  __weak NvAppleComponentHost *weakSelf = self;
#if TARGET_OS_OSX
  _topLayerPressMonitor = [NSEvent addLocalMonitorForEventsMatchingMask:NSEventMaskLeftMouseDown
                                                                handler:^NSEvent *(NSEvent *event) {
                                                                  NvAppleComponentHost *host = weakSelf;
                                                                  return host != nil && [host _pressTopLayerForEvent:event] ? nil : event;
                                                                }];
  _topLayerTabMonitor = [NSEvent addLocalMonitorForEventsMatchingMask:NSEventMaskKeyDown
                                                              handler:^NSEvent *(NSEvent *event) {
                                                                NvAppleComponentHost *host = weakSelf;
                                                                return host != nil && [host _trapTabForEvent:event] ? nil : event;
                                                              }];
#else
  NvAppleTopLayerPressRecognizer *recognizer = [[NvAppleTopLayerPressRecognizer alloc] initWithTarget:nil action:nil];
  recognizer.nvHost = self;
  recognizer.cancelsTouchesInView = NO;
  recognizer.delaysTouchesBegan = NO;
  recognizer.delaysTouchesEnded = NO;
  [[_adapter nvHostRootView] addGestureRecognizer:recognizer];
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
