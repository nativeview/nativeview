#import <nv/apple/touch_scrubber.h>
#if !TARGET_OS_WATCH && !TARGET_OS_TV

#import <nv/apple/component_view_base.h>
#import <nv/apple/node_press.h>
#if !TARGET_OS_OSX
#import <UIKit/UIGestureRecognizerSubclass.h>
#endif

#include <algorithm>
#include <cmath>

extern "C" float nv_apple_scrub_slider_fraction(float local_x, float width, bool is_rtl) {
  if (!std::isfinite(local_x) || !std::isfinite(width) || width <= 0.0f) return 0.0f;
  const float raw = std::clamp(local_x / width, 0.0f, 1.0f);
  return is_rtl ? (1.0f - raw) : raw;
}

extern "C" bool nv_apple_scrub_exceeds_slop(float dx, float dy) {
  return std::isfinite(dx) && std::isfinite(dy) &&
         (dx * dx + dy * dy) >= (nv::apple::kScrubSlopPx * nv::apple::kScrubSlopPx);
}

namespace nv::apple {
namespace {

#if TARGET_OS_OSX
bool is_visible(NSView *v) { return !v.hidden && v.alphaValue > 0.01; }
NSView *hit_view(NSView *container, CGPoint point) {
  return [container hitTest:container.superview != nil ? [container convertPoint:point toView:container.superview] : point];
}
bool is_enabled_control(NSView *v) {
  if (v == nil || !is_visible(v) || ![v isKindOfClass:[NSControl class]]) return false;
  NSControl *ctrl = (NSControl *)v;
  if (!ctrl.enabled || [v isKindOfClass:[NSTextField class]]) return false;
  if ([v isKindOfClass:[NSButton class]] || [v isKindOfClass:[NSSlider class]] ||
      [v isKindOfClass:[NSSegmentedControl class]] || [v isKindOfClass:[NSStepper class]]) {
    return true;
  }
  if (@available(macOS 10.15, *)) {
    if ([v isKindOfClass:[NSSwitch class]]) return true;
  }
  return false;
}
void set_control_highlighted(NSView *v, BOOL highlighted) {
  if ([v isKindOfClass:[NSControl class]]) {
    NSCell *cell = ((NSControl *)v).cell;
    if (cell != nil) { cell.highlighted = highlighted; [v setNeedsDisplay:YES]; }
  }
}
void apply_slider_scrub(NSSlider *slider, NSPoint localPt, bool isCommit) {
  const double minV = slider.minValue, maxV = slider.maxValue;
  if (!std::isfinite(minV) || !std::isfinite(maxV) || maxV <= minV) return;
  const bool rtl = slider.userInterfaceLayoutDirection == NSUserInterfaceLayoutDirectionRightToLeft;
  const float frac = nv_apple_scrub_slider_fraction(
      static_cast<float>(localPt.x), static_cast<float>(slider.bounds.size.width), rtl);
  double nextVal = minV + (maxV - minV) * static_cast<double>(frac);
  if (slider.allowsTickMarkValuesOnly && slider.numberOfTickMarks > 0) {
    double best = [slider tickMarkValueAtIndex:0], bestDist = std::fabs(nextVal - best);
    for (NSInteger i = 1; i < slider.numberOfTickMarks; ++i) {
      const double tv = [slider tickMarkValueAtIndex:i], d = std::fabs(nextVal - tv);
      if (d < bestDist) { best = tv; bestDist = d; }
    }
    nextVal = best;
  }
  const bool changed = std::fabs(nextVal - slider.doubleValue) > 1e-4;
  if (changed) slider.doubleValue = nextVal;
  if (isCommit || (changed && slider.isContinuous)) [slider sendAction:slider.action to:slider.target];
}
bool commit_native_control(NSView *v, NSPoint localPt) {
  if (@available(macOS 10.15, *)) {
    if ([v isKindOfClass:[NSSwitch class]]) {
      NSSwitch *sw = (NSSwitch *)v;
      sw.state = (sw.state == NSControlStateValueOn) ? NSControlStateValueOff : NSControlStateValueOn;
      [sw sendAction:sw.action to:sw.target];
      return true;
    }
  }
  if ([v isKindOfClass:[NSSlider class]]) {
    apply_slider_scrub((NSSlider *)v, localPt, true);
    return true;
  }
  if ([v isKindOfClass:[NSSegmentedControl class]]) {
    NSSegmentedControl *seg = (NSSegmentedControl *)v;
    const NSInteger count = seg.segmentCount;
    if (count > 0 && seg.bounds.size.width > 0.0) {
      const bool rtl = seg.userInterfaceLayoutDirection == NSUserInterfaceLayoutDirectionRightToLeft;
      const float frac = nv_apple_scrub_slider_fraction(
          static_cast<float>(localPt.x), static_cast<float>(seg.bounds.size.width), rtl);
      const NSInteger idx = std::clamp<NSInteger>(static_cast<NSInteger>(frac * count), 0, count - 1);
      if ([seg isEnabledForSegment:idx]) { seg.selectedSegment = idx; [seg sendAction:seg.action to:seg.target]; return true; }
    }
    return false;
  }
  if ([v isKindOfClass:[NSStepper class]]) {
    NSStepper *st = (NSStepper *)v;
    const double minV = st.minValue, maxV = st.maxValue, inc = st.increment;
    if (!std::isfinite(minV) || !std::isfinite(maxV) || !std::isfinite(inc) || maxV < minV) return false;
    const bool upper = st.isFlipped ? (localPt.y < st.bounds.size.height * 0.5) : (localPt.y >= st.bounds.size.height * 0.5);
    double next = st.doubleValue + (upper ? inc : -inc);
    if (st.valueWraps) { if (next > maxV) next = minV; else if (next < minV) next = maxV; }
    else next = std::clamp(next, minV, maxV);
    st.doubleValue = next;
    [st sendAction:st.action to:st.target];
    return true;
  }
  if ([v isKindOfClass:[NSButton class]]) {
    [(NSButton *)v performClick:nil];
    return true;
  }
  return false;
}
#else
bool is_visible(UIView *v) { return !v.hidden && v.alpha > 0.01; }
UIView *hit_view(UIView *container, CGPoint point) { return [container hitTest:point withEvent:nil]; }
bool is_enabled_control(UIView *v) {
  if (v == nil || !is_visible(v) || ![v isKindOfClass:[UIControl class]]) return false;
  UIControl *ctrl = (UIControl *)v;
  if (!ctrl.enabled || [v isKindOfClass:[UITextField class]]) return false;
  return [v isKindOfClass:[UIButton class]] || [v isKindOfClass:[UISwitch class]] ||
         [v isKindOfClass:[UISlider class]] || [v isKindOfClass:[UISegmentedControl class]] ||
         [v isKindOfClass:[UIStepper class]];
}
void set_control_highlighted(UIView *v, BOOL highlighted) {
  if ([v isKindOfClass:[UIControl class]]) ((UIControl *)v).highlighted = highlighted;
}
void apply_slider_scrub(UISlider *slider, CGPoint localPt, bool isCommit) {
  const float minV = slider.minimumValue, maxV = slider.maximumValue;
  if (!std::isfinite(minV) || !std::isfinite(maxV) || maxV <= minV) return;
  const bool rtl = slider.effectiveUserInterfaceLayoutDirection == UIUserInterfaceLayoutDirectionRightToLeft;
  const float frac = nv_apple_scrub_slider_fraction(
      static_cast<float>(localPt.x), static_cast<float>(slider.bounds.size.width), rtl);
  const float nextVal = minV + (maxV - minV) * frac;
  const bool changed = std::fabs(nextVal - slider.value) > 1e-4f;
  if (changed) [slider setValue:nextVal animated:NO];
  if (isCommit ? (changed || !slider.isContinuous) : (changed && slider.isContinuous)) {
    [slider sendActionsForControlEvents:UIControlEventValueChanged];
  }
}
bool commit_native_control(UIView *v, CGPoint localPt) {
  if ([v isKindOfClass:[UISwitch class]]) {
    UISwitch *sw = (UISwitch *)v;
    [sw setOn:!sw.isOn animated:!UIAccessibilityIsReduceMotionEnabled()];
    [sw sendActionsForControlEvents:UIControlEventValueChanged];
    return true;
  }
  if ([v isKindOfClass:[UISlider class]]) {
    UISlider *slider = (UISlider *)v;
    apply_slider_scrub(slider, localPt, true);
    [slider sendActionsForControlEvents:UIControlEventTouchUpInside];
    return true;
  }
  if ([v isKindOfClass:[UISegmentedControl class]]) {
    UISegmentedControl *seg = (UISegmentedControl *)v;
    const NSInteger count = static_cast<NSInteger>(seg.numberOfSegments);
    if (count > 0 && seg.bounds.size.width > 0.0) {
      const bool rtl = seg.effectiveUserInterfaceLayoutDirection == UIUserInterfaceLayoutDirectionRightToLeft;
      const float frac = nv_apple_scrub_slider_fraction(
          static_cast<float>(localPt.x), static_cast<float>(seg.bounds.size.width), rtl);
      const NSInteger idx = std::clamp<NSInteger>(static_cast<NSInteger>(frac * count), 0, count - 1);
      if ([seg isEnabledForSegmentAtIndex:static_cast<NSUInteger>(idx)]) {
        seg.selectedSegmentIndex = idx;
        [seg sendActionsForControlEvents:UIControlEventValueChanged];
        return true;
      }
    }
    return false;
  }
  if ([v isKindOfClass:[UIStepper class]]) {
    UIStepper *st = (UIStepper *)v;
    const double minV = st.minimumValue, maxV = st.maximumValue, step = st.stepValue;
    if (!std::isfinite(minV) || !std::isfinite(maxV) || !std::isfinite(step) || maxV < minV) return false;
    const bool rtl = st.effectiveUserInterfaceLayoutDirection == UIUserInterfaceLayoutDirectionRightToLeft;
    const bool rightHalf = localPt.x >= st.bounds.size.width * 0.5;
    const bool increment = rtl ? !rightHalf : rightHalf;
    double next = st.value + (increment ? step : -step);
    if (st.wraps) { if (next > maxV) next = minV; else if (next < minV) next = maxV; }
    else next = std::clamp(next, minV, maxV);
    st.value = next;
    [st sendActionsForControlEvents:UIControlEventValueChanged];
    return true;
  }
  return false;
}
#endif

NvPlatformView *_Nullable hit_scrub_control(NvPlatformView *_Nullable container, CGPoint point) {
  if (container == nil || !is_visible(container)) return nil;
  for (NvPlatformView *cur = hit_view(container, point); cur != nil && cur != container; cur = cur.superview) {
    if (is_enabled_control(cur)) return cur;
  }
  return nil;
}

}  // namespace

bool is_scrub_control(NvPlatformView *_Nullable view) { return is_enabled_control(view); }

uint32_t scrub_target_in_view(NvPlatformView *container, CGPoint point, NvAppleComponentHost *host) {
  if (container == nil || host == nil || !is_visible(container)) return 0u;
  for (NvPlatformView *cur = hit_view(container, point); cur != nil && cur != container; cur = cur.superview) {
    if (!is_enabled_control(cur) && !takes_node_presses(cur)) continue;
    uint32_t node = [host nodeIdForNativeView:cur];
    if (node == 0u && [cur isKindOfClass:[NvAppleContainerView class]]) node = ((NvAppleContainerView *)cur).nvNodeId;
    if (node != 0u) return node;
  }
  return 0u;
}

bool scrub_drive_native_control(NvPlatformView *_Nullable container, CGPoint point,
                                NvInteractionEvent kind,
                                NvPlatformView *_Nullable __strong *_Nonnull active_control) {
  if (active_control == nullptr) return false;
  NvPlatformView *prev = *active_control;
  if (kind == NV_INTERACTION_EVENT_POINTER_CANCEL || container == nil) {
    if (prev != nil) set_control_highlighted(prev, NO);
    *active_control = nil;
    return false;
  }
  NvPlatformView *hit = hit_scrub_control(container, point);
  if (prev != nil && prev != hit) set_control_highlighted(prev, NO);
  if (kind == NV_INTERACTION_EVENT_POINTER_MOVE) {
    *active_control = hit;
    if (hit != nil) {
      set_control_highlighted(hit, YES);
#if TARGET_OS_OSX
      if ([hit isKindOfClass:[NSSlider class]]) apply_slider_scrub((NSSlider *)hit, [hit convertPoint:point fromView:container], false);
#else
      if ([hit isKindOfClass:[UISlider class]]) apply_slider_scrub((UISlider *)hit, [hit convertPoint:point fromView:container], false);
#endif
    }
    return false;
  }
  if (kind == NV_INTERACTION_EVENT_POINTER_UP) {
    *active_control = nil;
    if (hit != nil) {
      set_control_highlighted(hit, NO);
      return commit_native_control(hit, [hit convertPoint:point fromView:container]);
    }
  }
  return false;
}

extern "C" bool nv_apple_is_scrub_control(const void *view_ptr) {
  if (view_ptr == nullptr) return false;
  return is_scrub_control((__bridge NvPlatformView *)view_ptr);
}

void perform_scrub_haptics(uint32_t outcome) {
  const bool selection = (outcome & NV_POINTER_OUTCOME_HAPTIC_SELECTION) != 0u;
  const bool impact = (outcome & NV_POINTER_OUTCOME_HAPTIC_IMPACT) != 0u;
  if (!selection && !impact) return;
#if TARGET_OS_OSX
  [NSHapticFeedbackManager.defaultPerformer
      performFeedbackPattern:selection ? NSHapticFeedbackPatternAlignment : NSHapticFeedbackPatternLevelChange
             performanceTime:NSHapticFeedbackPerformanceTimeNow];
#elif TARGET_OS_IOS
  static UISelectionFeedbackGenerator *const ticks = [[UISelectionFeedbackGenerator alloc] init];
  static UIImpactFeedbackGenerator *const taps = [[UIImpactFeedbackGenerator alloc] initWithStyle:UIImpactFeedbackStyleLight];
  if (impact) {
    [taps impactOccurred];
    return;
  }
  [ticks selectionChanged];
  // A target is under the finger: the next event is another one, or its activation.
  [ticks prepare];
  [taps prepare];
#endif
}

}  // namespace nv::apple

#if !TARGET_OS_OSX

@interface NvAppleTouchScrubber ()
- (void)_took:(NSSet<UITouch *> *)touches;
- (void)_moved:(NSSet<UITouch *> *)touches;
- (void)_ended:(NSSet<UITouch *> *)touches with:(NvInteractionEvent)kind;
@end

/// Follows the held touch on its window. Once the finger moves, UIKit re-targets the same
/// `UITouch` to the container of the context menu it presents: this window recognizer sees it
/// begin there, then the one on the trigger sees it cancelled. Touches on the open menu (a second
/// finger) only ever arrive here.
@interface NvAppleTouchFollower : UIGestureRecognizer <UIGestureRecognizerDelegate>
@property (nonatomic, weak, nullable) NvAppleTouchScrubber *owner;
@end

/// Sees every touch, claims none.
static void observe_only(UIGestureRecognizer<UIGestureRecognizerDelegate> *recognizer) {
  recognizer.cancelsTouchesInView = NO;
  recognizer.delaysTouchesBegan = NO;
  recognizer.delaysTouchesEnded = NO;
  recognizer.delegate = recognizer;
}

@implementation NvAppleTouchFollower
- (void)touchesBegan:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
  [super touchesBegan:touches withEvent:event];
  [self.owner _took:touches];
}
- (void)touchesMoved:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
  [super touchesMoved:touches withEvent:event];
  [self.owner _moved:touches];
}
- (void)touchesEnded:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
  [super touchesEnded:touches withEvent:event];
  [self.owner _ended:touches with:NV_INTERACTION_EVENT_POINTER_UP];
}
- (void)touchesCancelled:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
  [super touchesCancelled:touches withEvent:event];
  [self.owner _ended:touches with:NV_INTERACTION_EVENT_POINTER_CANCEL];
}
- (BOOL)canPreventGestureRecognizer:(UIGestureRecognizer *)other { (void)other; return NO; }
- (BOOL)canBePreventedByGestureRecognizer:(UIGestureRecognizer *)other { (void)other; return NO; }
- (BOOL)gestureRecognizer:(UIGestureRecognizer *)a
    shouldRecognizeSimultaneouslyWithGestureRecognizer:(UIGestureRecognizer *)b {
  (void)a; (void)b;
  return YES;
}
@end

@implementation NvAppleTouchScrubber {
  __weak UITouch *_touch;
  BOOL _scrubbing;
  CGPoint _scrubOrigin;
  BOOL _scrubEngaged;
  NvAppleTouchFollower *_follower;
  /// The follower has the touch: what happens to it on the trigger no longer counts.
  BOOL _handedOver;
  /// The trigger lost the touch; whether it ended or moved on shows by the end of the event.
  BOOL _lost;
}

- (instancetype)initWithHost:(nullable NvAppleComponentHost *)host {
  if ((self = [super initWithTarget:nil action:nil])) {
    _nvHost = host;
    observe_only(self);
  }
  return self;
}

- (void)dealloc { [_follower.view removeGestureRecognizer:_follower]; }

- (void)beginScrub {
  UITouch *touch = _touch;
  if (touch == nil || _scrubbing) return;
  _scrubbing = YES;
  _scrubOrigin = [touch locationInView:nil];
  _scrubEngaged = NO;
  [self _send:NV_INTERACTION_EVENT_POINTER_DOWN touch:touch];
}

- (void)resample {
  if (UITouch *touch = _touch; touch != nil && _scrubbing) [self _send:NV_INTERACTION_EVENT_POINTER_MOVE touch:touch];
}

/// Also what a second finger does: the first one stays down, but activates nothing any more.
- (void)cancelScrub { [self _finish:NV_INTERACTION_EVENT_POINTER_CANCEL touch:_touch]; }

/// Ends the scrub with `kind`. Clears the state first: activation may close the menu.
- (void)_finish:(NvInteractionEvent)kind touch:(nullable UITouch *)touch {
  if (!_scrubbing) return;
  _scrubbing = NO;
  [self _send:kind touch:touch];
  _scrubEngaged = NO;
  if (self.onEnd != nil) self.onEnd();
}

- (void)_send:(NvInteractionEvent)kind touch:(nullable UITouch *)touch {
  const CGPoint pt = touch != nil ? [touch locationInView:nil] : CGPointZero;
  const bool hits = kind == NV_INTERACTION_EVENT_POINTER_MOVE || kind == NV_INTERACTION_EVENT_POINTER_UP;
  if (hits && touch != nil && !_scrubEngaged &&
      nv_apple_scrub_exceeds_slop(static_cast<float>(pt.x - _scrubOrigin.x), static_cast<float>(pt.y - _scrubOrigin.y))) {
    _scrubEngaged = YES;
  }
  BOOL nativeCommitted = NO;
  if (self.driveControlAtTouch != nil) {
    if (kind == NV_INTERACTION_EVENT_POINTER_CANCEL) (void)self.driveControlAtTouch(nil, kind);
    else if (hits && _scrubEngaged && touch != nil) nativeCommitted = self.driveControlAtTouch(touch, kind);
  }
  const uint32_t node = (hits && !nativeCommitted && touch != nil && self.nodeUnderTouch != nil) ? self.nodeUnderTouch(touch) : 0u;
  const bool pen = touch.type == UITouchTypePencil;
  (void)[self.nvHost dispatchScrub:kind
                            nodeId:node
                             point:pt
                         pointerId:1u
                       pointerType:pen ? NV_POINTER_TYPE_PEN : NV_POINTER_TYPE_TOUCH
                         timestamp:touch.timestamp];
}

/// Tracks `touch` from its start: UIKit may re-target it before the menu says that it opens.
- (void)_hold:(UITouch *)touch {
  [self _letGo];
  _touch = touch;
  UIWindow *window = touch.window;
  if (window == nil) return;
  _follower = [[NvAppleTouchFollower alloc] initWithTarget:nil action:nil];
  _follower.owner = self;
  observe_only(_follower);
  [window addGestureRecognizer:_follower];
}

- (void)_letGo {
  _touch = nil;
  _handedOver = _lost = NO;
  [_follower.view removeGestureRecognizer:_follower];
  _follower = nil;
}

/// Touches began on the window.
- (void)_took:(NSSet<UITouch *> *)touches {
  UITouch *touch = _touch;
  if (touch != nil && [touches containsObject:touch]) {
    _handedOver = YES;
  } else {
    [self cancelScrub];
  }
}

- (void)_moved:(NSSet<UITouch *> *)touches {
  if (_touch != nil && [touches containsObject:_touch]) [self resample];
}

- (void)_ended:(NSSet<UITouch *> *)touches with:(NvInteractionEvent)kind {
  UITouch *touch = _touch;
  if (touch != nil && ![touches containsObject:touch]) return;
  // Before the activation: it may close the menu.
  [self _letGo];
  [self _finish:kind touch:touch];
}

- (void)touchesBegan:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
  [super touchesBegan:touches withEvent:event];
  if (_touch == nil) [self _hold:touches.anyObject];
  else [self cancelScrub];
}

- (void)touchesMoved:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
  [super touchesMoved:touches withEvent:event];
  if (!_handedOver) [self _moved:touches];
}

- (void)touchesEnded:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
  [super touchesEnded:touches withEvent:event];
  [self _left:touches with:NV_INTERACTION_EVENT_POINTER_UP];
}

- (void)touchesCancelled:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
  [super touchesCancelled:touches withEvent:event];
  [self _left:touches with:NV_INTERACTION_EVENT_POINTER_CANCEL];
}

/// Touches left the trigger. UIKit cancels a touch here as it re-targets it, before or after it
/// begins on the window.
- (void)_left:(NSSet<UITouch *> *)touches with:(NvInteractionEvent)kind {
  if (_touch != nil && ![touches containsObject:_touch]) return;
  if (kind == NV_INTERACTION_EVENT_POINTER_CANCEL && _scrubbing && !_handedOver) {
    _lost = YES;
    __weak NvAppleTouchScrubber *weakSelf = self;
    dispatch_async(dispatch_get_main_queue(), ^{ [weakSelf _settleLost]; });
  } else if (!_handedOver) {
    [self _ended:touches with:kind];
  }
  self.state = UIGestureRecognizerStateFailed;
}

- (void)_settleLost {
  if (!_lost || _handedOver) return;
  UITouch *touch = _touch;
  [self _letGo];
  [self _finish:NV_INTERACTION_EVENT_POINTER_CANCEL touch:touch];
}

- (void)reset {
  [super reset];
  if (_handedOver || _lost) return;
  [self cancelScrub];
  [self _letGo];
}

- (BOOL)canPreventGestureRecognizer:(UIGestureRecognizer *)other { (void)other; return NO; }
- (BOOL)canBePreventedByGestureRecognizer:(UIGestureRecognizer *)other { (void)other; return NO; }
- (BOOL)gestureRecognizer:(UIGestureRecognizer *)a
    shouldRecognizeSimultaneouslyWithGestureRecognizer:(UIGestureRecognizer *)b {
  (void)a; (void)b;
  return YES;
}
@end

#endif
#endif
