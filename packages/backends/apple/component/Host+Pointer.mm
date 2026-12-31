#import "HostInternal.h"
#if TARGET_OS_OSX
#import <nv/apple/component_view_base.h>
#import <nv/apple/mac_label_field.h>
#import <nv/apple/node_press.h>
#import <objc/runtime.h>
static char kNvNativeDragOwnerKey;
#endif
#import <nv/apple/support.h>
#import <nv/apple/top_layer.h>
#import <nv/apple/touch_scrubber.h>

#include <nv/host/owned_events.hpp>
#include <nv/host/trackpad.hpp>

#include <algorithm>
#include <utility>
#include <vector>

namespace {
constexpr uint32_t kPointerSwallow =
    NV_POINTER_OUTCOME_MODAL_BARRIER | NV_POINTER_OUTCOME_CLAIMED | NV_POINTER_OUTCOME_CONSUMED;
}  // namespace

#if !TARGET_OS_OSX
#import <UIKit/UIGestureRecognizerSubclass.h>

namespace {
/// A contact that is down. `touch` is an identity key only, never dereferenced.
struct LiveContact {
  const void *touch;
  uint32_t id;
  uint8_t type;
  /// A native control handles it, and core does not hear of it.
  bool is_native;
  CGPoint last;
};

static BOOL is_in_overlay_container(UIView *view) {
  for (UIView *v = view; v != nil; v = v.superview) {
    if ([v isKindOfClass:[NvAppleOverlayContainerView class]]) return YES;
  }
  return NO;
}

static CGPoint touch_surface_point(UITouch *touch, UIView *root, CGPoint originOffset) {
  const CGPoint local = [touch locationInView:root];
  if (is_in_overlay_container(touch.view)) return local;
  return CGPointMake(local.x + originOffset.x, local.y + originOffset.y);
}
}  // namespace

/// Forwards UIKit touch samples (`touchesBegan/Moved/Ended/Cancelled`) as untargeted `RAW_POINTER`
/// samples to core with OS `UITouch.timestamp` and force/pressure. Keeps the platform arena unless
/// core returns `MODAL_BARRIER | CLAIMED | CONSUMED`, in which case it claims the gesture so
/// enclosing `UIScrollView`s and native recognizers yield immediately. Every DOWN is balanced by
/// one UP or CANCEL: a contact UIKit stops reporting is cancelled in `reset`. A touch that a native
/// control handles itself only counts for the focus (`+PressFocus`) and is never claimed.
@interface NvAppleTopLayerPressRecognizer : UIGestureRecognizer
@property (nonatomic, weak) NvAppleComponentHost *nvHost;
@property (nonatomic, assign) CGPoint nvOriginOffset;
@end

@implementation NvAppleTopLayerPressRecognizer {
  std::vector<LiveContact> _contacts;
  BOOL _claimed;
}

- (uint32_t)_forwardTouches:(NSSet<UITouch *> *)touches
                       kind:(NvInteractionEvent)kind
                    buttons:(uint16_t)buttons
                     remove:(BOOL)remove {
  // Shared by every recognizer: a root and a presented sheet can hold contacts at the same time.
  static uint32_t lastContactId = 0u;
  NvAppleComponentHost *host = self.nvHost;
  UIView *root = self.view;
  if (host == nil || root == nil) return 0u;
  uint32_t agg = 0u;
  for (UITouch *touch in touches) {
    const void *key = (__bridge const void *)touch;
    auto it = std::find_if(_contacts.begin(), _contacts.end(), [key](const LiveContact &c) { return c.touch == key; });
    if (it == _contacts.end()) {
      if (kind != NV_INTERACTION_EVENT_POINTER_DOWN) continue;
      if (++lastContactId == 0u) lastContactId = 1u;
      const uint8_t type = touch.type == UITouchTypePencil ? NV_POINTER_TYPE_PEN : NV_POINTER_TYPE_TOUCH;
      it = _contacts.insert(_contacts.end(), LiveContact{key, lastContactId, type, [self _isNativeTouch:touch], CGPointZero});
    }
    it->last = touch_surface_point(touch, root, self.nvOriginOffset);
    const LiveContact contact = *it;
    if (remove) _contacts.erase(it);
    const float pressure =
        touch.maximumPossibleForce > 0.0 ? static_cast<float>(touch.force / touch.maximumPossibleForce) : 0.0f;
    const uint64_t tsUs = touch.timestamp > 0.0 ? static_cast<uint64_t>(touch.timestamp * 1e6) : 0u;
    if (contact.is_native) {
      [host _noteNativePointerKind:kind
                             point:contact.last
                            inView:touch.view
                         pointerId:contact.id
                       pointerType:contact.type
                       timestampUs:tsUs];
      continue;
    }
    agg |= [host _dispatchPointerRawKind:kind
                                   point:contact.last
                                  inView:touch.view
                               pointerId:contact.id
                             pointerType:contact.type
                                  button:0u
                                 buttons:buttons
                                pressure:pressure
                             timestampUs:tsUs];
  }
  return agg;
}

/// Whether the native control under `touch` handles it. A modal overlay in front of that control takes it away.
- (bool)_isNativeTouch:(UITouch *)touch {
  if (!nv::apple::owns_native_pointer(touch.view)) return false;
  NvAppleComponentHost *host = self.nvHost;
  const CGPoint point = touch_surface_point(touch, self.view, self.nvOriginOffset);
  return !(host.hasOpenTopLayerOverlay && [host pressTopLayerAtPoint:point hitView:touch.view]);
}

/// Core has taken a contact: UIKit cancels the touches of this recognizer everywhere else, except those of native controls.
- (void)_claimWithEvent:(UIEvent *)event {
  _claimed = YES; self.cancelsTouchesInView = YES;
  for (UITouch *touch in [event touchesForGestureRecognizer:self]) {
    const void *key = (__bridge const void *)touch;
    if (std::any_of(_contacts.begin(), _contacts.end(), [key](const LiveContact &c) { return c.touch == key && c.is_native; })) {
      [self ignoreTouch:touch forEvent:event];
    }
  }
  [self _cancelContactsWhere:[](const LiveContact &c) { return c.is_native; }];
}

- (void)touchesBegan:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
  [super touchesBegan:touches withEvent:event];
  const uint32_t outcome = [self _forwardTouches:touches kind:NV_INTERACTION_EVENT_POINTER_DOWN buttons:1u remove:NO];
  if (!_claimed && !_contacts.empty() && (outcome & kPointerSwallow) != 0u) {
    [self _claimWithEvent:event]; self.state = UIGestureRecognizerStateBegan;
  } else if (!_claimed) { self.cancelsTouchesInView = NO; }
}

- (void)touchesMoved:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
  [super touchesMoved:touches withEvent:event];
  const uint32_t outcome = [self _forwardTouches:touches kind:NV_INTERACTION_EVENT_POINTER_MOVE buttons:1u remove:NO];
  if (!_claimed && !_contacts.empty() && (outcome & kPointerSwallow) != 0u) {
    [self _claimWithEvent:event]; self.state = UIGestureRecognizerStateBegan;
  } else if (_claimed) { self.state = UIGestureRecognizerStateChanged; }
}

- (void)touchesEnded:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
  [super touchesEnded:touches withEvent:event];
  const uint32_t outcome = [self _forwardTouches:touches kind:NV_INTERACTION_EVENT_POINTER_UP buttons:0u remove:YES];
  if (!_claimed && (outcome & kPointerSwallow) != 0u) {
    [self _claimWithEvent:event];
    if (!_contacts.empty()) self.state = UIGestureRecognizerStateBegan;
  }
  if (_contacts.empty()) {
    self.state = _claimed ? UIGestureRecognizerStateEnded : UIGestureRecognizerStateFailed;
    if (!_claimed) self.cancelsTouchesInView = NO;
  }
}

- (void)touchesCancelled:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
  [super touchesCancelled:touches withEvent:event]; (void)event;
  (void)[self _forwardTouches:touches kind:NV_INTERACTION_EVENT_POINTER_CANCEL buttons:0u remove:YES];
  if (_contacts.empty()) {
    self.state = _claimed ? UIGestureRecognizerStateCancelled : UIGestureRecognizerStateFailed;
    if (!_claimed) self.cancelsTouchesInView = NO;
  }
}

/// When another recognizer wins while this one is still `Possible` (a scroll view pan, a sheet
/// drag), UIKit fails it straight into `reset` with no `touchesEnded` / `touchesCancelled`. Core
/// must still see those contacts end, or they stay its primary pointer and later taps are lost.
- (void)reset {
  [super reset];
  _claimed = NO; self.cancelsTouchesInView = NO;
  [self _cancelContacts];
}

- (void)_cancelContacts {
  [self _cancelContactsWhere:[](const LiveContact &) { return true; }];
}

- (void)_cancelContactsWhere:(bool (*)(const LiveContact &))is_over {
  for (auto it = _contacts.end(); (it = std::find_if(_contacts.begin(), _contacts.end(), is_over)) != _contacts.end();) {
    const LiveContact contact = *it;
    _contacts.erase(it);
    if (contact.is_native) {
      [self.nvHost _noteNativePointerKind:NV_INTERACTION_EVENT_POINTER_CANCEL
                                    point:contact.last
                                   inView:nil
                                pointerId:contact.id
                              pointerType:contact.type
                              timestampUs:0u];
      continue;
    }
    (void)[self.nvHost _dispatchPointerRawKind:NV_INTERACTION_EVENT_POINTER_CANCEL
                                         point:contact.last
                                        inView:nil
                                     pointerId:contact.id
                                   pointerType:contact.type
                                        button:0u
                                       buttons:0u
                                      pressure:0.0f
                                   timestampUs:0u];
  }
}
@end

void nv_apple_remove_top_layer_press(UIGestureRecognizer *recognizer) {
  if ([recognizer isKindOfClass:[NvAppleTopLayerPressRecognizer class]]) {
    [(NvAppleTopLayerPressRecognizer *)recognizer _cancelContacts];
  }
  [recognizer.view removeGestureRecognizer:recognizer];
}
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
                             inView:(nullable NvPlatformView *)view
                          pointerId:(uint32_t)pointerId
                        pointerType:(uint8_t)pointerType
                             button:(uint8_t)button
                            buttons:(uint16_t)buttons
                           pressure:(float)pressure
                        timestampUs:(uint64_t)timestampUs {
  if (_tornDown || !_appAttached) return 0u;
  if (_reconciling) {
    // Reconcile removed the touched view, so its contact ends mid-pass: core hears it right after.
    if (kind == NV_INTERACTION_EVENT_POINTER_UP || kind == NV_INTERACTION_EVENT_POINTER_CANCEL) {
      _pendingPointerCancels.push_back({point, pointerId, pointerType});
    }
    return 0u;
  }
  [self _drainPendingPointerCancels];
  if (_tornDown) return 0u;
  const uint64_t ts = timestampUs != 0u ? timestampUs : nv::host::EventFactory::now_us();
  const nv::host::FocusPress::Sample sample{static_cast<uint8_t>(kind), pointerId, pointerType, button,
                                            static_cast<float>(point.x), static_cast<float>(point.y), ts};
  return [self _dispatchFocusPress:sample inView:view send:^uint32_t {
    return [self _dispatchPointerSample:sample buttons:buttons pressure:pressure];
  }];
}

- (uint32_t)_dispatchPointerSample:(const nv::host::FocusPress::Sample &)sample
                           buttons:(uint16_t)buttons
                          pressure:(float)pressure {
  const auto kind = static_cast<NvInteractionEvent>(sample.event);
  _rawPointerEvents.clear();
  const uint32_t flags =
      (static_cast<uint32_t>(sample.button & 7u) << NV_EVENT_FLAG_BUTTON_SHIFT) & NV_EVENT_FLAG_BUTTON_MASK;
  NvPointerExt ext{};
  const NvPointerExt *extPtr = nullptr;
  if (pressure > 0.0f) {
    ext.pressure = std::clamp(pressure, 0.0f, 1.0f);
    extPtr = &ext;
  }
  if (!_rawPointerEvents.push_pointer_raw(_surfaceId, sample.timestamp_us, kind, sample.x, sample.y, sample.id, flags,
                                          buttons, sample.pointer_type, extPtr)) {
    return 0u;
  }
  bool changed = false;
  uint32_t outcome = 0u;
  if (![self _dispatchRawEvents:&outcome changed:&changed]) return 0u;
  if (_tornDown) return outcome;
#if TARGET_OS_OSX
  const BOOL suppressNodePress =
      (outcome & NV_POINTER_OUTCOME_PRESSED) != 0u && (outcome & kPointerSwallow) == 0u;
#else
  // On UIKit, child UITapGestureRecognizers still run in the same event turn when a PointerDown
  // set_pointer_capture settles CLAIMED|PRESSED on touchesEnded; suppress _handleNodeTap:.
  const BOOL suppressNodePress = (outcome & (NV_POINTER_OUTCOME_PRESSED | kPointerSwallow)) != 0u;
#endif
  if (kind == NV_INTERACTION_EVENT_POINTER_UP && sample.button == 0u && suppressNodePress) {
    _rawPointerHandledRelease = YES;
    const uint64_t gen = ++_rawReleaseGen;
    __weak NvAppleComponentHost *weakSelf = self;
    dispatch_async(dispatch_get_main_queue(), ^{
      NvAppleComponentHost *h = weakSelf;
      if (h != nil && h->_rawReleaseGen == gen) h->_rawPointerHandledRelease = NO;
    });
  } else if (kind == NV_INTERACTION_EVENT_POINTER_DOWN) {
    _rawPointerHandledRelease = NO;
  }
  [self _finishRawDispatch:changed outcome:outcome];
  // An overlay that the press closes gives the focus back to its opener. The press moves it on from there.
  if (changed && kind == NV_INTERACTION_EVENT_POINTER_DOWN && !_tornDown && self.hasOpenTopLayerOverlay) [self renderFrame];
  return outcome;
}

- (void)_drainPendingPointerCancels {
  while (!_pendingPointerCancels.empty() && !_reconciling && !_tornDown) {
    const nv::apple::PendingPointerCancel c = _pendingPointerCancels.back();
    _pendingPointerCancels.pop_back();
    (void)[self _dispatchPointerRawKind:NV_INTERACTION_EVENT_POINTER_CANCEL point:c.point inView:nil pointerId:c.pointer_id
                            pointerType:c.pointer_type button:0u buttons:0u pressure:0.0f timestampUs:0u];
  }
}

- (BOOL)_dispatchRawEvents:(uint32_t *)outcome changed:(bool *)changed {
  uint32_t disposition = NV_INPUT_DISPOSITION_PASS_THROUGH;
  return _session.dispatch_events_ex(_rawPointerEvents.batch(), changed, &disposition, outcome) == NV_RUNTIME_OK;
}

- (void)_finishRawDispatch:(bool)changed outcome:(uint32_t)outcome {
  nv::apple::perform_scrub_haptics(outcome);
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
  return (outcome & kPointerSwallow) != 0u ? YES : NO;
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
  const BOOL isDown = t == NSEventTypeLeftMouseDown || t == NSEventTypeRightMouseDown || t == NSEventTypeOtherMouseDown;
  NSView *hit = isDown && hitRoot.superview != nil
                    ? [hitRoot hitTest:[hitRoot.superview convertPoint:event.locationInWindow fromView:nil]]
                    : nil;
  if (inRootWindow && t == NSEventTypeLeftMouseDown) {
    int hops = 0;
    for (NSView *v = hit; v != nil && hops < 512; v = nv::apple::logical_parent_view(v) ?: v.superview, ++hops) {
      const uint32_t nid = [_reconciler nodeIdForNativeView:v];
      if (nid != 0u && [_reconciler shouldSuppressPopoverAnchorClickForNodeId:nid]) {
        _suppressPopoverClickUp = YES;
        return YES;
      }
    }
  }

  // Dismiss any active window-shared text selection editor on mouse-down outside it.
  if (isDown && hitRoot.superview != nil) (void)nv_apple_maybe_dismiss_selection_editor_for_hit(hitRoot.window, hit);
  const uint64_t tsUs = event.timestamp > 0.0 ? static_cast<uint64_t>(event.timestamp * 1e6) : 0u;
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
      [self _noteNativePointerKind:kind point:p inView:hit pointerId:1u pointerType:NV_POINTER_TYPE_MOUSE timestampUs:tsUs];
      return NO;
    }
    objc_setAssociatedObject(self, &kNvNativeDragOwnerKey, nil, OBJC_ASSOCIATION_ASSIGN);
  }
  if (kind == NV_INTERACTION_EVENT_POINTER_DOWN) { _mouseButtonsMask |= nv::host::w3c_button_bit(button); }
  else if (kind == NV_INTERACTION_EVENT_POINTER_UP) { _mouseButtonsMask &= static_cast<uint16_t>(~nv::host::w3c_button_bit(button)); }
  const BOOL hasPressure = (t != NSEventTypeMouseMoved && t != NSEventTypeMouseExited);
  const float pressure = hasPressure ? event.pressure : 0.0f;
  const uint32_t outcome = [self _dispatchPointerRawKind:kind
                                                   point:p
                                                  inView:hit
                                               pointerId:1u
                                             pointerType:NV_POINTER_TYPE_MOUSE
                                                  button:button
                                                 buttons:_mouseButtonsMask
                                                pressure:pressure
                                             timestampUs:tsUs];
  return (outcome & kPointerSwallow) != 0u ? YES : NO;
}
#endif

@end
