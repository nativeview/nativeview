#import "ComponentHostInternal.h"
#import <nv/apple/component_view_base.h>
#import <nv/apple/top_layer.h>

#include <nv/generated/nv_tables.generated.h>
#include <nv/host/bound_table.hpp>
#include <nv/host/owned_events.hpp>
#include <nv/host/top_layer_scene.hpp>

#include <algorithm>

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
/// Forwards UIKit touch samples (`touchesBegan/Moved/Ended/Cancelled`) as untargeted `RAW_POINTER`
/// samples to core with OS `UITouch.timestamp` and force/pressure. Keeps the platform arena unless
/// core returns `MODAL_BARRIER | CLAIMED | CONSUMED`, in which case it claims the gesture so
/// enclosing `UIScrollView`s and native recognizers yield immediately.
@interface NvAppleTopLayerPressRecognizer : UIGestureRecognizer
@property (nonatomic, weak) NvAppleComponentHost *nvHost;
@end

@implementation NvAppleTopLayerPressRecognizer {
  NSMapTable<UITouch *, NSNumber *> *_touchIds;
  uint32_t _nextTouchId;
  BOOL _claimed;
}

- (instancetype)initWithTarget:(nullable id)target action:(nullable SEL)action {
  if ((self = [super initWithTarget:target action:action])) {
    _touchIds = [NSMapTable weakToStrongObjectsMapTable];
    _nextTouchId = 1u;
  }
  return self;
}

- (uint32_t)_idForTouch:(UITouch *)touch create:(BOOL)create {
  NSNumber *existing = [_touchIds objectForKey:touch];
  if (existing != nil) return existing.unsignedIntValue;
  if (!create) return 0u;
  const uint32_t next = _nextTouchId++;
  if (_nextTouchId == 0u) _nextTouchId = 1u;
  [_touchIds setObject:@(next) forKey:touch];
  return next;
}

- (uint32_t)_forwardTouches:(NSSet<UITouch *> *)touches
                       kind:(NvInteractionEvent)kind
                    buttons:(uint16_t)buttons
                     remove:(BOOL)remove {
  NvAppleComponentHost *host = self.nvHost;
  UIView *root = self.view;
  if (host == nil || root == nil) return 0u;
  uint32_t agg = 0u;
  for (UITouch *touch in touches) {
    const uint32_t tid = [self _idForTouch:touch create:(kind == NV_INTERACTION_EVENT_POINTER_DOWN)];
    if (tid == 0u) continue;
    const CGPoint pt = [touch locationInView:root];
    const uint8_t ptype = touch.type == UITouchTypePencil ? NV_POINTER_TYPE_PEN : NV_POINTER_TYPE_TOUCH;
    const float pressure =
        touch.maximumPossibleForce > 0.0 ? static_cast<float>(touch.force / touch.maximumPossibleForce) : 0.0f;
    const uint64_t tsUs = touch.timestamp > 0.0 ? static_cast<uint64_t>(touch.timestamp * 1e6) : 0u;
    agg |= [host _dispatchPointerRawKind:kind
                                   point:pt
                               pointerId:tid
                             pointerType:ptype
                                  button:0u
                                 buttons:buttons
                                pressure:pressure
                             timestampUs:tsUs];
    if (remove) [_touchIds removeObjectForKey:touch];
  }
  return agg;
}

- (void)touchesBegan:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
  [super touchesBegan:touches withEvent:event];
  NvAppleComponentHost *host = self.nvHost;
  if (host != nil) {
    NSMutableSet<UITouch *> *keep = nil;
    for (UITouch *touch in touches) {
      if (nv::apple::owns_continuous_drag(touch.view)) {
        const BOOL blocked =
            host.hasOpenTopLayerOverlay && [host pressTopLayerAtPoint:[touch locationInView:self.view] hitView:touch.view];
        if (!blocked) { [self ignoreTouch:touch forEvent:event]; continue; }
      }
      if (keep == nil) keep = [NSMutableSet setWithCapacity:touches.count];
      [keep addObject:touch];
    }
    if (keep == nil) return;
    touches = keep;
  }
  const uint32_t outcome = [self _forwardTouches:touches kind:NV_INTERACTION_EVENT_POINTER_DOWN buttons:1u remove:NO];
  constexpr uint32_t kClaim = NV_POINTER_OUTCOME_MODAL_BARRIER | NV_POINTER_OUTCOME_CLAIMED | NV_POINTER_OUTCOME_CONSUMED;
  if (!_claimed && (outcome & kClaim) != 0u) {
    _claimed = YES; self.cancelsTouchesInView = YES; self.state = UIGestureRecognizerStateBegan;
  } else if (!_claimed) { self.cancelsTouchesInView = NO; }
}

- (void)touchesMoved:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
  [super touchesMoved:touches withEvent:event]; (void)event;
  const uint32_t outcome = [self _forwardTouches:touches kind:NV_INTERACTION_EVENT_POINTER_MOVE buttons:1u remove:NO];
  constexpr uint32_t kClaim = NV_POINTER_OUTCOME_MODAL_BARRIER | NV_POINTER_OUTCOME_CLAIMED | NV_POINTER_OUTCOME_CONSUMED;
  if (!_claimed && (outcome & kClaim) != 0u) {
    _claimed = YES; self.cancelsTouchesInView = YES; self.state = UIGestureRecognizerStateBegan;
  } else if (_claimed) { self.state = UIGestureRecognizerStateChanged; }
}

- (void)touchesEnded:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
  [super touchesEnded:touches withEvent:event]; (void)event;
  (void)[self _forwardTouches:touches kind:NV_INTERACTION_EVENT_POINTER_UP buttons:0u remove:YES];
  if (_touchIds.count == 0u) {
    self.state = _claimed ? UIGestureRecognizerStateEnded : UIGestureRecognizerStateFailed;
    _claimed = NO; self.cancelsTouchesInView = NO;
  }
}

- (void)touchesCancelled:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
  [super touchesCancelled:touches withEvent:event]; (void)event;
  (void)[self _forwardTouches:touches kind:NV_INTERACTION_EVENT_POINTER_CANCEL buttons:0u remove:YES];
  if (_touchIds.count == 0u) {
    self.state = _claimed ? UIGestureRecognizerStateCancelled : UIGestureRecognizerStateFailed;
    _claimed = NO; self.cancelsTouchesInView = NO;
  }
}

- (void)reset {
  [super reset]; [_touchIds removeAllObjects]; _claimed = NO; self.cancelsTouchesInView = NO;
}
@end
#endif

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
- (nullable NSView *)_focusedView {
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
  NSWindow *window = [_adapter nvHostRootView].window;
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

- (uint32_t)_dispatchPointerRawKind:(NvInteractionEvent)kind
                              point:(CGPoint)point
                          pointerId:(uint32_t)pointerId
                        pointerType:(uint8_t)pointerType
                             button:(uint8_t)button
                            buttons:(uint16_t)buttons
                           pressure:(float)pressure
                        timestampUs:(uint64_t)timestampUs {
  if (_reconciling || _tornDown || !_appAttached) return 0u;
  _rawPointerEvents.clear();
  const uint32_t flags =
      (static_cast<uint32_t>(button & 7u) << NV_EVENT_FLAG_BUTTON_SHIFT) & NV_EVENT_FLAG_BUTTON_MASK;
  const uint64_t ts = timestampUs != 0u ? timestampUs : nv::host::EventFactory::now_us();
  NvPointerExt ext{};
  const NvPointerExt *extPtr = nullptr;
  if (pressure > 0.0f) {
    ext.pressure = std::clamp(pressure, 0.0f, 1.0f);
    extPtr = &ext;
  }
  if (!_rawPointerEvents.push_pointer_raw(_surfaceId, ts, kind, static_cast<float>(point.x),
                                          static_cast<float>(point.y), pointerId, flags, buttons, pointerType,
                                          extPtr)) {
    return 0u;
  }
  bool changed = false;
  uint32_t disposition = NV_INPUT_DISPOSITION_PASS_THROUGH;
  uint32_t outcome = 0u;
  if (_session.dispatch_events_ex(_rawPointerEvents.batch(), &changed, &disposition, &outcome) != NV_RUNTIME_OK) {
    return 0u;
  }
  if (_tornDown) return outcome;
  constexpr uint32_t kSwallow =
      NV_POINTER_OUTCOME_MODAL_BARRIER | NV_POINTER_OUTCOME_CLAIMED | NV_POINTER_OUTCOME_CONSUMED;
  if (kind == NV_INTERACTION_EVENT_POINTER_UP && button == 0u &&
      (outcome & NV_POINTER_OUTCOME_PRESSED) != 0u && (outcome & kSwallow) == 0u) {
    _rawPointerHandledRelease = YES;
    const uint64_t gen = ++_rawReleaseGen;
    __weak NvAppleComponentHost *weakSelf = self;
    dispatch_async(dispatch_get_main_queue(), ^{
      NvAppleComponentHost *h = weakSelf;
      if (h != nil && h->_rawReleaseGen == gen) h->_rawPointerHandledRelease = NO;
    });
  } else {
    _rawPointerHandledRelease = NO;
  }
  if (changed) [self syncNativeViewsFromHost];
  if (_tornDown) return outcome;
  [self drainEmittedEvents];
  return outcome;
}

- (BOOL)_consumeRawPointerRelease {
  const BOOL handled = _rawPointerHandledRelease;
  _rawPointerHandledRelease = NO;
  return handled;
}

#if TARGET_OS_OSX
- (BOOL)_forwardMouseEvent:(NSEvent *)event {
  NSView *root = [_adapter nvHostRootView];
  NvAppleOverlayContainerView *overlay = _reconciler.overlayContainerView;
  if (overlay == nil || event.window == nil || event.window != root.window) return NO;
  const NSPoint p = [overlay convertPoint:event.locationInWindow fromView:nil];  // flipped: viewport space
  const NSEventType t = event.type;
  NvInteractionEvent kind = NV_INTERACTION_EVENT_POINTER_MOVE;
  uint8_t button = 0u;
  switch (t) {
    case NSEventTypeLeftMouseDown: kind = NV_INTERACTION_EVENT_POINTER_DOWN; button = 0u; break;
    case NSEventTypeRightMouseDown: kind = NV_INTERACTION_EVENT_POINTER_DOWN; button = 2u; break;
    case NSEventTypeOtherMouseDown: kind = NV_INTERACTION_EVENT_POINTER_DOWN; button = static_cast<uint8_t>(event.buttonNumber == 2 ? 1u : event.buttonNumber); break;
    case NSEventTypeLeftMouseUp: kind = NV_INTERACTION_EVENT_POINTER_UP; button = 0u; break;
    case NSEventTypeRightMouseUp: kind = NV_INTERACTION_EVENT_POINTER_UP; button = 2u; break;
    case NSEventTypeOtherMouseUp: kind = NV_INTERACTION_EVENT_POINTER_UP; button = static_cast<uint8_t>(event.buttonNumber == 2 ? 1u : event.buttonNumber); break;
    case NSEventTypeLeftMouseDragged:
    case NSEventTypeRightMouseDragged:
    case NSEventTypeOtherMouseDragged:
    case NSEventTypeMouseMoved:
      kind = NV_INTERACTION_EVENT_POINTER_MOVE;
      break;
    case NSEventTypeMouseExited:
      // Ignore subview tracking-area exits while the cursor is still inside the surface bounds.
      if (NSPointInRect(p, overlay.bounds)) return NO;
      kind = NV_INTERACTION_EVENT_POINTER_LEAVE;
      break;
    default:
      return NO;
  }
  const BOOL isDragOrUp =
      (t == NSEventTypeLeftMouseDragged || t == NSEventTypeRightMouseDragged || t == NSEventTypeOtherMouseDragged ||
       t == NSEventTypeLeftMouseUp || t == NSEventTypeRightMouseUp || t == NSEventTypeOtherMouseUp ||
       t == NSEventTypeMouseExited);
  if (!isDragOrUp && !NSPointInRect(p, overlay.bounds)) return NO;
  // Let continuous-drag controls (e.g. `NSSlider`) handle `LeftMouseDown` through AppKit's modal
  // tracking loop; run `pressTopLayerAtPoint:hitView:` first if any top-layer overlay is open.
  if (t == NSEventTypeLeftMouseDown && root.superview != nil) {
    NSView *hit = [root hitTest:[root.superview convertPoint:event.locationInWindow fromView:nil]];
    if (nv::apple::owns_continuous_drag(hit)) {
      if (![_reconciler topLayer].empty() && [self pressTopLayerAtPoint:p hitView:hit]) return YES;
      return NO;
    }
  }
  if (kind == NV_INTERACTION_EVENT_POINTER_DOWN) { _mouseButtonsMask |= nv::host::w3c_button_bit(button); }
  else if (kind == NV_INTERACTION_EVENT_POINTER_UP) { _mouseButtonsMask &= static_cast<uint16_t>(~nv::host::w3c_button_bit(button)); }
  const BOOL hasPressure = (t != NSEventTypeMouseMoved && t != NSEventTypeMouseExited);
  const float pressure = hasPressure ? event.pressure : 0.0f;
  const uint64_t tsUs = event.timestamp > 0.0 ? static_cast<uint64_t>(event.timestamp * 1e6) : 0u;
  const uint32_t outcome = [self _dispatchPointerRawKind:kind
                                                   point:p
                                               pointerId:1u
                                             pointerType:NV_POINTER_TYPE_MOUSE
                                                  button:button
                                                 buttons:_mouseButtonsMask
                                                pressure:pressure
                                             timestampUs:tsUs];
  constexpr uint32_t kSwallow = NV_POINTER_OUTCOME_MODAL_BARRIER | NV_POINTER_OUTCOME_CLAIMED | NV_POINTER_OUTCOME_CONSUMED;
  return (outcome & kSwallow) != 0u ? YES : NO;
}

/// Tab / Shift-Tab traversal: queries the runtime's unified `focus_traverse` policy (including
/// `SCROLL_INTO_VIEW` so clipped scroll children are reachable and scrolled into view), wrapping
/// and trapping when a modal is open and yielding cleanly at boundaries outside modals.
- (BOOL)_trapTabForEvent:(NSEvent *)event {
  constexpr unsigned short kTabKeyCode = 48u;  // kVK_Tab
  constexpr NSEventModifierFlags kDisallowedModifiers =
      NSEventModifierFlagCommand | NSEventModifierFlagControl | NSEventModifierFlagOption;
  NSView *root = [_adapter nvHostRootView];
  NvAppleOverlayContainerView *overlay = _reconciler.overlayContainerView;
  if (event.keyCode != kTabKeyCode || (event.modifierFlags & kDisallowedModifiers) != 0u ||
      root == nil || event.window != root.window) {
    return NO;
  }
  const bool hasModal = [_reconciler topLayer].topmost_modal() != 0u;
  NSView *start = [self _focusedView];
  if (!hasModal && _virtualFocusedNodeId == 0u &&
      (start == nil || (![start isDescendantOf:root] && (overlay == nil || ![start isDescendantOf:overlay])))) {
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
      NSEventMaskMouseMoved | NSEventMaskMouseExited;
  _topLayerPressMonitor = [NSEvent addLocalMonitorForEventsMatchingMask:kPointerMask
                                                                handler:^NSEvent *(NSEvent *event) {
                                                                  NvAppleComponentHost *host = weakSelf;
                                                                  return host != nil && [host _forwardMouseEvent:event] ? nil : event;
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
  _topLayerPressMonitor = nil; _topLayerTabMonitor = nil;
#else
  [_topLayerPressRecognizer.view removeGestureRecognizer:_topLayerPressRecognizer];
  _topLayerPressRecognizer = nil;
#endif
  _modalFocus.clear();
  _focusModal = 0u;
  _virtualFocusedNodeId = 0u;
  _mouseButtonsMask = 0u;
  _rawPointerHandledRelease = NO;
  ++_rawReleaseGen;
}

@end
