// Shared AppKit / UIKit helpers for Apple `NativeViewComponent` plugins: iOS fitted-subview
// layout, UIKit button press dispatch, and native control accessibility synchronization.
#pragma once

#ifdef __OBJC__

#import <nv/apple/component_host.h>
#import <nv/apple/component_view_base.h>
#import <nv/apple/node_press.h>

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <string_view>

namespace nv::apple_util {

#if !TARGET_OS_OSX
/// Frames `child` inside `container.bounds` at its clamped `fit` size, aligned to the leading edge
/// (or trailing edge when `rtl` is true) and vertically centered.
inline void layout_fitted_ios_subview(UIView *container, UIView *child, CGSize fit, bool rtl) noexcept {
  const CGRect b = container.bounds;
  if (CGRectIsEmpty(b)) return;
  const CGFloat w = std::min(b.size.width, fit.width > 0.0 ? std::ceil(fit.width) : b.size.width);
  const CGFloat h = std::min(b.size.height, fit.height > 0.0 ? std::ceil(fit.height) : b.size.height);
  const CGFloat x = rtl ? (b.size.width - w) : 0.0;
  const CGFloat y = std::floor((b.size.height - h) * 0.5);
  child.frame = CGRectMake(x, y, w, h);
}

/// Shared UIKit `UIButton` action dispatcher (skips programmatic syncs and already-handled raw pointer releases).
inline void dispatch_uikit_button_press(NvAppleComponentHost *host, uint32_t node_id, BOOL press_enabled,
                                        BOOL syncing, UIButton *sender) {
  if (syncing || [host consumeRawPointerRelease]) return;
  const CGPoint mid =
      sender != nil ? CGPointMake(CGRectGetMidX(sender.bounds), CGRectGetMidY(sender.bounds)) : CGPointZero;
  nv::apple::dispatch_control_press(host, node_id, press_enabled, mid);
}
#endif

struct NativeControlA11ySpec {
  std::string_view label;
  bool interactive = true;
  bool numeric = false;
  float lo = 0.0f;
  float hi = 0.0f;
  float value_now = 0.0f;
  NSString *string_value = nil;
  nv::apple::A11yRole default_role = nv::apple::A11yRole::Button;
  bool skip_ios_leaf_traits = false;
  bool skip_ios_default_value = false;
#if TARGET_OS_OSX
  NSAccessibilityRole mac_role = nil;
#else
  UIAccessibilityTraits ios_default_trait = UIAccessibilityTraitNone;
#endif
};

/// Synchronizes AppKit / UIKit accessibility attributes for native picker and adjustable controls.
inline void apply_native_control_accessibility(NvPlatformView *view, const nv::apple::NodeSemantics *sem,
                                               const NativeControlA11ySpec &spec) {
  if (view == nil) return;
  const bool hidden = sem != nullptr && sem->hidden;
  const bool explicit_role = sem != nullptr && sem->explicit_role;
  const bool explicit_label = sem != nullptr && sem->has_explicit_label;
  const bool explicit_value = sem != nullptr && sem->has_explicit_value;
  const bool has_value_now = sem != nullptr && sem->value_now.has_value() && std::isfinite(*sem->value_now);
  const bool has_value_min = sem != nullptr && sem->value_min.has_value() && std::isfinite(*sem->value_min);
  const bool has_value_max = sem != nullptr && sem->value_max.has_value() && std::isfinite(*sem->value_max);
  const bool default_role =
      sem == nullptr || sem->role == nv::apple::A11yRole::Group || sem->role == spec.default_role;

#if TARGET_OS_OSX
  if (!hidden && !explicit_role && default_role) {
    view.accessibilityElement = YES;
    if (spec.mac_role != nil) view.accessibilityRole = spec.mac_role;
  }
  if (!hidden && !explicit_label) {
    view.accessibilityLabel = spec.label.empty() ? nil : nv::apple::nsstring_or_nil_from_utf8(spec.label);
  }
  view.accessibilityEnabled = spec.interactive ? YES : NO;
  if (!hidden && !explicit_value) {
    if (spec.numeric) {
      view.accessibilityMinValue = @(static_cast<double>(has_value_min ? *sem->value_min : spec.lo));
      view.accessibilityMaxValue = @(static_cast<double>(has_value_max ? *sem->value_max : spec.hi));
      view.accessibilityValue = @(static_cast<double>(has_value_now ? *sem->value_now : spec.value_now));
    } else {
      view.accessibilityValue = spec.string_value;
    }
  }
#else
  (void)has_value_min;
  (void)has_value_max;
  view.accessibilityElementsHidden = hidden ? YES : NO;
  if (hidden) {
    view.isAccessibilityElement = NO;
    view.accessibilityLabel = nil;
    view.accessibilityHint = nil;
    view.accessibilityValue = nil;
    return;
  }
  if (!spec.skip_ios_leaf_traits) {
    if (!explicit_role && default_role) {
      view.isAccessibilityElement = YES;
      view.accessibilityTraits |= spec.ios_default_trait;
    }
    UIAccessibilityTraits traits = view.accessibilityTraits;
    if (!spec.interactive) traits |= UIAccessibilityTraitNotEnabled;
    else traits &= ~UIAccessibilityTraitNotEnabled;
    view.accessibilityTraits = traits;
  } else {
    view.isAccessibilityElement = NO;
  }
  if (explicit_label) {
    view.accessibilityLabel = nv::apple::nsstring_or_nil_from_utf8(sem->label);
  } else {
    view.accessibilityLabel = spec.label.empty() ? nil : nv::apple::nsstring_or_nil_from_utf8(spec.label);
  }
  view.accessibilityHint =
      (sem != nullptr && !sem->hint.empty()) ? nv::apple::nsstring_or_nil_from_utf8(sem->hint) : nil;
  if (explicit_value) {
    view.accessibilityValue = nv::apple::nsstring_or_nil_from_utf8(sem->value) ?: @"";
  } else if (!spec.skip_ios_default_value) {
    if (spec.numeric) {
      view.accessibilityValue =
          [NSString stringWithFormat:@"%g", static_cast<double>(has_value_now ? *sem->value_now : spec.value_now)];
    } else {
      view.accessibilityValue = spec.string_value;
    }
  }
#endif
}

/// Applies accessibility attributes for native date/time picker controls (`UIDatePicker` / `NSDatePicker`).
inline void apply_picker_control_accessibility(NvPlatformView *view, const nv::apple::NodeSemantics *sem,
                                               std::string_view label, std::string_view placeholder,
                                               NSString *formatted_value, bool interactive) {
  NSString *valStr = formatted_value;
  if (valStr == nil && !placeholder.empty()) {
    valStr = nv::apple::nsstring_or_nil_from_utf8(placeholder);
  }
  NativeControlA11ySpec spec{};
  spec.label = label;
  spec.interactive = interactive;
  spec.string_value = valStr;
  spec.default_role = nv::apple::A11yRole::Button;
#if !TARGET_OS_OSX
#if !TARGET_OS_TV
  const bool is_native_picker = [view isKindOfClass:[UIDatePicker class]];
#else
  const bool is_native_picker = false;
#endif
  spec.skip_ios_leaf_traits = is_native_picker;
  spec.skip_ios_default_value = is_native_picker;
  spec.ios_default_trait = UIAccessibilityTraitButton;
#endif
  apply_native_control_accessibility(view, sem, spec);
}

/// Applies accessibility attributes for native numeric adjustable controls (`slider` / `stepper`).
inline void apply_adjustable_control_accessibility(NvPlatformView *view, const nv::apple::NodeSemantics *sem,
                                                   std::string_view label, bool interactive, float lo, float hi,
                                                   float value_now, bool is_stepper) {
  NativeControlA11ySpec spec{};
  spec.label = label;
  spec.interactive = interactive;
  spec.numeric = true;
  spec.lo = lo;
  spec.hi = hi;
  spec.value_now = value_now;
  spec.default_role = nv::apple::A11yRole::Slider;
#if TARGET_OS_OSX
  spec.mac_role = is_stepper ? NSAccessibilityIncrementorRole : NSAccessibilitySliderRole;
#else
#if !TARGET_OS_TV
  spec.skip_ios_leaf_traits = is_stepper && [view isKindOfClass:[UIStepper class]];
#else
  (void)is_stepper;
  spec.skip_ios_leaf_traits = false;
#endif
  spec.ios_default_trait = UIAccessibilityTraitAdjustable;
#endif
  apply_native_control_accessibility(view, sem, spec);
}

}  // namespace nv::apple_util

#endif  // __OBJC__
