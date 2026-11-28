#import "NveAppleKeyboardObserver.h"
#import "NveAppleComponentHost.h"

#include <algorithm>
#include <cmath>
#include <cstring>

namespace nve::apple {

namespace {

inline float sanitize_non_negative(float v) noexcept {
  return (std::isfinite(v) && v > 0.0f) ? v : 0.0f;
}

inline void write_u16_le(uint8_t *dst, uint16_t v) noexcept {
  dst[0] = static_cast<uint8_t>(v & 0xFFu);
  dst[1] = static_cast<uint8_t>((v >> 8u) & 0xFFu);
}

inline void write_f32_le(uint8_t *dst, float v) noexcept {
  uint32_t bits = 0u;
  std::memcpy(&bits, &v, sizeof(bits));
  dst[0] = static_cast<uint8_t>(bits & 0xFFu);
  dst[1] = static_cast<uint8_t>((bits >> 8u) & 0xFFu);
  dst[2] = static_cast<uint8_t>((bits >> 16u) & 0xFFu);
  dst[3] = static_cast<uint8_t>((bits >> 24u) & 0xFFu);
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
      in.interactive_dismiss ? static_cast<uint16_t>(NVE_KEYBOARD_INSET_FLAG_INTERACTIVE_DISMISS) : 0u;
  res.flags = interactive_bit;

  if (in.is_hide || CGRectIsNull(in.view_bounds) || CGRectIsEmpty(in.view_bounds) ||
      CGRectIsNull(in.kb_frame_in_view) || CGRectIsEmpty(in.kb_frame_in_view)) {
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
  res.flags = static_cast<uint16_t>(NVE_KEYBOARD_INSET_FLAG_VISIBLE) | interactive_bit;
  return res;
}

void encode_keyboard_insets_le(
    float height,
    uint16_t animation_duration_ms,
    uint16_t flags,
    uint8_t out[NVE_WINDOW_KEYBOARD_INSETS_BYTES]) noexcept {
  write_f32_le(out, sanitize_non_negative(height));
  write_u16_le(out + 4, animation_duration_ms);
  write_u16_le(out + 6, flags);
}

void encode_safe_area_insets_le(
    float top,
    float right,
    float bottom,
    float left,
    uint8_t out[NVE_WINDOW_SAFE_AREA_INSETS_BYTES]) noexcept {
  write_f32_le(out, sanitize_non_negative(top));
  write_f32_le(out + 4, sanitize_non_negative(right));
  write_f32_le(out + 8, sanitize_non_negative(bottom));
  write_f32_le(out + 12, sanitize_non_negative(left));
}

}  // namespace nve::apple

#if !TARGET_OS_OSX

@implementation NveAppleKeyboardObserver {
  __weak UIView *_view;
  __weak NveAppleComponentHost *_host;
  bool _hasLastKb;
  float _lastKeyboardHeight;
  uint8_t _lastKb[NVE_WINDOW_KEYBOARD_INSETS_BYTES];
  bool _hasLastSafeArea;
  uint8_t _lastSafeArea[NVE_WINDOW_SAFE_AREA_INSETS_BYTES];
  bool _invalidated;
}

- (instancetype)initWithView:(UIView *)view host:(NveAppleComponentHost *)host {
  if ((self = [super init])) {
    _view = view;
    _host = host;
    if (@available(iOS 15.0, *)) {
      view.keyboardLayoutGuide.followsUndockedKeyboard = NO;
    }
    NSNotificationCenter *nc = [NSNotificationCenter defaultCenter];
    [nc addObserver:self
           selector:@selector(_handleKeyboardNotification:)
               name:UIKeyboardWillChangeFrameNotification
             object:nil];
    [nc addObserver:self
           selector:@selector(_handleKeyboardNotification:)
               name:UIKeyboardDidChangeFrameNotification
             object:nil];
    [nc addObserver:self
           selector:@selector(_handleKeyboardHideNotification:)
               name:UIKeyboardWillHideNotification
             object:nil];
  }
  return self;
}

- (void)dealloc {
  [self invalidate];
}

- (void)invalidate {
  if (_invalidated) return;
  _invalidated = true;
  [[NSNotificationCenter defaultCenter] removeObserver:self];
}

- (void)_pushKeyboardResult:(const nve::apple::KeyboardGeometryResult &)res {
  NveAppleComponentHost *host = _host;
  if (host == nil) return;
  uint8_t buf[NVE_WINDOW_KEYBOARD_INSETS_BYTES];
  nve::apple::encode_keyboard_insets_le(res.height, res.animation_duration_ms, res.flags, buf);
  if (_hasLastKb && std::memcmp(_lastKb, buf, sizeof(buf)) == 0) return;
  std::memcpy(_lastKb, buf, sizeof(buf));
  _lastKeyboardHeight = res.height;
  _hasLastKb = true;
  (void)[host pushHostEvent:NVE_EVENT_WINDOW_KEYBOARD_INSETS
                  serviceId:NVE_SERVICE_WINDOW
                      bytes:buf
                     length:sizeof(buf)];
}

- (void)_handleKeyboardNotification:(NSNotification *)note {
  [self _processNotification:note isHide:false];
}

- (void)_handleKeyboardHideNotification:(NSNotification *)note {
  [self _processNotification:note isHide:true];
}

- (void)_processNotification:(NSNotification *)note isHide:(bool)isHide {
  UIView *view = _view;
  if (view == nil || view.window == nil) return;
  NSDictionary *info = note.userInfo;
  NSNumber *durNum = info[UIKeyboardAnimationDurationUserInfoKey];
  CGRect localEnd = CGRectZero;
  if (!isHide) {
    NSValue *endVal = info[UIKeyboardFrameEndUserInfoKey];
    if (endVal == nil) return;
    const CGRect screenEnd = endVal.CGRectValue;
    const CGRect windowEnd = [view.window convertRect:screenEnd fromWindow:nil];
    localEnd = [view convertRect:windowEnd fromView:view.window];
  }

  nve::apple::KeyboardGeometryInput input{};
  input.view_bounds = view.bounds;
  input.kb_frame_in_view = localEnd;
  input.is_hide = isHide;
  input.animation_duration_s = durNum != nil ? durNum.doubleValue : 0.0;
  input.interactive_dismiss = true;
  [self _pushKeyboardResult:nve::apple::compute_keyboard_geometry(input)];
}

- (void)syncInteractiveKeyboardLayoutGuide {
  UIView *view = _view;
  if (view == nil || view.window == nil) return;
  if (@available(iOS 15.0, *)) {
    const CGRect guideFrame = view.keyboardLayoutGuide.layoutFrame;
    if (CGRectIsEmpty(guideFrame)) return;
    nve::apple::KeyboardGeometryInput input{};
    input.view_bounds = view.bounds;
    input.kb_frame_in_view = guideFrame;
    input.is_hide = false;
    input.animation_duration_s = 0.0;
    input.interactive_dismiss = true;
    const auto res = nve::apple::compute_keyboard_geometry(input);
    // Only forward interactive drag height changes beyond the resting bottom safe-area inset so
    // `layoutSubviews` never clobbers an animated show's `animation_duration_ms` with `0`.
    const CGFloat bottomSafe = view.safeAreaInsets.bottom;
    if (res.height > static_cast<float>(bottomSafe) + 1.0f &&
        (!_hasLastKb || std::fabs(res.height - _lastKeyboardHeight) > 0.5f)) {
      [self _pushKeyboardResult:res];
    }
  }
}

- (void)pushSafeAreaInsets:(UIEdgeInsets)insets {
  NveAppleComponentHost *host = _host;
  if (host == nil) return;
  uint8_t buf[NVE_WINDOW_SAFE_AREA_INSETS_BYTES];
  nve::apple::encode_safe_area_insets_le(
      static_cast<float>(insets.top),
      static_cast<float>(insets.right),
      static_cast<float>(insets.bottom),
      static_cast<float>(insets.left),
      buf);
  if (_hasLastSafeArea && std::memcmp(_lastSafeArea, buf, sizeof(buf)) == 0) return;
  std::memcpy(_lastSafeArea, buf, sizeof(buf));
  _hasLastSafeArea = true;
  (void)[host pushHostEvent:NVE_EVENT_WINDOW_SAFE_AREA_INSETS
                  serviceId:NVE_SERVICE_WINDOW
                      bytes:buf
                     length:sizeof(buf)];
}

@end

#endif
