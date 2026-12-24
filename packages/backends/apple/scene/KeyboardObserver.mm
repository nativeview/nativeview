#import <nv/apple/keyboard_observer.h>
#import <nv/apple/component_host.h>

#include <nv/host/api.h>
#include <nv/host/environment.hpp>

#include <algorithm>
#include <bit>
#include <cmath>
#include <cstring>

namespace nv::apple {

namespace {

inline float sanitize_non_negative(float v) noexcept {
  return (std::isfinite(v) && v > 0.0f) ? v : 0.0f;
}

/// Stores the sanitized (finite, `>= 0`) `v` as little-endian binary32.
inline void store_non_negative_f32_le(uint8_t *dst, float v) noexcept {
  nv_store_u32_le(dst, std::bit_cast<uint32_t>(sanitize_non_negative(v)));
}

inline uint16_t clamp_duration_ms(double duration_s) noexcept {
  if (!std::isfinite(duration_s) || duration_s <= 0.0) return 0u;
  const double ms = std::round(duration_s * 1000.0);
  if (ms >= 65535.0) return 65535u;
  return static_cast<uint16_t>(ms);
}

}  // namespace

KeyboardGeometryResult compute_keyboard_geometry(const KeyboardGeometryInput &in) noexcept {
  KeyboardGeometryResult res{};
  res.animation_duration_ms = clamp_duration_ms(in.animation_duration_s);
  const uint16_t interactive_bit =
      in.interactive_dismiss ? static_cast<uint16_t>(NV_KEYBOARD_INSET_FLAG_INTERACTIVE_DISMISS) : 0u;
  res.flags = interactive_bit;

  if (in.is_hide || CGRectIsNull(in.view_bounds) || CGRectIsEmpty(in.view_bounds) ||
      CGRectIsNull(in.kb_frame_in_view) || CGRectIsEmpty(in.kb_frame_in_view) ||
      !std::isfinite(in.kb_frame_in_view.size.width) || !std::isfinite(in.kb_frame_in_view.size.height) ||
      in.kb_frame_in_view.size.width <= 0.0 || in.kb_frame_in_view.size.height <= 0.0) {
    return res;
  }

  const CGRect overlap = CGRectIntersection(in.view_bounds, in.kb_frame_in_view);
  if (CGRectIsNull(overlap) || CGRectIsEmpty(overlap) || overlap.size.height <= 0.5) {
    return res;
  }

  // Reject undocked / floating iPad keyboards:
  // 1) A docked keyboard always reaches the bottom edge of the host view.
  // 2) On wide iPad windows (> 500pt), a floating keyboard (~320pt) covers < 75% of the view width
  //    even if dragged down to the bottom edge; docked full-screen and Split View keyboards cover
  //    the full width of the app view.
  const CGFloat view_bottom = CGRectGetMaxY(in.view_bounds);
  const CGFloat kb_bottom = CGRectGetMaxY(in.kb_frame_in_view);
  const bool touches_bottom = (kb_bottom >= view_bottom - 2.0);
  const bool narrow_floating =
      (in.view_bounds.size.width > 500.0) && (overlap.size.width < in.view_bounds.size.width * 0.75);
  if (!touches_bottom || narrow_floating) {
    return res;
  }

  const float height = sanitize_non_negative(static_cast<float>(view_bottom - CGRectGetMinY(overlap)));
  if (height <= 0.5f) {
    return res;
  }

  res.height = height;
  res.flags = static_cast<uint16_t>(NV_KEYBOARD_INSET_FLAG_VISIBLE) | interactive_bit;
  return res;
}

void encode_keyboard_insets_le(
    float height,
    uint16_t animation_duration_ms,
    uint16_t flags,
    uint8_t out[NV_WINDOW_KEYBOARD_INSETS_BYTES]) noexcept {
  const float h = sanitize_non_negative(height);
  const uint16_t eff_flags =
      h > 0.0f ? flags : static_cast<uint16_t>(flags & ~static_cast<uint16_t>(NV_KEYBOARD_INSET_FLAG_VISIBLE));
  nv_store_u32_le(out, std::bit_cast<uint32_t>(h));
  nv_store_u16_le(out + 4, animation_duration_ms);
  nv_store_u16_le(out + 6, eff_flags);
}

void encode_safe_area_insets_le(
    float top,
    float right,
    float bottom,
    float left,
    uint8_t out[NV_WINDOW_SAFE_AREA_INSETS_BYTES]) noexcept {
  store_non_negative_f32_le(out, top);
  store_non_negative_f32_le(out + 4, right);
  store_non_negative_f32_le(out + 8, bottom);
  store_non_negative_f32_le(out + 12, left);
}

size_t encode_ios_display_cutout_le(
    CGSize view_size, float safe_top, float safe_right, float safe_bottom, float safe_left,
    bool is_phone, uint8_t out[NV_DISPLAY_CUTOUT_MAX_BYTES]) noexcept {
  const float vw = sanitize_non_negative(static_cast<float>(view_size.width));
  const float vh = sanitize_non_negative(static_cast<float>(view_size.height));
  if (!is_phone || vw <= 0.0f || vh <= 0.0f) {
    return nv::host::encode_display_cutout(0, 0, 0, 0, NV_DISPLAY_CUTOUT_KIND_NONE, 0, {}, out);
  }
  const float t = sanitize_non_negative(safe_top), r = sanitize_non_negative(safe_right);
  const float b = sanitize_non_negative(safe_bottom), l = sanitize_non_negative(safe_left);
  if (t >= 54.0f) {
    const float pw = 126.0f, ph = 37.0f, py = t >= 61.0f ? 14.0f : 11.0f;
    const NvDisplayCutoutRect rect{vw > pw ? (vw - pw) * 0.5f : 0.0f, py, pw, ph, ph * 0.5f,
                                   NV_DISPLAY_CUTOUT_KIND_DYNAMIC_ISLAND, NV_DISPLAY_CUTOUT_EDGE_TOP, 0u};
    return nv::host::encode_display_cutout(t, 0, 0, 0, NV_DISPLAY_CUTOUT_KIND_DYNAMIC_ISLAND, 0,
                                           std::span<const NvDisplayCutoutRect>(&rect, 1u), out);
  }
  if (t >= 40.0f && vw <= 460.0f) {
    const float nw = (t <= 44.5f && vw <= 415.0f) ? 209.0f : 162.0f, nh = t <= 44.5f ? 30.0f : 34.0f;
    const NvDisplayCutoutRect rect{vw > nw ? (vw - nw) * 0.5f : 0.0f, 0.0f, nw, nh, 18.0f,
                                   NV_DISPLAY_CUTOUT_KIND_NOTCH, NV_DISPLAY_CUTOUT_EDGE_TOP, 0u};
    return nv::host::encode_display_cutout(t, 0, 0, 0, NV_DISPLAY_CUTOUT_KIND_NOTCH, 0,
                                           std::span<const NvDisplayCutoutRect>(&rect, 1u), out);
  }
  if ((l >= 40.0f || r >= 40.0f) && vh <= 460.0f) {
    const bool on_left = l >= r;
    const float inset = on_left ? l : r;
    const bool is_island = inset >= 54.0f;
    const uint8_t kind = is_island ? NV_DISPLAY_CUTOUT_KIND_DYNAMIC_ISLAND : NV_DISPLAY_CUTOUT_KIND_NOTCH;
    const uint8_t edge = on_left ? NV_DISPLAY_CUTOUT_EDGE_LEFT : NV_DISPLAY_CUTOUT_EDGE_RIGHT;
    const float thick = is_island ? 37.0f : 34.0f, span = is_island ? 126.0f : 162.0f;
    const float gap = is_island ? (inset >= 61.0f ? 14.0f : 11.0f) : 0.0f;
    const float rx = on_left ? gap : std::max(0.0f, vw - thick - gap);
    const float ry = vh > span ? (vh - span) * 0.5f : 0.0f;
    const NvDisplayCutoutRect rect{rx, ry, thick, span, is_island ? thick * 0.5f : 18.0f, kind, edge, 0u};
    return nv::host::encode_display_cutout(
        0, on_left ? 0.0f : r, (b > 0.0f && l == 0.0f && r == 0.0f) ? b : 0.0f, on_left ? l : 0.0f,
        kind, 0, std::span<const NvDisplayCutoutRect>(&rect, 1u), out);
  }
  return nv::host::encode_display_cutout(0, 0, 0, 0, NV_DISPLAY_CUTOUT_KIND_NONE, 0, {}, out);
}

size_t encode_macos_notch_cutout_le(
    CGRect screen_frame, CGRect aux_left, CGRect aux_right, CGFloat safe_top,
    CGRect view_in_screen, uint8_t out[NV_DISPLAY_CUTOUT_MAX_BYTES]) noexcept {
  const float notch_h = sanitize_non_negative(static_cast<float>(safe_top > 0.0 ? safe_top : aux_left.size.height));
  const float notch_min_x = static_cast<float>(CGRectGetMaxX(aux_left));
  const float notch_max_x = static_cast<float>(CGRectGetMinX(aux_right));
  const float vw = sanitize_non_negative(static_cast<float>(view_in_screen.size.width));
  const float vh = sanitize_non_negative(static_cast<float>(view_in_screen.size.height));
  if (notch_h <= 0.0f || notch_max_x <= notch_min_x || vw <= 0.0f || vh <= 0.0f) {
    return nv::host::encode_display_cutout(0, 0, 0, 0, NV_DISPLAY_CUTOUT_KIND_NONE, 0, {}, out);
  }
  const float view_min_x = static_cast<float>(CGRectGetMinX(view_in_screen));
  const float view_max_y = static_cast<float>(CGRectGetMaxY(view_in_screen));
  const float screen_max_y = static_cast<float>(CGRectGetMaxY(screen_frame));
  const float lx0 = std::max(0.0f, notch_min_x - view_min_x);
  const float lx1 = std::min(vw, notch_max_x - view_min_x);
  const float ly0 = std::max(0.0f, view_max_y - screen_max_y);
  const float ly1 = std::min(vh, view_max_y - (screen_max_y - notch_h));
  const float w = lx1 - lx0, h = ly1 - ly0;
  if (w <= 0.5f || h <= 0.5f) {
    return nv::host::encode_display_cutout(0, 0, 0, 0, NV_DISPLAY_CUTOUT_KIND_NONE, 0, {}, out);
  }
  const NvDisplayCutoutRect rect{lx0, ly0, w, h, std::min(10.0f, h * 0.4f),
                                 NV_DISPLAY_CUTOUT_KIND_NOTCH, NV_DISPLAY_CUTOUT_EDGE_TOP, 0u};
  return nv::host::encode_display_cutout(ly1, 0, 0, 0, NV_DISPLAY_CUTOUT_KIND_NOTCH, 0,
                                         std::span<const NvDisplayCutoutRect>(&rect, 1u), out);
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
  bool _hasLastKb, _showInFlight, _interactiveGuideActive, _interactiveDragActive;
  float _lastKeyboardHeight;
  uint8_t _lastKb[NV_WINDOW_KEYBOARD_INSETS_BYTES];
#endif
  __weak NvAppleComponentHost *_host;
  bool _hasLastSafeArea, _hasLastCutout, _invalidated;
  uint8_t _lastSafeArea[NV_WINDOW_SAFE_AREA_INSETS_BYTES];
  uint8_t _lastCutout[NV_DISPLAY_CUTOUT_MAX_BYTES];
  size_t _lastCutoutLen;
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
  if (@available(iOS 15.0, *)) {
    const CGRect guideFrame = view.keyboardLayoutGuide.layoutFrame;
    if (!CGRectIsNull(guideFrame) && !CGRectIsEmpty(guideFrame)) {
      const auto res = nv::apple::compute_keyboard_geometry(nv::apple::KeyboardGeometryInput{
          .view_bounds = view.bounds, .kb_frame_in_view = guideFrame, .is_hide = false,
          .animation_duration_s = 0.0, .interactive_dismiss = true});
      if (!_hasLastKb || std::fabs(res.height - _lastKeyboardHeight) > 0.5f) {
        _interactiveGuideActive = res.height > static_cast<float>(view.safeAreaInsets.bottom) + 1.0f;
        [self _pushKeyboardResult:res];
      }
    } else if (_interactiveGuideActive && _hasLastKb && _lastKeyboardHeight > 0.0f) {
      _interactiveGuideActive = false;
      [self _pushKeyboardResult:nv::apple::KeyboardGeometryResult{
          .height = 0.0f, .animation_duration_ms = 0u,
          .flags = static_cast<uint16_t>(NV_KEYBOARD_INSET_FLAG_INTERACTIVE_DISMISS)}];
    }
  }
  if (!_interactiveDragActive && CACurrentMediaTime() >= _trackingDeadline) {
    [self _stopDisplayLink];
  }
}

- (void)_pushKeyboardResult:(const nv::apple::KeyboardGeometryResult &)res {
  NvAppleComponentHost *host = _host;
  if (host == nil) return;
  uint8_t buf[NV_WINDOW_KEYBOARD_INSETS_BYTES];
  nv::apple::encode_keyboard_insets_le(res.height, res.animation_duration_ms, res.flags, buf);
  if (_hasLastKb && (std::memcmp(_lastKb, buf, sizeof(buf)) == 0 ||
      (buf[4] == 0 && buf[5] == 0 && std::memcmp(_lastKb, buf, 4) == 0 && std::memcmp(_lastKb + 6, buf + 6, 2) == 0))) {
    return;
  }
  if (![host pushHostEvent:NV_EVENT_WINDOW_KEYBOARD_INSETS serviceId:NV_SERVICE_WINDOW bytes:buf length:sizeof(buf)]) {
    return;
  }
  std::memcpy(_lastKb, buf, sizeof(buf));
  _lastKeyboardHeight = res.height;
  _hasLastKb = true;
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
  CGRect localEnd = CGRectZero;
  bool effectiveHide = isHide;
  if (!isHide) {
    NSValue *endVal = info[UIKeyboardFrameEndUserInfoKey];
    const CGRect screenEnd = endVal != nil ? endVal.CGRectValue : CGRectZero;
    if (CGRectIsNull(screenEnd) || CGRectIsEmpty(screenEnd) || screenEnd.size.width <= 0.0 || screenEnd.size.height <= 0.0) {
      effectiveHide = true;
    } else {
      localEnd = [view convertRect:[view.window convertRect:screenEnd fromWindow:nil] fromView:view.window];
    }
  }
  NSNotificationName name = note.name;
  const bool isWill = [name isEqualToString:UIKeyboardWillShowNotification] ||
                      [name isEqualToString:UIKeyboardWillHideNotification] ||
                      [name isEqualToString:UIKeyboardWillChangeFrameNotification];
  const bool isDid = [name isEqualToString:UIKeyboardDidShowNotification] ||
                     [name isEqualToString:UIKeyboardDidHideNotification] ||
                     [name isEqualToString:UIKeyboardDidChangeFrameNotification];
  if (effectiveHide) { _showInFlight = false; _interactiveGuideActive = false; }
  else if ([name isEqualToString:UIKeyboardWillShowNotification]) { _showInFlight = true; _interactiveGuideActive = false; }
  else if ([name isEqualToString:UIKeyboardDidShowNotification] || [name isEqualToString:UIKeyboardDidChangeFrameNotification]) { _showInFlight = false; }
  if (isWill && durSec > 0.0) {
    [self _startDisplayLinkForDuration:durSec];
  } else if (isDid && !_interactiveDragActive) {
    [self _stopDisplayLink];
  }
  nv::apple::KeyboardGeometryInput input{
      .view_bounds = view.bounds, .kb_frame_in_view = localEnd, .is_hide = effectiveHide,
      .animation_duration_s = durSec, .interactive_dismiss = true};
  [self _pushKeyboardResult:nv::apple::compute_keyboard_geometry(input)];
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
  if (view == nil || view.window == nil || _showInFlight) return;
  if (@available(iOS 15.0, *)) {
    const CGRect guideFrame = view.keyboardLayoutGuide.layoutFrame;
    if (CGRectIsNull(guideFrame) || CGRectIsEmpty(guideFrame)) {
      if (_interactiveGuideActive && _hasLastKb && _lastKeyboardHeight > 0.0f) {
        _interactiveGuideActive = false;
        [self _pushKeyboardResult:nv::apple::KeyboardGeometryResult{
            .height = 0.0f, .animation_duration_ms = 0u, .flags = static_cast<uint16_t>(NV_KEYBOARD_INSET_FLAG_INTERACTIVE_DISMISS)}];
      }
      return;
    }
    const auto res = nv::apple::compute_keyboard_geometry(nv::apple::KeyboardGeometryInput{
        .view_bounds = view.bounds, .kb_frame_in_view = guideFrame, .is_hide = false,
        .animation_duration_s = 0.0, .interactive_dismiss = true});
    if (res.height > static_cast<float>(view.safeAreaInsets.bottom) + 1.0f) {
      _interactiveGuideActive = true;
      if (!_hasLastKb || std::fabs(res.height - _lastKeyboardHeight) > 0.5f) [self _pushKeyboardResult:res];
    }
  }
#endif
}

- (BOOL)pushSafeAreaInsets:(UIEdgeInsets)insets {
  NvAppleComponentHost *host = _host;
  if (host == nil) return NO;
  uint8_t buf[NV_WINDOW_SAFE_AREA_INSETS_BYTES];
  nv::apple::encode_safe_area_insets_le(static_cast<float>(insets.top), static_cast<float>(insets.right),
                                        static_cast<float>(insets.bottom), static_cast<float>(insets.left), buf);
  if (_hasLastSafeArea && std::memcmp(_lastSafeArea, buf, sizeof(buf)) == 0) return NO;
  if (![host pushHostEvent:NV_EVENT_WINDOW_SAFE_AREA_INSETS serviceId:NV_SERVICE_WINDOW bytes:buf length:sizeof(buf)]) {
    return NO;
  }
  std::memcpy(_lastSafeArea, buf, sizeof(buf));
  _hasLastSafeArea = true;
  return YES;
}

- (BOOL)pushDisplayCutoutForView:(UIView *)view safeAreaInsets:(UIEdgeInsets)sa {
  NvAppleComponentHost *host = _host;
  if (host == nil || view == nil) return NO;
  const bool isPhone = UIDevice.currentDevice.userInterfaceIdiom == UIUserInterfaceIdiomPhone;
  uint8_t buf[NV_DISPLAY_CUTOUT_MAX_BYTES];
  const size_t len = nv::apple::encode_ios_display_cutout_le(
      view.bounds.size, static_cast<float>(sa.top), static_cast<float>(sa.right),
      static_cast<float>(sa.bottom), static_cast<float>(sa.left), isPhone, buf);
  if (_hasLastCutout && _lastCutoutLen == len && std::memcmp(_lastCutout, buf, len) == 0) return NO;
  if (![host pushHostEvent:NV_EVENT_WINDOW_DISPLAY_CUTOUT serviceId:NV_SERVICE_WINDOW bytes:buf length:len]) {
    return NO;
  }
  std::memcpy(_lastCutout, buf, len);
  _lastCutoutLen = len;
  _hasLastCutout = true;
  return YES;
}

- (BOOL)pushDisplayCutoutForView:(UIView *)view {
  if (view == nil) return NO;
  return [self pushDisplayCutoutForView:view safeAreaInsets:view.safeAreaInsets];
}

@end

#endif
