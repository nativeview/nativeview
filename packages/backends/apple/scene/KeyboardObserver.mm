#import <nv/apple/keyboard_observer.h>
#import <nv/apple/component_host.h>

#include <algorithm>
#include <cmath>

namespace nv::apple {

bool push_window_record(NvAppleComponentHost *host, uint32_t event_id, const void *record, size_t length) noexcept {
  return [host pushHostEvent:event_id
                   serviceId:NV_SERVICE_WINDOW
                       bytes:static_cast<const uint8_t *>(record)
                      length:length];
}

bool keyboard_is_docked(CGRect keyboard_on_screen, CGRect screen_bounds) noexcept {
  // A docked keyboard spans the screen, also when the app has only a part of it (Split View).
  return CGRectGetWidth(keyboard_on_screen) >= CGRectGetWidth(screen_bounds) * 0.75 &&
         CGRectGetMaxY(keyboard_on_screen) >= CGRectGetMaxY(screen_bounds) - 2.0;
}

NvKeyboardInsets keyboard_insets(CGRect view_bounds, CGRect keyboard, double animation_duration_s) noexcept {
  const double ms = std::round(animation_duration_s * 1000.0);
  NvKeyboardInsets out{
      .height = 0.0f,
      .animation_duration_ms = ms > 0.0 ? static_cast<uint16_t>(std::min(ms, 65535.0)) : uint16_t{0},
      .flags = NV_KEYBOARD_INSET_FLAG_INTERACTIVE_DISMISS,
  };
  const CGRect covered = CGRectIntersection(view_bounds, keyboard);
  const CGFloat height = CGRectIsEmpty(covered) ? 0.0 : CGRectGetMaxY(view_bounds) - CGRectGetMinY(covered);
  if (height > 0.5) {
    out.height = static_cast<float>(height);
    out.flags |= NV_KEYBOARD_INSET_FLAG_VISIBLE;
  }
  return out;
}

}  // namespace nv::apple

#if !TARGET_OS_OSX

#if !TARGET_OS_TV
#import <QuartzCore/QuartzCore.h>

@interface NvAppleKeyboardObserver ()
- (void)_onDisplayLinkTick:(CADisplayLink *)link;
@end

/// Weak-target proxy breaking the `CADisplayLink` retain cycle.
@interface NvKeyboardDisplayLinkProxy : NSObject
- (instancetype)initWithTarget:(NvAppleKeyboardObserver *)target;
- (void)onTick:(CADisplayLink *)link;
@end

@implementation NvKeyboardDisplayLinkProxy {
  __weak NvAppleKeyboardObserver *_target;
}
- (instancetype)initWithTarget:(NvAppleKeyboardObserver *)target {
  if ((self = [super init])) _target = target;
  return self;
}
- (void)onTick:(CADisplayLink *)link {
  NvAppleKeyboardObserver *target = _target;
  if (target == nil) { [link invalidate]; return; }
  [target _onDisplayLinkTick:link];
}
@end
#endif

@implementation NvAppleKeyboardObserver {
#if !TARGET_OS_TV
  __weak UIView *_view;
  CADisplayLink *_displayLink;
  CFTimeInterval _trackingDeadline;
  bool _showInFlight, _hideInFlight, _interactiveGuideActive, _interactiveDragActive;
  /// Height the runtime knows (`0`: hidden, also before the first notification).
  float _keyboardHeight;
  nv::apple::WindowRecordSlot<NvKeyboardInsets> _keyboard;
#endif
  __weak NvAppleComponentHost *_host;
  bool _invalidated;
  nv::apple::WindowRecordSlot<NvSafeAreaInsets> _safeArea;
  nv::apple::WindowRecordSlot<NvDisplayCutoutReport> _cutout;
}

- (instancetype)initWithView:(UIView *)view host:(NvAppleComponentHost *)host {
  if ((self = [super init])) {
    _host = host;
#if !TARGET_OS_TV
    _view = view;
    if (@available(iOS 15.0, *)) view.keyboardLayoutGuide.followsUndockedKeyboard = NO;
    NSNotificationCenter *nc = [NSNotificationCenter defaultCenter];
    for (NSNotificationName n in @[
           UIKeyboardWillShowNotification, UIKeyboardDidShowNotification,
           UIKeyboardWillChangeFrameNotification, UIKeyboardDidChangeFrameNotification]) {
      [nc addObserver:self selector:@selector(_handleKeyboardNotification:) name:n object:nil];
    }
    for (NSNotificationName n in @[UIKeyboardWillHideNotification, UIKeyboardDidHideNotification]) {
      [nc addObserver:self selector:@selector(_handleKeyboardHideNotification:) name:n object:nil];
    }
#else
    (void)view;
#endif
  }
  return self;
}

- (void)dealloc { [self invalidate]; }

- (void)invalidate {
  if (_invalidated) return;
  _invalidated = true;
#if !TARGET_OS_TV
  [self _stopDisplayLink];
#endif
  [[NSNotificationCenter defaultCenter] removeObserver:self];
}

#if !TARGET_OS_TV
- (void)_startDisplayLinkForDuration:(double)durationSec {
  if (_invalidated) return;
  const CFTimeInterval now = CACurrentMediaTime();
  const double span = (std::isfinite(durationSec) && durationSec > 0.0) ? (durationSec + 0.12) : 0.35;
  _trackingDeadline = std::max(_trackingDeadline, now + span);
  if (_displayLink != nil) return;
  NvKeyboardDisplayLinkProxy *proxy = [[NvKeyboardDisplayLinkProxy alloc] initWithTarget:self];
  _displayLink = [CADisplayLink displayLinkWithTarget:proxy selector:@selector(onTick:)];
  [_displayLink addToRunLoop:[NSRunLoop mainRunLoop] forMode:NSRunLoopCommonModes];
}

- (void)_stopDisplayLink {
  if (_displayLink != nil) {
    [_displayLink invalidate];
    _displayLink = nil;
  }
  _trackingDeadline = 0.0;
}

- (void)_onDisplayLinkTick:(CADisplayLink *)link {
  (void)link;
  UIView *view = _view;
  if (_invalidated || view == nil || view.window == nil) {
    [self _stopDisplayLink];
    return;
  }
  [self _followKeyboardLayoutGuideOf:view];
  if (!_interactiveDragActive && CACurrentMediaTime() >= _trackingDeadline) {
    [self _stopDisplayLink];
  }
}

- (void)_pushKeyboard:(const NvKeyboardInsets &)insets {
  if (_keyboard.push(_host, NV_EVENT_WINDOW_KEYBOARD_INSETS, insets)) _keyboardHeight = insets.height;
}

/// Follows the finger while it drags the keyboard: the guide tracks its frame, no notification
/// does. At rest the guide sits on the home indicator, which is no keyboard.
- (void)_followKeyboardLayoutGuideOf:(UIView *)view {
  // A running animation already announced where the keyboard ends and how long it takes; only a
  // finger that takes hold of it says something new.
  if ((_showInFlight || _hideInFlight) && !_interactiveDragActive) return;
  if (@available(iOS 15.0, *)) {
    NvKeyboardInsets insets = nv::apple::keyboard_insets(view.bounds, view.keyboardLayoutGuide.layoutFrame, 0.0);
    const bool raised = insets.height > static_cast<float>(view.safeAreaInsets.bottom) + 1.0f;
    if (raised) {
      _interactiveGuideActive = true;
    } else {
      if (!_interactiveGuideActive) return;
      _interactiveGuideActive = false;
      insets = nv::apple::keyboard_insets(view.bounds, CGRectNull, 0.0);
    }
    if (std::fabs(insets.height - _keyboardHeight) > 0.01f) [self _pushKeyboard:insets];
  }
}

- (void)_handleKeyboardNotification:(NSNotification *)note { [self _processNotification:note isHide:false]; }
- (void)_handleKeyboardHideNotification:(NSNotification *)note { [self _processNotification:note isHide:true]; }

- (void)_processNotification:(NSNotification *)note isHide:(bool)isHide {
  UIView *view = _view;
  if (view == nil || view.window == nil) return;
  NSDictionary *info = note.userInfo;
  if (NSNumber *isLocal = info[UIKeyboardIsLocalUserInfoKey]; isLocal != nil && !isLocal.boolValue) return;
  NSNumber *durNum = info[UIKeyboardAnimationDurationUserInfoKey];
  const double durSec = durNum != nil ? durNum.doubleValue : 0.0;
  const CGRect screenEnd = isHide ? CGRectNull : [info[UIKeyboardFrameEndUserInfoKey] CGRectValue];
  const bool hidden = CGRectIsEmpty(screenEnd) || !nv::apple::keyboard_is_docked(screenEnd, view.window.screen.bounds);
  const CGRect inView =
      hidden ? CGRectNull : [view convertRect:[view.window convertRect:screenEnd fromWindow:nil] fromView:view.window];
  NSNotificationName name = note.name;
  const bool isWill = [name isEqualToString:UIKeyboardWillShowNotification] ||
                      [name isEqualToString:UIKeyboardWillHideNotification] ||
                      [name isEqualToString:UIKeyboardWillChangeFrameNotification];
  const bool isDid = [name isEqualToString:UIKeyboardDidShowNotification] ||
                     [name isEqualToString:UIKeyboardDidHideNotification] ||
                     [name isEqualToString:UIKeyboardDidChangeFrameNotification];
  _hideInFlight = hidden && isWill;
  if (hidden) { _showInFlight = false; _interactiveGuideActive = false; }
  else if ([name isEqualToString:UIKeyboardWillShowNotification]) { _showInFlight = true; _interactiveGuideActive = false; }
  else if ([name isEqualToString:UIKeyboardDidShowNotification] || [name isEqualToString:UIKeyboardDidChangeFrameNotification]) { _showInFlight = false; }
  if (isWill && durSec > 0.0) {
    [self _startDisplayLinkForDuration:durSec];
  } else if (isDid && !_interactiveDragActive) {
    [self _stopDisplayLink];
  }
  [self _pushKeyboard:nv::apple::keyboard_insets(view.bounds, inView, durSec)];
}
#endif

- (void)setAccessoryDismissPadding:(CGFloat)padding {
#if !TARGET_OS_TV
  UIView *view = _view;
  if (view == nil) return;
  if (@available(iOS 17.0, *)) {
    const CGFloat clamped = (std::isfinite(padding) && padding > 0.0) ? padding : 0.0;
    if ([view.keyboardLayoutGuide respondsToSelector:@selector(setKeyboardDismissPadding:)]) {
      view.keyboardLayoutGuide.keyboardDismissPadding = clamped;
    }
  }
#else
  (void)padding;
#endif
}

- (void)beginInteractiveTracking {
#if !TARGET_OS_TV
  _interactiveDragActive = true;
  [self _startDisplayLinkForDuration:0.5];
#endif
}

- (void)endInteractiveTracking {
#if !TARGET_OS_TV
  _interactiveDragActive = false;
  if (_displayLink != nil) {
    // Keep tracking briefly for post-drag spring settle before stopping.
    _trackingDeadline = CACurrentMediaTime() + 0.35;
  }
#endif
}

- (void)syncInteractiveKeyboardLayoutGuide {
#if !TARGET_OS_TV
  UIView *view = _view;
  if (view == nil || view.window == nil) return;
  [self _followKeyboardLayoutGuideOf:view];
#endif
}

- (BOOL)pushSafeAreaInsets:(UIEdgeInsets)insets {
  return _safeArea.push(_host, NV_EVENT_WINDOW_SAFE_AREA_INSETS,
                        NvSafeAreaInsets{.top = static_cast<float>(insets.top),
                                         .right = static_cast<float>(insets.right),
                                         .bottom = static_cast<float>(insets.bottom),
                                         .left = static_cast<float>(insets.left)});
}

- (BOOL)pushDisplayCutoutForView:(UIView *)view safeAreaInsets:(UIEdgeInsets)insets {
  if (view == nil) return NO;
  UIWindow *window = view.window;
  const UIEdgeInsets safe = window != nil ? window.safeAreaInsets : insets;
  const CGSize size = window != nil ? window.bounds.size : view.bounds.size;
  const CGRect surface = window != nil ? [view convertRect:view.bounds toView:window] : view.bounds;
  NvDisplayCutoutReport report{};
  report.safe_top = static_cast<float>(safe.top);
  report.safe_right = static_cast<float>(safe.right);
  report.safe_bottom = static_cast<float>(safe.bottom);
  report.safe_left = static_cast<float>(safe.left);
  report.window_width = static_cast<float>(size.width);
  report.window_height = static_cast<float>(size.height);
  report.surface_x = static_cast<float>(surface.origin.x);
  report.surface_y = static_cast<float>(surface.origin.y);
  report.surface_width = static_cast<float>(surface.size.width);
  report.surface_height = static_cast<float>(surface.size.height);
  if (UIDevice.currentDevice.userInterfaceIdiom == UIUserInterfaceIdiomPhone) {
    report.source = NV_DISPLAY_CUTOUT_SOURCE_IPHONE;
  }
#if TARGET_OS_IOS
  // The orientations are named after the side of the home button, opposite the sensors.
  UIInterfaceOrientation orientation = UIInterfaceOrientationUnknown;
  if (@available(iOS 16.0, *)) orientation = window.windowScene.effectiveGeometry.interfaceOrientation;
  if (orientation == UIInterfaceOrientationLandscapeLeft) report.landscape_edge = NV_DISPLAY_CUTOUT_EDGE_RIGHT;
  if (orientation == UIInterfaceOrientationLandscapeRight) report.landscape_edge = NV_DISPLAY_CUTOUT_EDGE_LEFT;
#endif
  return _cutout.push(_host, NV_EVENT_WINDOW_DISPLAY_CUTOUT_REPORT, report);
}

@end

#endif
