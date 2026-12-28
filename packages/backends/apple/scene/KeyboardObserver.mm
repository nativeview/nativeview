#import <nv/apple/keyboard_observer.h>
#import <nv/apple/component_host.h>
#import <nv/apple/component_view_base.h>
#import <nv/apple/surface.h>

#include <nv/host/environment.hpp>
#include <nv/host/private_api.h>

#include <algorithm>
#include <cmath>
#include <vector>

extern "C" float nv_apple_keyboard_reveal_limit(float layout_height, float keyboard_height, bool visible,
                                                bool os_adjusts_resize) {
  if (!visible || !std::isfinite(layout_height) || layout_height <= 0.0f) return NAN;
  const float covered =
      os_adjusts_resize ? 0.0f : ((std::isfinite(keyboard_height) && keyboard_height > 0.0f) ? keyboard_height : 0.0f);
  return std::max(0.0f, layout_height - covered - static_cast<float>(NV_KEYBOARD_REVEAL_MARGIN_PX));
}

extern "C" float nv_apple_reveal_delta(float target_start, float target_end, float view_start, float view_end) {
  if (!std::isfinite(target_start) || !std::isfinite(target_end) || !std::isfinite(view_start) ||
      !std::isfinite(view_end) || view_end <= view_start) {
    return 0.0f;
  }
  if (target_start < view_start) return target_start - view_start;
  if (target_end > view_end) return std::min(target_end - view_end, target_start - view_start);
  return 0.0f;
}

extern "C" bool nv_apple_keyboard_guide_sync_eval(float guide_height, float safe_area_bottom,
                                                  float current_height, bool interactive_guide_active,
                                                  bool needs_initial_sync,
                                                  bool *out_next_interactive_active,
                                                  float *out_effective_height) {
  const float h = (std::isfinite(guide_height) && guide_height > 0.0f) ? guide_height : 0.0f;
  const float sa = (std::isfinite(safe_area_bottom) && safe_area_bottom > 0.0f) ? safe_area_bottom : 0.0f;
  const bool raised = h > sa + 1.0f;
  bool next_active = interactive_guide_active;
  float eff_h = h;
  if (raised) {
    next_active = true;
  } else {
    if (!interactive_guide_active && !needs_initial_sync) {
      if (out_next_interactive_active != nullptr) *out_next_interactive_active = false;
      if (out_effective_height != nullptr) *out_effective_height = 0.0f;
      return false;
    }
    next_active = false;
    eff_h = 0.0f;
  }
  if (out_next_interactive_active != nullptr) *out_next_interactive_active = next_active;
  if (out_effective_height != nullptr) *out_effective_height = eff_h;
  return needs_initial_sync || std::fabs(eff_h - current_height) > 0.01f;
}

namespace nv::apple {

bool push_window_record(NvAppleComponentHost *host, uint32_t event_id, const void *record, size_t length) noexcept {
  return [host pushHostEvent:event_id
                   serviceId:NV_SERVICE_WINDOW
                       bytes:static_cast<const uint8_t *>(record)
                      length:length];
}

bool keyboard_is_docked(CGRect keyboard_on_screen, CGRect screen_bounds) noexcept {
  // A docked keyboard spans the screen, also when the app has only a part of it (Split View).
  const CGFloat minWidthRatio = static_cast<CGFloat>(NV_KEYBOARD_DOCK_MIN_WIDTH_PCT) / 100.0;
  return CGRectGetWidth(keyboard_on_screen) >= CGRectGetWidth(screen_bounds) * minWidthRatio &&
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

float keyboard_reveal_limit(float layout_height, float keyboard_height, bool visible,
                            bool os_adjusts_resize) noexcept {
  return nv_apple_keyboard_reveal_limit(layout_height, keyboard_height, visible, os_adjusts_resize);
}

float reveal_delta(float target_start, float target_end, float view_start, float view_end) noexcept {
  return nv_apple_reveal_delta(target_start, target_end, view_start, view_end);
}

#if TARGET_OS_OSX
NvDisplayCornerRadii mac_display_corners(NSView *view) noexcept {
  NSWindow *win = view != nil ? view.window : nil;
  if (win == nil) return NvDisplayCornerRadii{0.0f, 0.0f, 0.0f, 0.0f, 0u};
  const NSWindowStyleMask mask = win.styleMask;
  const bool isFullScreen = (mask & NSWindowStyleMaskFullScreen) != 0u;
  const bool hasChrome =
      mask != NSWindowStyleMaskBorderless &&
      (mask & (NSWindowStyleMaskTitled | NSWindowStyleMaskHUDWindow)) != 0u;
  const CGFloat layerR = win.contentView.superview.layer.cornerRadius;
  int osMajor = 10;
  if (@available(macOS 26.0, *)) osMajor = 26;
  else if (@available(macOS 11.0, *)) osMajor = 11;
  const NvDisplayCornerRadii winCorners = nv::host::infer_macos_window_display_corners(
      isFullScreen, !hasChrome, hasChrome, static_cast<float>(layerR), osMajor);
  const NSRect viewInWin = [view convertRect:view.bounds toView:nil];
  const NSSize winSize = win.frame.size;
  const float topY = static_cast<float>(winSize.height - NSMaxY(viewInWin));
  return nv::host::mask_display_corners_for_surface(
      winCorners,
      static_cast<float>(winSize.width), static_cast<float>(winSize.height),
      static_cast<float>(NSMinX(viewInWin)), topY,
      static_cast<float>(NSWidth(viewInWin)), static_cast<float>(NSHeight(viewInWin)));
}
#endif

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

#if !TARGET_OS_TV
struct NvSavedScrollReveal {
  __weak UIScrollView *scroll = nil;
  CGFloat added_bottom_inset = 0.0;
  CGFloat saved_offset_y = 0.0;
  CGFloat last_revealed_y = 0.0;
};

static UIView *_Nullable nv_find_first_responder(UIView *_Nullable root, int depth = 0) {
  if (root == nil || depth > 64) return nil;
  if (root.isFirstResponder) return root;
  for (UIView *sub in root.subviews) {
    if (UIView *found = nv_find_first_responder(sub, depth + 1)) return found;
  }
  return nil;
}

static bool nv_scroll_view_allows_vertical_reveal(UIScrollView *sv) {
  if (sv == nil || !sv.scrollEnabled || [sv isKindOfClass:[UITextView class]]) return false;
  const bool horizOnly = sv.contentSize.width > sv.bounds.size.width + 0.5 &&
                         sv.contentSize.height <= sv.bounds.size.height + 0.5 && !sv.alwaysBounceVertical;
  return !horizOnly;
}
#endif

@implementation NvAppleKeyboardObserver {
#if !TARGET_OS_TV
  __weak UIView *_view;
  CADisplayLink *_displayLink;
  CFTimeInterval _trackingDeadline;
  bool _showInFlight, _hideInFlight, _interactiveGuideActive, _interactiveDragActive, _needsInitialKeyboardSync;
  /// Height the runtime knows (`0`: hidden, also before the first notification).
  float _keyboardHeight;
  /// `true` when `Info.plist` `NVKeyboardMode` is `"resize"` (shrinks host surface height above IME).
  bool _resizeMode;
  nv::apple::WindowRecordSlot<NvKeyboardInsets> _keyboard;
  std::vector<NvSavedScrollReveal> _savedScrolls;
  float _lastRevealKbHeight;
  CGSize _lastRevealBoundsSize;
  __weak UIView *_lastRevealResponder;
#endif
  __weak NvAppleComponentHost *_host;
  bool _invalidated;
  nv::apple::WindowRecordSlot<NvSafeAreaInsets> _safeArea;
  nv::apple::WindowRecordSlot<NvDisplayCutoutReport> _cutout;
  nv::apple::WindowRecordSlot<NvDisplayCornerRadii> _displayCorners;
}

#if !TARGET_OS_TV
static bool nv_ios_keyboard_mode_is_resize(void) {
  id raw = [[NSBundle mainBundle] objectForInfoDictionaryKey:@"NVKeyboardMode"];
  if (![raw isKindOfClass:[NSString class]]) return false;
  NSString *trimmed = [[(NSString *)raw stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet]
      lowercaseString];
  return [trimmed isEqualToString:@"resize"];
}
#endif

- (instancetype)initWithView:(UIView *)view host:(NvAppleComponentHost *)host {
  if ((self = [super init])) {
    _host = host;
#if !TARGET_OS_TV
    _view = view;
    _resizeMode = nv_ios_keyboard_mode_is_resize();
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
    for (NSNotificationName n in @[UITextFieldTextDidBeginEditingNotification, UITextViewTextDidBeginEditingNotification]) {
      [nc addObserver:self selector:@selector(_handleTextInputFocusNotification:) name:n object:nil];
    }
#else
    (void)view;
#endif
  }
  return self;
}

- (void)dealloc { [self invalidate]; }

- (void)resetForRecycle {
  if (_invalidated) return;
#if !TARGET_OS_TV
  [self _stopDisplayLink];
  _showInFlight = _hideInFlight = _interactiveGuideActive = _interactiveDragActive = false;
  _needsInitialKeyboardSync = true;
  _keyboardHeight = 0.0f;
  _lastRevealKbHeight = -1.0f;
  _lastRevealBoundsSize = CGSizeZero;
  _lastRevealResponder = nil;
  _keyboard.reset();
  [self _restoreScrollRevealsWithDuration:0.0];
#endif
  _safeArea.reset(); _cutout.reset(); _displayCorners.reset();
#if !TARGET_OS_TV
  if (UIView *view = _view; view != nil && view.window != nil) [self _followKeyboardLayoutGuideOf:view];
#endif
}

- (void)invalidate {
  if (_invalidated) return;
  _invalidated = true;
#if !TARGET_OS_TV
  [self _stopDisplayLink];
  [self _restoreScrollRevealsWithDuration:0.0];
  if (_resizeMode) {
    UIView *view = _view;
    if ([view isKindOfClass:[NvAppleComponentViewBase class]]) {
      [(NvAppleComponentViewBase *)view nvResetKeyboardResizeInsetSilently];
    }
  }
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

- (void)_animateOrApply:(void (^)(void))block duration:(double)durationSec {
  if (durationSec > 0.01 && !_interactiveDragActive && !UIAccessibilityIsReduceMotionEnabled()) {
    [UIView animateWithDuration:durationSec delay:0.0
                        options:(UIViewAnimationOptionBeginFromCurrentState | UIViewAnimationOptionAllowUserInteraction)
                     animations:block completion:nil];
  } else {
    block();
  }
}

- (void)_applyScrollInsetDelta:(CGFloat)delta toScrollView:(UIScrollView *)sv {
  if (sv == nil || std::fabs(delta) <= 0.01) return;
  UIEdgeInsets ci = sv.contentInset;
  ci.bottom = std::max<CGFloat>(0.0, ci.bottom + delta);
  sv.contentInset = ci;
  UIEdgeInsets vi = sv.verticalScrollIndicatorInsets;
  vi.bottom = std::max<CGFloat>(0.0, vi.bottom + delta);
  sv.verticalScrollIndicatorInsets = vi;
}

- (void)_restoreOneScroll:(const NvSavedScrollReveal &)rec duration:(double)durationSec {
  UIScrollView *sv = rec.scroll;
  if (sv == nil) return;
  [self _animateOrApply:^{
    [self _applyScrollInsetDelta:-rec.added_bottom_inset toScrollView:sv];
    const CGFloat minY = -sv.contentInset.top;
    const CGFloat maxY = std::max<CGFloat>(minY, sv.contentSize.height + sv.contentInset.bottom - sv.bounds.size.height);
    const CGFloat curY = sv.contentOffset.y;
    const CGFloat targetY = (std::fabs(curY - rec.last_revealed_y) <= 1.5)
                                ? std::clamp(rec.saved_offset_y, minY, maxY)
                                : std::clamp(curY, minY, maxY);
    if (std::fabs(targetY - curY) > 0.5) sv.contentOffset = CGPointMake(sv.contentOffset.x, targetY);
  } duration:durationSec];
}

- (void)_restoreScrollRevealsWithDuration:(double)durationSec {
  if (_savedScrolls.empty()) return;
  std::vector<NvSavedScrollReveal> snapshot = std::move(_savedScrolls);
  _savedScrolls.clear();
  for (const auto &rec : snapshot) [self _restoreOneScroll:rec duration:durationSec];
}

- (void)_revealFocusedFieldWithKeyboardHeight:(float)kbHeight duration:(double)durationSec {
  UIView *view = _view;
  if (_invalidated || view == nil || view.window == nil) return;
  if (kbHeight <= 0.5f) {
    _lastRevealKbHeight = 0.0f; _lastRevealResponder = nil;
    [self _restoreScrollRevealsWithDuration:durationSec];
    return;
  }
  const float rawH = static_cast<float>(view.bounds.size.height);
  const float effLayoutH = _resizeMode ? std::max(0.0f, rawH - kbHeight) : rawH;
  const float limitY = nv_apple_keyboard_reveal_limit(effLayoutH, kbHeight, true, _resizeMode);
  UIView *focused = std::isfinite(limitY) ? nv_find_first_responder(view) : nil;
  _lastRevealKbHeight = kbHeight;
  _lastRevealBoundsSize = view.bounds.size;
  _lastRevealResponder = focused;
  if (focused == nil || focused == view) return;

  const CGRect targetInRoot = [focused convertRect:focused.bounds toView:view];
  CGFloat targetTop = CGRectGetMinY(targetInRoot), targetBottom = CGRectGetMaxY(targetInRoot);
  const CGFloat kbTopInRoot = CGRectGetMaxY(view.bounds) - static_cast<CGFloat>(kbHeight);

  std::vector<UIScrollView *> activeAncestors;
  for (UIView *cur = focused.superview; cur != nil; cur = cur.superview) {
    if ([cur isKindOfClass:[UIScrollView class]] && nv_scroll_view_allows_vertical_reveal((UIScrollView *)cur)) {
      activeAncestors.push_back((UIScrollView *)cur);
    }
    if (cur == view) break;
  }
  for (size_t i = _savedScrolls.size(); i-- > 0u;) {
    UIScrollView *prevSv = _savedScrolls[i].scroll;
    if (prevSv == nil || std::find(activeAncestors.begin(), activeAncestors.end(), prevSv) == activeAncestors.end()) {
      const NvSavedScrollReveal rec = _savedScrolls[i];
      _savedScrolls.erase(_savedScrolls.begin() + static_cast<ptrdiff_t>(i));
      [self _restoreOneScroll:rec duration:durationSec];
    }
  }

  for (UIScrollView *sv : activeAncestors) {
    auto it = std::find_if(_savedScrolls.begin(), _savedScrolls.end(),
                           [sv](const NvSavedScrollReveal &r) { return r.scroll == sv; });
    const CGFloat prevAdded = (it != _savedScrolls.end()) ? it->added_bottom_inset : 0.0;
    const CGRect svInRoot = [sv convertRect:sv.bounds toView:view];
    const CGFloat baseBottom = std::max<CGFloat>(0.0, sv.contentInset.bottom - prevAdded);
    const CGFloat overlap = _resizeMode ? 0.0 : std::max<CGFloat>(0.0, CGRectGetMaxY(svInRoot) - kbTopInRoot);
    const CGFloat desiredAdded = std::max<CGFloat>(0.0, overlap - baseBottom);
    CGFloat actualAdded = prevAdded;
    if (std::fabs(desiredAdded - prevAdded) > 0.5) {
      [self _applyScrollInsetDelta:(desiredAdded - prevAdded) toScrollView:sv];
      actualAdded = desiredAdded;
    }

    const CGFloat viewTop = CGRectGetMinY(svInRoot) + sv.contentInset.top;
    const CGFloat effBottom = std::min<CGFloat>(CGRectGetMaxY(svInRoot) - baseBottom, static_cast<CGFloat>(limitY));
    const CGFloat prevOffsetY = sv.contentOffset.y;
    CGFloat nextY = prevOffsetY;
    const bool userScrolling = sv.isDragging || sv.isTracking || sv.isDecelerating;
    if (!userScrolling && effBottom > viewTop) {
      const float dy = nv_apple_reveal_delta(
          static_cast<float>(targetTop), static_cast<float>(targetBottom),
          static_cast<float>(viewTop), static_cast<float>(effBottom));
      if (std::fabs(dy) > 0.5f) {
        const CGFloat minY = -sv.contentInset.top;
        const CGFloat maxY = std::max<CGFloat>(minY, sv.contentSize.height + sv.contentInset.bottom - sv.bounds.size.height);
        nextY = std::clamp(prevOffsetY + static_cast<CGFloat>(dy), minY, maxY);
      }
    }
    const bool moved = std::fabs(nextY - prevOffsetY) > 0.5;
    if (actualAdded > 0.5 || moved || it != _savedScrolls.end()) {
      if (it == _savedScrolls.end()) _savedScrolls.push_back(NvSavedScrollReveal{sv, actualAdded, prevOffsetY, nextY});
      else { it->added_bottom_inset = actualAdded; if (moved) it->last_revealed_y = nextY; }
    }
    if (moved) {
      targetTop -= (nextY - prevOffsetY);
      targetBottom -= (nextY - prevOffsetY);
      [self _animateOrApply:^{ sv.contentOffset = CGPointMake(sv.contentOffset.x, nextY); } duration:durationSec];
    }
  }
}

- (void)_handleTextInputFocusNotification:(NSNotification *)note {
  UIView *view = _view, *sender = [note.object isKindOfClass:[UIView class]] ? (UIView *)note.object : nil;
  if (!_invalidated && view != nil && sender != nil && [sender isDescendantOfView:view] && _keyboardHeight > 0.5f) {
    [self _revealFocusedFieldWithKeyboardHeight:_keyboardHeight duration:0.22];
  }
}

- (void)revealFocusedFieldIfOccluded {
  UIView *view = _view;
  if (_invalidated || view == nil || _keyboardHeight <= 0.5f) return;
  UIView *focused = nv_find_first_responder(view);
  const CGSize sz = view.bounds.size;
  if (std::fabs(_keyboardHeight - _lastRevealKbHeight) <= 0.5f && std::fabs(sz.width - _lastRevealBoundsSize.width) <= 0.5 &&
      std::fabs(sz.height - _lastRevealBoundsSize.height) <= 0.5 && focused == _lastRevealResponder) return;
  [self _revealFocusedFieldWithKeyboardHeight:_keyboardHeight duration:0.0];
}

- (void)_pushKeyboard:(const NvKeyboardInsets &)rawInsets {
  NvKeyboardInsets insets = rawInsets;
  const bool visible = (insets.flags & NV_KEYBOARD_INSET_FLAG_VISIBLE) != 0u && insets.height > 0.5f;
  const double durSec = static_cast<double>(insets.animation_duration_ms) / 1000.0;
  if (_resizeMode && visible) insets.flags |= NV_KEYBOARD_INSET_FLAG_OS_ADJUSTS_RESIZE;
  if (_keyboard.push(_host, NV_EVENT_WINDOW_KEYBOARD_INSETS, insets)) {
    _keyboardHeight = insets.height;
    if (_resizeMode) {
      UIView *view = _view;
      if ([view isKindOfClass:[NvAppleComponentViewBase class]]) ((NvAppleComponentViewBase *)view).nvKeyboardResizeInset = visible ? insets.height : 0.0;
      else if (view != nil && _host != nil && view.bounds.size.width > 0.0 && view.bounds.size.height > 0.0) {
        const CGSize sz = view.bounds.size;
        const float effH = visible ? std::max(1.0f, static_cast<float>(sz.height) - insets.height) : static_cast<float>(sz.height);
        [_host updateSurfaceWidth:static_cast<float>(sz.width) height:effH scaleFactor:static_cast<float>(view.contentScaleFactor > 0.0 ? view.contentScaleFactor : 1.0)];
      }
    }
    [self _revealFocusedFieldWithKeyboardHeight:(visible ? insets.height : 0.0f) duration:durSec];
  } else if (_resizeMode && [_view isKindOfClass:[NvAppleComponentViewBase class]]) {
    ((NvAppleComponentViewBase *)_view).nvKeyboardResizeInset = visible ? insets.height : 0.0;
  }
}

/// Follows the finger while it drags the keyboard: the guide tracks its frame, no notification
/// does. At rest the guide sits on the home indicator, which is no keyboard.
- (void)_followKeyboardLayoutGuideOf:(UIView *)view {
  // A running animation already announced where the keyboard ends and how long it takes; only a
  // finger that takes hold of it — or the first canonical sample after recycle — says something new.
  if ((_showInFlight || _hideInFlight) && !_interactiveDragActive && !_needsInitialKeyboardSync) return;
  if (@available(iOS 15.0, *)) {
    NvKeyboardInsets insets = nv::apple::keyboard_insets(view.bounds, view.keyboardLayoutGuide.layoutFrame, 0.0);
    bool nextInteractive = _interactiveGuideActive;
    float effHeight = insets.height;
    const bool shouldPush = nv_apple_keyboard_guide_sync_eval(
        insets.height, static_cast<float>(view.safeAreaInsets.bottom), _keyboardHeight,
        _interactiveGuideActive, _needsInitialKeyboardSync, &nextInteractive, &effHeight);
    _interactiveGuideActive = nextInteractive;
    _needsInitialKeyboardSync = false;
    if (shouldPush) {
      if (effHeight <= 0.0f) insets = nv::apple::keyboard_insets(view.bounds, CGRectNull, 0.0);
      [self _pushKeyboard:insets];
    }
  } else if (_needsInitialKeyboardSync) {
    _needsInitialKeyboardSync = false;
    [self _pushKeyboard:nv::apple::keyboard_insets(view.bounds, CGRectNull, 0.0)];
  }
}

- (void)_handleKeyboardNotification:(NSNotification *)note { [self _processNotification:note isHide:false]; }
- (void)_handleKeyboardHideNotification:(NSNotification *)note { [self _processNotification:note isHide:true]; }

- (void)_processNotification:(NSNotification *)note isHide:(bool)isHide {
  UIView *view = _view;
  if (view == nil || view.window == nil) return;
  _needsInitialKeyboardSync = false;
  NSDictionary *info = note.userInfo;
  if (NSNumber *isLocal = info[UIKeyboardIsLocalUserInfoKey]; isLocal != nil && !isLocal.boolValue) return;
  NSNumber *durNum = info[UIKeyboardAnimationDurationUserInfoKey];
  const double durSec = durNum != nil ? durNum.doubleValue : 0.0;
  const CGRect screenEnd = isHide ? CGRectNull : [info[UIKeyboardFrameEndUserInfoKey] CGRectValue];
  const bool hidden = CGRectIsEmpty(screenEnd) || !nv::apple::keyboard_is_docked(screenEnd, view.window.screen.bounds);
  const CGRect inView =
      hidden ? CGRectNull : [view convertRect:screenEnd fromCoordinateSpace:view.window.screen.coordinateSpace];
  NSNotificationName name = note.name;
  const bool isWill = [name isEqualToString:UIKeyboardWillShowNotification] ||
                      [name isEqualToString:UIKeyboardWillHideNotification] ||
                      [name isEqualToString:UIKeyboardWillChangeFrameNotification];
  const bool isDid = [name isEqualToString:UIKeyboardDidShowNotification] ||
                     [name isEqualToString:UIKeyboardDidHideNotification] ||
                     [name isEqualToString:UIKeyboardDidChangeFrameNotification];
  _hideInFlight = hidden && isWill;
  if (hidden) {
    _showInFlight = _interactiveGuideActive = false;
  } else if ([name isEqualToString:UIKeyboardWillShowNotification] ||
             [name isEqualToString:UIKeyboardWillChangeFrameNotification]) {
    _showInFlight = true; _interactiveGuideActive = false;
  } else if ([name isEqualToString:UIKeyboardDidShowNotification] ||
             [name isEqualToString:UIKeyboardDidChangeFrameNotification]) {
    _showInFlight = false;
  }
  if (isDid && !_interactiveDragActive) [self _stopDisplayLink];
  [self _pushKeyboard:nv::apple::keyboard_insets(view.bounds, inView, durSec)];
}
#endif

- (void)setAccessoryDismissPadding:(CGFloat)padding {
#if !TARGET_OS_TV
  if (UIView *view = _view; view != nil) {
    if (@available(iOS 17.0, *)) {
      const CGFloat clamped = (std::isfinite(padding) && padding > 0.0) ? padding : 0.0;
      if ([view.keyboardLayoutGuide respondsToSelector:@selector(setKeyboardDismissPadding:)]) {
        view.keyboardLayoutGuide.keyboardDismissPadding = clamped;
      }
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
  if (_displayLink != nil) _trackingDeadline = CACurrentMediaTime() + 0.35;
#endif
}

- (void)syncInteractiveKeyboardLayoutGuide {
#if !TARGET_OS_TV
  UIView *view = _view;
  if (view == nil || view.window == nil) return;
  [self _followKeyboardLayoutGuideOf:view];
#endif
}

#if TARGET_OS_TV
- (void)revealFocusedFieldIfOccluded {}
#endif

- (BOOL)pushSafeAreaInsets:(UIEdgeInsets)insets {
  return _safeArea.push(_host, NV_EVENT_WINDOW_SAFE_AREA_INSETS,
                        NvSafeAreaInsets{static_cast<float>(insets.top), static_cast<float>(insets.right),
                                         static_cast<float>(insets.bottom), static_cast<float>(insets.left)});
}

- (BOOL)pushDisplayCutoutForView:(UIView *)view safeAreaInsets:(UIEdgeInsets)insets {
  if (view == nil) return NO;
  UIWindow *window = view.window;
  const UIEdgeInsets safe = window != nil ? window.safeAreaInsets : insets;
  const CGSize size = window != nil ? window.bounds.size : view.bounds.size;
  const CGRect s = window != nil ? [view convertRect:view.bounds toView:window] : view.bounds;
  NvDisplayCutoutReport r{};
  r.safe_top = static_cast<float>(safe.top); r.safe_right = static_cast<float>(safe.right);
  r.safe_bottom = static_cast<float>(safe.bottom); r.safe_left = static_cast<float>(safe.left);
  r.window_width = static_cast<float>(size.width); r.window_height = static_cast<float>(size.height);
  r.surface_x = static_cast<float>(s.origin.x); r.surface_y = static_cast<float>(s.origin.y);
  r.surface_width = static_cast<float>(s.size.width); r.surface_height = static_cast<float>(s.size.height);
  if (UIDevice.currentDevice.userInterfaceIdiom == UIUserInterfaceIdiomPhone) r.source = NV_DISPLAY_CUTOUT_SOURCE_IPHONE;
#if TARGET_OS_IOS
  UIInterfaceOrientation o = UIInterfaceOrientationUnknown;
  if (@available(iOS 16.0, *)) o = window.windowScene.effectiveGeometry.interfaceOrientation;
  if (o == UIInterfaceOrientationLandscapeLeft) r.landscape_edge = NV_DISPLAY_CUTOUT_EDGE_RIGHT;
  if (o == UIInterfaceOrientationLandscapeRight) r.landscape_edge = NV_DISPLAY_CUTOUT_EDGE_LEFT;
#endif
  return _cutout.push(_host, NV_EVENT_WINDOW_DISPLAY_CUTOUT_REPORT, r);
}

- (BOOL)pushDisplayCornersForView:(UIView *)view safeAreaInsets:(UIEdgeInsets)insets {
  if (view == nil) return NO;
#if TARGET_OS_TV || TARGET_OS_VISION
  (void)insets;
  return _displayCorners.push(_host, NV_EVENT_WINDOW_DISPLAY_CORNERS, NvDisplayCornerRadii{});
#else
  UIWindow *win = view.window;
  UIScreen *screen = win.screen;
  if (win == nil || screen == nil) return NO;
  float radius = 0.0f;
#if NV_ALLOW_PRIVATE_APIS
  if (nv_private_apis_allowed()) {
    @try {
      id val = [screen valueForKey:@"_displayCornerRadius"];
      if ([val isKindOfClass:[NSNumber class]]) {
        const float r = [val floatValue];
        if (std::isfinite(r) && r > 0.0f) radius = r;
      }
    } @catch (NSException *) {
    }
  }
#endif
  NvDisplayCornerRadii screenCorners{};
  if (radius > 0.0f) {
    screenCorners = NvDisplayCornerRadii{radius, radius, radius, radius, 1u};
  } else {
    const CGSize sz = screen.bounds.size;
    const UIEdgeInsets sa = win.safeAreaInsets;
    const CGFloat top = sa.top > 0.0 ? sa.top : insets.top, left = sa.left > 0.0 ? sa.left : insets.left, right = sa.right > 0.0 ? sa.right : insets.right;
    const float notchInset = static_cast<float>(std::max(top, std::max(left, right)));
    const float safeBottom = static_cast<float>(sa.bottom > 0.0 ? sa.bottom : insets.bottom);
    screenCorners = nv::host::infer_apple_display_corners(
        static_cast<float>(sz.width), static_cast<float>(sz.height), static_cast<float>(screen.scale),
        notchInset, UIDevice.currentDevice.userInterfaceIdiom == UIUserInterfaceIdiomPad, safeBottom);
  }
  const CGRect r = [view convertRect:view.bounds toCoordinateSpace:screen.coordinateSpace], sb = screen.bounds;
  return _displayCorners.push(_host, NV_EVENT_WINDOW_DISPLAY_CORNERS,
      nv::host::mask_display_corners_for_surface(
          screenCorners, static_cast<float>(sb.size.width), static_cast<float>(sb.size.height),
          static_cast<float>(r.origin.x - sb.origin.x), static_cast<float>(r.origin.y - sb.origin.y),
          static_cast<float>(r.size.width), static_cast<float>(r.size.height)));
#endif
}

@end

#endif
