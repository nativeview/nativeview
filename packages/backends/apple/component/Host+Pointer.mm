#import "HostInternal.h"
#if TARGET_OS_OSX
#import <nv/apple/component_view_base.h>
#import <nv/apple/mac_label_field.h>
#import <nv/apple/node_press.h>
#import <objc/runtime.h>
static char kNvNativeDragOwnerKey;
#endif
#import <nv/apple/top_layer.h>

#include <nv/host/owned_events.hpp>
#include <nv/host/trackpad.hpp>

#include <algorithm>
#include <utility>

#if !TARGET_OS_OSX
#import <UIKit/UIGestureRecognizerSubclass.h>

/// Forwards UIKit touch samples (`touchesBegan/Moved/Ended/Cancelled`) as untargeted `RAW_POINTER`
/// samples to core with OS `UITouch.timestamp` and force/pressure. Keeps the platform arena unless
/// core returns `MODAL_BARRIER | CLAIMED | CONSUMED`, in which case it claims the gesture so
/// enclosing `UIScrollView`s and native recognizers yield immediately.
@interface NvAppleTopLayerPressRecognizer : UIGestureRecognizer
@property (nonatomic, weak) NvAppleComponentHost *nvHost;
@property (nonatomic, assign) CGPoint nvOriginOffset;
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
    const CGPoint local = [touch locationInView:root];
    const CGPoint pt = CGPointMake(local.x + self.nvOriginOffset.x, local.y + self.nvOriginOffset.y);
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
      if (nv::apple::owns_native_pointer(touch.view)) {
        const CGPoint local = [touch locationInView:self.view];
        const CGPoint pt = CGPointMake(local.x + self.nvOriginOffset.x, local.y + self.nvOriginOffset.y);
        const BOOL blocked = host.hasOpenTopLayerOverlay && [host pressTopLayerAtPoint:pt hitView:touch.view];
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

@implementation NvAppleComponentHost (Pointer)

#if !TARGET_OS_OSX
- (UIGestureRecognizer *)_makeTopLayerPressRecognizer {
  return [self _makeTopLayerPressRecognizerWithOffset:CGPointZero];
}

- (UIGestureRecognizer *)_makeTopLayerPressRecognizerWithOffset:(CGPoint)offset {
  NvAppleTopLayerPressRecognizer *recognizer = [[NvAppleTopLayerPressRecognizer alloc] initWithTarget:nil action:nil];
  recognizer.nvHost = self;
  recognizer.nvOriginOffset = offset;
  recognizer.cancelsTouchesInView = NO;
  recognizer.delaysTouchesBegan = NO;
  recognizer.delaysTouchesEnded = NO;
  return recognizer;
}

- (void)_updateTopLayerPressRecognizer:(UIGestureRecognizer *)recognizer offset:(CGPoint)offset {
  if ([recognizer isKindOfClass:[NvAppleTopLayerPressRecognizer class]]) {
    ((NvAppleTopLayerPressRecognizer *)recognizer).nvOriginOffset = offset;
  }
}
#endif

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
  uint32_t outcome = 0u;
  if (![self _dispatchRawEvents:&outcome changed:&changed]) return 0u;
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
  [self _finishRawDispatch:changed outcome:outcome];
  return outcome;
}

- (BOOL)_dispatchRawEvents:(uint32_t *)outcome changed:(bool *)changed {
  uint32_t disposition = NV_INPUT_DISPOSITION_PASS_THROUGH;
  return _session.dispatch_events_ex(_rawPointerEvents.batch(), changed, &disposition, outcome) == NV_RUNTIME_OK;
}

- (void)_finishRawDispatch:(bool)changed outcome:(uint32_t)outcome {
  (void)outcome;
  if (changed) [self _schedulePump];
  if (_tornDown) return;
  [self drainEmittedEvents];
}

- (BOOL)_consumeRawPointerRelease {
  const BOOL handled = _rawPointerHandledRelease;
  _rawPointerHandledRelease = NO;
  return handled;
}

#if TARGET_OS_OSX
/// An AppKit trackpad pinch (`NSEventTypeMagnify`) or rotation (`NSEventTypeRotate`) sample as a
/// raw `Magnify` (`1 + magnification`) / `Rotate` (clockwise radians; AppKit reports
/// counter-clockwise degrees) sample at the cursor. A gesture that began over the surface is
/// followed to its end, even outside it; a terminal phase always ends it here.
- (BOOL)_forwardTrackpadEvent:(NSEvent *)event at:(NSPoint)p inside:(BOOL)inside {
  NvTrackpadPhase phase = NV_TRACKPAD_PHASE_BEGAN;
  switch (event.phase) {
    case NSEventPhaseBegan: phase = NV_TRACKPAD_PHASE_BEGAN; break;
    case NSEventPhaseChanged: phase = NV_TRACKPAD_PHASE_CHANGED; break;
    case NSEventPhaseEnded: phase = NV_TRACKPAD_PHASE_ENDED; break;
    case NSEventPhaseCancelled: phase = NV_TRACKPAD_PHASE_CANCELLED; break;
    default: return NO;
  }
  const bool magnify = event.type == NSEventTypeMagnify;
  const uint8_t bit = magnify ? 1u : 2u;
  if (phase != NV_TRACKPAD_PHASE_BEGAN && (_trackpadActive & bit) == 0u) return NO;
  if (phase == NV_TRACKPAD_PHASE_ENDED || phase == NV_TRACKPAD_PHASE_CANCELLED) {
    _trackpadActive = static_cast<uint8_t>(_trackpadActive & ~bit);
  }
  if (_reconciling || _tornDown || !_appAttached || (phase == NV_TRACKPAD_PHASE_BEGAN && !inside)) return NO;
  const float delta = magnify ? nv::host::trackpad_scale_from_delta(event.magnification)
                              : nv::host::trackpad_rad_from_ccw_degrees(event.rotation);
  const uint64_t tsUs = event.timestamp > 0.0 ? static_cast<uint64_t>(event.timestamp * 1e6) : 0u;
  uint32_t outcome = 0u;
  if (![self _dispatchTrackpadKind:magnify ? NV_INTERACTION_EVENT_MAGNIFY : NV_INTERACTION_EVENT_ROTATE
                             delta:delta
                             phase:phase
                             point:p
                             flags:nv::apple::modifier_flags(event.modifierFlags)
                       timestampUs:tsUs
                           outcome:&outcome]) {
    return NO;
  }
  if (phase == NV_TRACKPAD_PHASE_BEGAN) _trackpadActive |= bit;  // latched once the core took it
  _trackpadLastPoint = p;
  constexpr uint32_t kSwallow = NV_POINTER_OUTCOME_MODAL_BARRIER | NV_POINTER_OUTCOME_CLAIMED | NV_POINTER_OUTCOME_CONSUMED;
  return (outcome & kSwallow) != 0u ? YES : NO;
}

- (BOOL)_dispatchTrackpadKind:(NvInteractionEvent)kind
                        delta:(float)delta
                        phase:(NvTrackpadPhase)phase
                        point:(NSPoint)p
                        flags:(uint32_t)flags
                  timestampUs:(uint64_t)tsUs
                      outcome:(uint32_t *)outcome {
  _rawPointerEvents.clear();
  if (!_rawPointerEvents.push_trackpad_raw(_surfaceId, tsUs != 0u ? tsUs : nv::host::EventFactory::now_us(), kind,
                                           static_cast<float>(p.x), static_cast<float>(p.y), delta,
                                           static_cast<uint32_t>(phase), flags)) {
    return NO;
  }
  bool changed = false;
  if (![self _dispatchRawEvents:outcome changed:&changed] || _tornDown) return NO;
  [self _finishRawDispatch:changed outcome:*outcome];
  return !_tornDown;
}

- (void)_cancelTrackpadGestures {
  const uint8_t active = std::exchange(_trackpadActive, static_cast<uint8_t>(0u));
  if (active == 0u || _reconciling || _tornDown || !_appAttached) return;
  uint32_t outcome = 0u;
  if ((active & 1u) != 0u) {
    (void)[self _dispatchTrackpadKind:NV_INTERACTION_EVENT_MAGNIFY delta:1.0f phase:NV_TRACKPAD_PHASE_CANCELLED
                                point:_trackpadLastPoint flags:0u timestampUs:0u outcome:&outcome];
  }
  if ((active & 2u) != 0u && !_tornDown) {
    (void)[self _dispatchTrackpadKind:NV_INTERACTION_EVENT_ROTATE delta:0.0f phase:NV_TRACKPAD_PHASE_CANCELLED
                                point:_trackpadLastPoint flags:0u timestampUs:0u outcome:&outcome];
  }
}

- (BOOL)_forwardMouseEvent:(NSEvent *)event {
  NSView *root = [_adapter nvHostRootView];
  NvAppleOverlayContainerView *overlay = _reconciler.overlayContainerView;
  if (overlay == nil || event.window == nil) return NO;

  const BOOL inRootWindow = (event.window == root.window);
  std::optional<nv::apple::NativePopoverHit> popHit;
  if (!inRootWindow) {
    popHit = [_reconciler findNativePopoverForWindow:event.window];
    if (!popHit.has_value() || popHit->content_view == nil) return NO;
  }

  NSView *hitRoot = inRootWindow ? root : popHit->content_view;
  const NSPoint localPt = inRootWindow
                              ? [overlay convertPoint:event.locationInWindow fromView:nil]
                              : [popHit->content_view convertPoint:event.locationInWindow fromView:nil];
  const NSRect localBounds = inRootWindow ? overlay.bounds : popHit->content_view.bounds;
  const NSPoint p = inRootWindow
                        ? localPt
                        : NSMakePoint(popHit->origin_x + localPt.x, popHit->origin_y + localPt.y);

  const NSEventType t = event.type;
  if (t == NSEventTypeMagnify || t == NSEventTypeRotate) {
    return [self _forwardTrackpadEvent:event at:p inside:NSPointInRect(localPt, localBounds)];
  }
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
      if (NSPointInRect(localPt, localBounds)) return NO;
      kind = NV_INTERACTION_EVENT_POINTER_LEAVE;
      break;
    default:
      return NO;
  }
  const BOOL isDragOrUp =
      (t == NSEventTypeLeftMouseDragged || t == NSEventTypeRightMouseDragged || t == NSEventTypeOtherMouseDragged ||
       t == NSEventTypeLeftMouseUp || t == NSEventTypeRightMouseUp || t == NSEventTypeOtherMouseUp ||
       t == NSEventTypeMouseExited);
  if (!isDragOrUp && !NSPointInRect(localPt, localBounds)) return NO;

  // Suppress trigger-click bounce when `NSPopoverBehaviorTransient` just dismissed on this anchor.
  if (inRootWindow && t == NSEventTypeLeftMouseUp && _suppressPopoverClickUp) {
    _suppressPopoverClickUp = NO;
    return YES;
  }
  if (t == NSEventTypeLeftMouseDown) {
    _suppressPopoverClickUp = NO;
  }
  if (inRootWindow && t == NSEventTypeLeftMouseDown && root.superview != nil) {
    NSView *hit = [root hitTest:[root.superview convertPoint:event.locationInWindow fromView:nil]];
    for (NSView *v = hit; v != nil; v = v.superview) {
      const uint32_t nid = [_reconciler nodeIdForNativeView:v];
      if (nid != 0u && [_reconciler shouldSuppressPopoverAnchorClickForNodeId:nid]) {
        _suppressPopoverClickUp = YES;
        return YES;
      }
    }
  }

  // Dismiss any active window-shared text selection editor on mouse-down outside it (preserving
  // `keep_focus_on_press` toolbars and letting focusable views transition responder atomically).
  if ((t == NSEventTypeLeftMouseDown || t == NSEventTypeRightMouseDown || t == NSEventTypeOtherMouseDown) &&
      hitRoot.superview != nil && hitRoot.window != nil &&
      nv_apple_is_selection_editor(hitRoot.window.firstResponder)) {
    NSView *hit = [hitRoot hitTest:[hitRoot.superview convertPoint:event.locationInWindow fromView:nil]];
    const BOOL isSelectableTarget = [hit isKindOfClass:[NvAppleStaticTextView class]] &&
                                    ((NvAppleStaticTextView *)hit).nvSelectable &&
                                    ((NvAppleStaticTextView *)hit).stringValue.length > 0u;
    if (!isSelectableTarget && !nv_apple_is_selection_editor(hit) && ![hit acceptsFirstResponder]) {
      BOOL keepFocus = NO;
      for (NSView *v = hit; v != nil; v = v.superview) {
        if ([v isKindOfClass:[NvAppleContainerView class]] && ((NvAppleContainerView *)v).nvKeepFocusOnPress) {
          keepFocus = YES;
          break;
        }
      }
      if (!keepFocus) nv_apple_dismiss_selection_editor(hitRoot.window);
    }
  }
  // Latch native pointer ownership across LeftMouseDown -> LeftMouseDragged -> LeftMouseUp so
  // native drag gestures (sliders, selectable text) never send orphan move/up events to core.
  if (t == NSEventTypeLeftMouseDragged || t == NSEventTypeLeftMouseUp) {
    if (objc_getAssociatedObject(self, &kNvNativeDragOwnerKey) != nil) {
      if (t == NSEventTypeLeftMouseUp) {
        objc_setAssociatedObject(self, &kNvNativeDragOwnerKey, nil, OBJC_ASSOCIATION_ASSIGN);
      }
      return NO;
    }
  }
  if (t == NSEventTypeLeftMouseDown && hitRoot.superview != nil) {
    NSView *hit = [hitRoot hitTest:[hitRoot.superview convertPoint:event.locationInWindow fromView:nil]];
    const BOOL isPressableTextSelection =
        [hit isKindOfClass:[NvAppleStaticTextView class]] &&
        ((NvAppleStaticTextView *)hit).nvSelectable &&
        !((NvAppleStaticTextView *)hit).nvVisibilityHidden &&
        !((NvAppleStaticTextView *)hit).nvPointerEventsNone &&
        ((NvAppleStaticTextView *)hit).stringValue.length > 0u &&
        (event.clickCount >= 2 || (event.modifierFlags & NSEventModifierFlagControl) != 0u);
    if (nv::apple::owns_native_pointer(hit) || isPressableTextSelection) {
      if (inRootWindow && ![_reconciler topLayer].empty() && [self pressTopLayerAtPoint:p hitView:hit]) return YES;
      objc_setAssociatedObject(self, &kNvNativeDragOwnerKey, @YES, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
      return NO;
    }
    objc_setAssociatedObject(self, &kNvNativeDragOwnerKey, nil, OBJC_ASSOCIATION_ASSIGN);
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
#endif

@end
