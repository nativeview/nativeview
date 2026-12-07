#import <nv/apple/keyboard_observer.h>
#import <nv/apple/component_host.h>

#include <nv/host/api.h>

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

}  // namespace nv::apple

#if !TARGET_OS_OSX

@implementation NvAppleKeyboardObserver {
  __weak UIView *_view;
  __weak NvAppleComponentHost *_host;
  bool _hasLastKb;
  float _lastKeyboardHeight;
  uint8_t _lastKb[NV_WINDOW_KEYBOARD_INSETS_BYTES];
  bool _hasLastSafeArea;
  uint8_t _lastSafeArea[NV_WINDOW_SAFE_AREA_INSETS_BYTES];
  bool _invalidated;
}

- (instancetype)initWithView:(UIView *)view host:(NvAppleComponentHost *)host {
  if ((self = [super init])) {
    _view = view;
    _host = host;
    if (@available(iOS 15.0, *)) {
      view.keyboardLayoutGuide.followsUndockedKeyboard = NO;
    }
    NSNotificationCenter *nc = [NSNotificationCenter defaultCenter];
    [nc addObserver:self
           selector:@selector(_handleKeyboardNotification:)
               name:UIKeyboardWillShowNotification
             object:nil];
    [nc addObserver:self
           selector:@selector(_handleKeyboardNotification:)
               name:UIKeyboardDidShowNotification
             object:nil];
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
    [nc addObserver:self
           selector:@selector(_handleKeyboardHideNotification:)
               name:UIKeyboardDidHideNotification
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

- (void)_pushKeyboardResult:(const nv::apple::KeyboardGeometryResult &)res {
  NvAppleComponentHost *host = _host;
  if (host == nil) return;
  uint8_t buf[NV_WINDOW_KEYBOARD_INSETS_BYTES];
  nv::apple::encode_keyboard_insets_le(res.height, res.animation_duration_ms, res.flags, buf);
  if (_hasLastKb && std::memcmp(_lastKb, buf, sizeof(buf)) == 0) return;
  std::memcpy(_lastKb, buf, sizeof(buf));
  _lastKeyboardHeight = res.height;
  _hasLastKb = true;
  (void)[host pushHostEvent:NV_EVENT_WINDOW_KEYBOARD_INSETS
                  serviceId:NV_SERVICE_WINDOW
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
  bool effectiveHide = isHide;
  if (!isHide) {
    NSValue *endVal = info[UIKeyboardFrameEndUserInfoKey];
    if (endVal == nil) {
      // Treat missing/empty-frame keyboard show notifications as hide (RN #59559).
      effectiveHide = true;
    } else {
      const CGRect screenEnd = endVal.CGRectValue;
      if (CGRectIsNull(screenEnd) || CGRectIsEmpty(screenEnd) ||
          screenEnd.size.width <= 0.0 || screenEnd.size.height <= 0.0) {
        effectiveHide = true;
      } else {
        const CGRect windowEnd = [view.window convertRect:screenEnd fromWindow:nil];
        localEnd = [view convertRect:windowEnd fromView:view.window];
      }
    }
  }

  nv::apple::KeyboardGeometryInput input{};
  input.view_bounds = view.bounds;
  input.kb_frame_in_view = localEnd;
  input.is_hide = effectiveHide;
  input.animation_duration_s = durNum != nil ? durNum.doubleValue : 0.0;
  input.interactive_dismiss = true;
  [self _pushKeyboardResult:nv::apple::compute_keyboard_geometry(input)];
}

- (void)syncInteractiveKeyboardLayoutGuide {
  UIView *view = _view;
  if (view == nil || view.window == nil) return;
  if (@available(iOS 15.0, *)) {
    const CGRect guideFrame = view.keyboardLayoutGuide.layoutFrame;
    if (CGRectIsNull(guideFrame) || CGRectIsEmpty(guideFrame)) {
      if (_hasLastKb && _lastKeyboardHeight > 0.0f) {
        nv::apple::KeyboardGeometryResult hide{};
        hide.flags = static_cast<uint16_t>(NV_KEYBOARD_INSET_FLAG_INTERACTIVE_DISMISS);
        [self _pushKeyboardResult:hide];
      }
      return;
    }
    nv::apple::KeyboardGeometryInput input{};
    input.view_bounds = view.bounds;
    input.kb_frame_in_view = guideFrame;
    input.is_hide = false;
    input.animation_duration_s = 0.0;
    input.interactive_dismiss = true;
    const auto res = nv::apple::compute_keyboard_geometry(input);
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
  NvAppleComponentHost *host = _host;
  if (host == nil) return;
  uint8_t buf[NV_WINDOW_SAFE_AREA_INSETS_BYTES];
  nv::apple::encode_safe_area_insets_le(
      static_cast<float>(insets.top),
      static_cast<float>(insets.right),
      static_cast<float>(insets.bottom),
      static_cast<float>(insets.left),
      buf);
  if (_hasLastSafeArea && std::memcmp(_lastSafeArea, buf, sizeof(buf)) == 0) return;
  std::memcpy(_lastSafeArea, buf, sizeof(buf));
  _hasLastSafeArea = true;
  (void)[host pushHostEvent:NV_EVENT_WINDOW_SAFE_AREA_INSETS
                  serviceId:NV_SERVICE_WINDOW
                      bytes:buf
                     length:sizeof(buf)];
}

@end

#endif
