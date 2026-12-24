#import "HostInternal.h"
#import <nv/apple/component_view_base.h>
#import <nv/apple/top_layer.h>

#include <nv/generated/nv_tables.generated.h>
#include <nv/host/bound_table.hpp>
#include <nv/host/owned_events.hpp>
#include <nv/host/top_layer_scene.hpp>

#include <algorithm>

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
/// Nearest focusable ancestor-or-self of `hit` (or `current` if `keep_focus_on_press` hits first;
/// the keeper itself never takes focus), mirroring `nativeview_engine::press_focus_target`.
uint32_t press_focus_target(const nv::host::SceneReader &scene, uint32_t hit, uint32_t current) noexcept {
  const auto inter = scene.find_table(nv::host::Key64{NV_TABLE_INTERACTION_KEY});
  uint32_t cur = hit;
  for (uint32_t depth = 0u; cur != 0u && depth < scene.node_capacity(); ++depth) {
    const uint32_t idx = nv::host::node_index(cur);
    const NvNodeRow *row = scene.is_live(idx) ? scene.row(idx) : nullptr;
    if (row == nullptr || row->generation != nv::host::node_generation(cur)) return 0u;
    if (inter) {
      if (const auto r = inter->row_of_node(idx);
          r && inter->bits(*r, NV_TABLE_INTERACTION_KEEP_FOCUS_ON_PRESS).value_or(0u) != 0u) {
        return current;
      }
    }
    if (scene.facts().focusable_at(idx) != 0u) return cur;
    if (idx == nv::host::kRootIndex || row->parent == cur) return 0u;
    cur = row->parent;
  }
  return 0u;
}
#endif

}  // namespace

@implementation NvAppleComponentHost (TopLayer)

- (BOOL)hasOpenModalOverlay { return [_reconciler topLayer].topmost_modal() != 0u ? YES : NO; }
- (BOOL)hasOpenTopLayerOverlay { return ![_reconciler topLayer].empty() ? YES : NO; }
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
/// Checks active native popover windows first when a popover is key or holds a focused view.
- (nullable NSView *)_focusedView {
  if (NSView *popFocused = [_reconciler focusedViewInNativePopovers]; popFocused != nil) {
    return popFocused;
  }
  NSResponder *fr = [_adapter nvHostRootView].window.firstResponder;
  if ([fr isKindOfClass:[NSText class]] && [((NSText *)fr).delegate isKindOfClass:[NSView class]]) {
    fr = (NSView *)((NSText *)fr).delegate;
  }
  return [fr isKindOfClass:[NSView class]] ? (NSView *)fr : nil;
}
#endif

- (uint32_t)_focusedNodeId {
  if (_virtualFocusedNodeId != 0u) return _virtualFocusedNodeId;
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
  [self _clearVirtualFocus];
  if (view != nil) {
    const uint32_t nodeId = [_reconciler nodeIdForNativeView:view];
    if (nodeId != 0u && [_reconciler focusNodeId:nodeId]) {
#if !TARGET_OS_OSX
      // Plugin controls own their own responder focus and Focus/Blur events; clear any prior
      // non-text tracked focus so `_focusedNodeId` never falls back to a stale node on resign.
      if (_trackedFocusedNodeId != 0u) [self _setTrackedFocusNodeId:0u];
      UIAccessibilityPostNotification(UIAccessibilityScreenChangedNotification, view);
#endif
      return YES;
    }
  } else if (const uint32_t cur = [self _focusedNodeId]; cur != 0u) {
    (void)[_reconciler blurNodeId:cur];
  }
#if TARGET_OS_OSX
  NSWindow *window = view.window ?: [_adapter nvHostRootView].window;
  return window != nil && [window makeFirstResponder:view];  // nil: the window itself, off inert content
#else
  if (view != nil) {
    const uint32_t nodeId = [_reconciler nodeIdForNativeView:view];
    if (!view.canBecomeFirstResponder && !view.canBecomeFocused) return NO;
    if ([_reconciler focusedPluginNodeId] != 0u) [[_adapter nvHostRootView] endEditing:YES];
    if (view.canBecomeFirstResponder && ![view becomeFirstResponder]) return NO;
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
      if ([_reconciler nativeViewForNodeId:targetId] == nil && [self _focusVirtualNodeId:targetId]) return;
    }
  }
  if (NvPlatformView *first = first_key_view(modalView); first != nil && [self _focusView:first]) return;
  UIAccessibilityPostNotification(UIAccessibilityScreenChangedNotification, modalView);
#endif
}

- (void)_settleOverlayFocusFrom:(uint32_t)focusedBefore {
  if (_settlingFocus) return;
  _settlingFocus = YES;
  [self _pruneStaleVirtualFocus];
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

- (void)_handleNativePopoverOsLightDismissForNodeId:(uint32_t)nodeId {
  if (_tornDown || nodeId == 0u) return;
  if (_reconciling) {
    [self _deferToNextTurn:^(NvAppleComponentHost *host) {
      [host _handleNativePopoverOsLightDismissForNodeId:nodeId];
    }];
    return;
  }
  _pressCloses.clear();
  if (_pressCloses.push_custom(_surfaceId, nodeId, nv::host::EventFactory::now_us(), "close", {},
                               NV_EVENT_FLAG_NO_BUBBLE)) {
    [self _dispatchBatch:_pressCloses.batch()];
  }
}

- (void)_handleZoomTransitionOsDismissForNodeId:(uint32_t)nodeId {
  if (_tornDown || nodeId == 0u) return;
  if (_reconciling) {
    [self _deferToNextTurn:^(NvAppleComponentHost *host) {
      [host _handleZoomTransitionOsDismissForNodeId:nodeId];
    }];
    return;
  }
  static NSString *const goBack = nv::host::apple::nsstring_from_utf8_or_empty(nv::host::CLOSE_KEY_GO_BACK);
  (void)[self forwardCloseKeyPress:goBack];
}

- (void)_installTransitionCallbacks {
  __weak NvAppleComponentHost *weakSelf = self;
  auto resolve = [weakSelf](uint32_t nodeId) -> NvPlatformView * {
    NvAppleComponentHost *h = weakSelf;
    return h != nil ? [h->_reconciler nativeViewForNodeId:nodeId] : nil;
  };
#if !TARGET_OS_OSX
  auto makeRec = [weakSelf](float ox, float oy) -> UIGestureRecognizer * {
    NvAppleComponentHost *h = weakSelf;
    return h != nil ? [h _makeTopLayerPressRecognizerWithOffset:CGPointMake(ox, oy)] : nil;
  };
  auto updateRec = [weakSelf](UIGestureRecognizer *rec, float ox, float oy) {
    NvAppleComponentHost *h = weakSelf;
    if (h != nil) [h _updateTopLayerPressRecognizer:rec offset:CGPointMake(ox, oy)];
  };
#endif
  nv::apple::ZoomTransitionCallbacks zcb;
  zcb.resolve_view = resolve;
  zcb.on_os_dismiss = [weakSelf](uint32_t destNodeId) {
    NvAppleComponentHost *h = weakSelf;
    if (h != nil) [h _handleZoomTransitionOsDismissForNodeId:destNodeId];
  };
  nv::apple::DockedSheetCallbacks dcb;
  dcb.resolve_view = resolve;
  dcb.on_os_dismiss = [weakSelf](uint32_t destNodeId, bool docked) {
    NvAppleComponentHost *h = weakSelf;
    if (h != nil) [h _handleDockedSheetOsDismissForNodeId:destNodeId docked:docked ? YES : NO];
  };
#if !TARGET_OS_OSX
  zcb.make_press_recognizer = makeRec;
  zcb.update_press_recognizer_offset = updateRec;
  dcb.make_press_recognizer = makeRec;
  dcb.update_press_recognizer_offset = updateRec;
#endif
  [_reconciler setZoomTransitionCallbacks:std::move(zcb)];
  [_reconciler setDockedSheetCallbacks:std::move(dcb)];
}

- (void)_handleDockedSheetOsDismissForNodeId:(uint32_t)nodeId docked:(BOOL)docked {
  if (_tornDown || nodeId == 0u) return;
  if (_reconciling) {
    [self _deferToNextTurn:^(NvAppleComponentHost *host) {
      [host _handleDockedSheetOsDismissForNodeId:nodeId docked:docked];
    }];
    return;
  }
  if (!docked) {
    // Non-docked OS sheet dismissal follows the single close-request path ([INV:close-request-single-path]).
    [self _handleZoomTransitionOsDismissForNodeId:nodeId];
    return;
  }
  _pressCloses.clear();
  if (_pressCloses.push_custom(_surfaceId, nodeId, nv::host::EventFactory::now_us(), "dock", {},
                               NV_EVENT_FLAG_NO_BUBBLE)) {
    [self _dispatchBatch:_pressCloses.batch()];
  }
}

- (BOOL)forwardKey:(NSString *)key
              code:(nullable NSString *)code
           keyCode:(uint32_t)keyCode
             flags:(uint32_t)flags
              down:(BOOL)down {
  const char *utf8 = key.UTF8String;
  if (utf8 == nullptr) return NO;
  const std::string_view k{utf8};
  const bool is_close = nv::host::is_close_request_key(k);
  bool consumed = false;
  if (is_close) {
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
  uint32_t disp = NV_INPUT_DISPOSITION_PASS_THROUGH;
  if (_keyEvents.push_key(_surfaceId, target, nv::host::EventFactory::now_us(),
                          down ? NV_INTERACTION_EVENT_KEY_DOWN : NV_INTERACTION_EVENT_KEY_UP, k,
                          code_utf8 != nullptr ? std::string_view{code_utf8} : std::string_view{}, flags, keyCode)) {
    disp = [self _dispatchBatch:_keyEvents.batch()];
  }
  if (!is_close && disp != NV_INPUT_DISPOSITION_PASS_THROUGH) {
    consumed = true;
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
      } else if (NvPlatformView *v = [_reconciler nativeViewForNodeId:target]; v != nil) {
        if ([v isKindOfClass:[NvAppleContainerView class]]) {
          [self _focusView:v];
        } else if (_trackedFocusedNodeId != 0u) {
          // Tapping a plugin control (e.g. UITextField) hands focus to its own responder: clear
          // tracked non-text focus and dispatch Blur so `_trackedFocusedNodeId` stays in sync.
          [self _setTrackedFocusNodeId:0u];
        }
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
  else (void)[self _focusVirtualNodeId:targetId];
  return YES;
}

#if TARGET_OS_OSX
/// Tab / Shift-Tab traversal: queries the runtime's unified `focus_traverse` policy (including
/// `SCROLL_INTO_VIEW` so clipped scroll children are reachable and scrolled into view), wrapping
/// and trapping when a modal is open and yielding cleanly at boundaries outside modals.
- (BOOL)_trapTabForEvent:(NSEvent *)event {
  constexpr unsigned short kTabKeyCode = 48u;  // kVK_Tab
  constexpr NSEventModifierFlags kDisallowedModifiers =
      NSEventModifierFlagCommand | NSEventModifierFlagControl | NSEventModifierFlagOption;
  NSView *root = [_adapter nvHostRootView];
  NvAppleOverlayContainerView *overlay = _reconciler.overlayContainerView;
  const BOOL inHostWindow = (event.window == root.window) || [_reconciler isNativePopoverWindow:event.window];
  if (event.keyCode != kTabKeyCode || (event.modifierFlags & kDisallowedModifiers) != 0u ||
      root == nil || !inHostWindow) {
    return NO;
  }
  const bool hasModal = [_reconciler topLayer].topmost_modal() != 0u;
  NSView *start = [self _focusedView];
  if (!hasModal && _virtualFocusedNodeId == 0u &&
      (start == nil ||
       (![start isDescendantOf:root] && (overlay == nil || ![start isDescendantOf:overlay]) &&
        ![_reconciler isViewInNativePopover:start]))) {
    return NO;
  }
  const bool back = (event.modifierFlags & NSEventModifierFlagShift) != 0u;
  uint32_t targetId = 0u, outFlags = 0u;
  const uint8_t dir = back ? NV_FOCUS_DIR_PREV : NV_FOCUS_DIR_NEXT;
  const uint32_t travFlags = NV_FOCUS_TRAVERSE_SCROLL_INTO_VIEW | (hasModal ? 0u : NV_FOCUS_TRAVERSE_NO_WRAP);
  if (_session.focus_traverse([self _focusedNodeId], dir, travFlags, &targetId, &outFlags) == NV_RUNTIME_OK) {
    if ((outFlags & NV_FOCUS_TRAVERSE_OUT_SCROLLED) != 0u) [self renderFrame];
    if (targetId != 0u) {
      NSView *mapped = [_reconciler nativeViewForNodeId:targetId];
      if (mapped != nil) {
        if ((mapped != start || _virtualFocusedNodeId != 0u) && [self _focusView:mapped]) return YES;
      } else if ([self _focusVirtualNodeId:targetId]) {
        return YES;
      }
    } else if (!hasModal && _virtualFocusedNodeId != 0u) {
      [self _clearVirtualFocus];
    }
  }
  if (!hasModal || overlay == nil) return NO;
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
  constexpr NSEventMask kPointerMask =
      NSEventMaskLeftMouseDown | NSEventMaskLeftMouseDragged | NSEventMaskLeftMouseUp |
      NSEventMaskRightMouseDown | NSEventMaskRightMouseDragged | NSEventMaskRightMouseUp |
      NSEventMaskOtherMouseDown | NSEventMaskOtherMouseDragged | NSEventMaskOtherMouseUp |
      NSEventMaskMouseMoved | NSEventMaskMouseExited | NSEventMaskMagnify | NSEventMaskRotate;
  _topLayerPressMonitor = [NSEvent addLocalMonitorForEventsMatchingMask:kPointerMask
                                                                handler:^NSEvent *(NSEvent *event) {
                                                                  NvAppleComponentHost *host = weakSelf;
                                                                  return host != nil && [host _forwardMouseEvent:event] ? nil : event;
                                                                }];
  _trackpadResignObserver = [NSNotificationCenter.defaultCenter
      addObserverForName:NSWindowDidResignKeyNotification
                  object:nil
                   queue:nil
              usingBlock:^(NSNotification *note) {
                NvAppleComponentHost *host = weakSelf;
                if (host != nil && note.object == [host->_adapter nvHostRootView].window) [host _cancelTrackpadGestures];
              }];
  _topLayerTabMonitor = [NSEvent addLocalMonitorForEventsMatchingMask:NSEventMaskKeyDown
                                                              handler:^NSEvent *(NSEvent *event) {
                                                                NvAppleComponentHost *host = weakSelf;
                                                                return host != nil && [host _trapTabForEvent:event] ? nil : event;
                                                              }];
#else
  UIGestureRecognizer *recognizer = [self _makeTopLayerPressRecognizer];
  [[_adapter nvHostRootView] addGestureRecognizer:recognizer];
  _topLayerPressRecognizer = recognizer;
  (void)weakSelf;
#endif
}

- (void)_removeTopLayerInput {
#if TARGET_OS_OSX
  if (_topLayerPressMonitor != nil) [NSEvent removeMonitor:_topLayerPressMonitor];
  if (_topLayerTabMonitor != nil) [NSEvent removeMonitor:_topLayerTabMonitor];
  if (_trackpadResignObserver != nil) [NSNotificationCenter.defaultCenter removeObserver:_trackpadResignObserver];
  _topLayerPressMonitor = nil; _topLayerTabMonitor = nil; _trackpadResignObserver = nil;
  [self _cancelTrackpadGestures];
#else
  if (_topLayerPressRecognizer != nil) nv_apple_remove_top_layer_press(_topLayerPressRecognizer);
  _topLayerPressRecognizer = nil;
#endif
  _modalFocus.clear();
  _focusModal = 0u;
  _virtualFocusedNodeId = 0u;
  _mouseButtonsMask = 0u;
  _trackpadActive = 0u;
  _rawPointerHandledRelease = NO;
  _pendingPointerCancels.clear();
  _suppressPopoverClickUp = NO;
  ++_rawReleaseGen;
}

@end
