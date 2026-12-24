#import <nv/apple/touch_scrubber.h>
#if !TARGET_OS_WATCH && !TARGET_OS_TV

#import <nv/apple/component_view_base.h>
#import <nv/apple/node_press.h>
#if !TARGET_OS_OSX
#import <UIKit/UIGestureRecognizerSubclass.h>
#endif

namespace nv::apple {
namespace {

#if TARGET_OS_OSX
bool is_enabled_button(NSView *v) { return [v isKindOfClass:[NSButton class]] && ((NSButton *)v).enabled; }
bool is_visible(NSView *v) { return !v.hidden && v.alphaValue > 0.01; }
NSView *hit_view(NSView *container, CGPoint point) {
  return [container hitTest:container.superview != nil ? [container convertPoint:point toView:container.superview] : point];
}
#else
bool is_enabled_button(UIView *v) { return [v isKindOfClass:[UIButton class]] && ((UIButton *)v).enabled; }
bool is_visible(UIView *v) { return !v.hidden && v.alpha > 0.01; }
UIView *hit_view(UIView *container, CGPoint point) { return [container hitTest:point withEvent:nil]; }
#endif

}  // namespace

uint32_t scrub_target_in_view(NvPlatformView *container, CGPoint point, NvAppleComponentHost *host) {
  if (container == nil || host == nil || !is_visible(container)) return 0u;
  for (NvPlatformView *cur = hit_view(container, point); cur != nil && cur != container; cur = cur.superview) {
    if (!is_enabled_button(cur) && !takes_node_presses(cur)) continue;
    uint32_t node = [host nodeIdForNativeView:cur];
    if (node == 0u && [cur isKindOfClass:[NvAppleContainerView class]]) node = ((NvAppleContainerView *)cur).nvNodeId;
    if (node != 0u) return node;
  }
  return 0u;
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
  if (self.onEnd != nil) self.onEnd();
}

- (void)_send:(NvInteractionEvent)kind touch:(nullable UITouch *)touch {
  const bool hits = kind == NV_INTERACTION_EVENT_POINTER_MOVE || kind == NV_INTERACTION_EVENT_POINTER_UP;
  const uint32_t node = hits && touch != nil && self.nodeUnderTouch != nil ? self.nodeUnderTouch(touch) : 0u;
  const bool pen = touch.type == UITouchTypePencil;
  (void)[self.nvHost dispatchScrub:kind
                            nodeId:node
                             point:touch != nil ? [touch locationInView:nil] : CGPointZero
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
