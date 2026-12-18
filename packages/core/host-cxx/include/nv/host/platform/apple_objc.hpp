// NV host runtime: Objective-C++ helpers shared by every Apple host and module leaf (AppKit /
// UIKit): UTF-8 <-> `NSString` conversion, main-queue marshaling, and packed-RGBA colors. Only
// Objective-C++ translation units see the declarations; plain C++ includes compile it as empty.
#pragma once

#ifdef __OBJC__

#if !__has_feature(objc_arc)
#error "nv/host/platform/apple_objc.hpp requires Objective-C ARC (-fobjc-arc)"
#endif

#import <Foundation/Foundation.h>
#import <TargetConditionals.h>
#import <dispatch/dispatch.h>
#if TARGET_OS_OSX
#import <AppKit/NSColor.h>
#elif TARGET_OS_IPHONE
#import <UIKit/UIColor.h>
#endif

#include <cstdint>
#include <exception>
#include <optional>
#include <string>
#include <string_view>
#include <type_traits>
#include <utility>

namespace nv::host::apple {

/// `sv` as an `NSString`: `@""` when empty, `nil` when it is not valid UTF-8.
[[nodiscard]] inline NSString* _Nullable nsstring_try_from_utf8(std::string_view sv) {
  if (sv.empty()) return @"";
  return [[NSString alloc] initWithBytes:sv.data() length:sv.size() encoding:NSUTF8StringEncoding];
}

/// `sv` as an `NSString`; `@""` when empty or not valid UTF-8.
[[nodiscard]] inline NSString* _Nonnull nsstring_from_utf8_or_empty(std::string_view sv) {
  NSString* s = nsstring_try_from_utf8(sv);
  return s != nil ? s : @"";
}

/// `sv` as an `NSString`; `nil` when empty or not valid UTF-8.
[[nodiscard]] inline NSString* _Nullable nsstring_or_nil_from_utf8(std::string_view sv) {
  return sv.empty() ? nil : nsstring_try_from_utf8(sv);
}

/// `str` as UTF-8 (embedded NULs kept); empty for `nil`, empty, or unencodable strings (including
/// lone UTF-16 surrogates). Single `std::string` allocation with zero autoreleased `NSData`.
[[nodiscard]] inline std::string utf8_from_nsstring(NSString* _Nullable str) {
  if (str == nil || str.length == 0u) return {};
  const NSUInteger len = [str lengthOfBytesUsingEncoding:NSUTF8StringEncoding];
  if (len == 0u) return {};
  std::string out(static_cast<size_t>(len), '\0');
  NSUInteger used = 0u;
  NSRange rem = NSMakeRange(0u, 0u);
  const BOOL ok = [str getBytes:out.data()
                      maxLength:len
                     usedLength:&used
                       encoding:NSUTF8StringEncoding
                        options:0
                          range:NSMakeRange(0u, str.length)
                 remainingRange:&rem];
  if (!ok || rem.length != 0u) return {};
  out.resize(static_cast<size_t>(used));
  return out;
}

/// The shared Gregorian calendar fixed to UTC (wire dates and times carry no time zone).
[[nodiscard]] inline NSCalendar* _Nonnull utc_gregorian_calendar() {
  static NSCalendar* cal = nil;
  static dispatch_once_t once;
  dispatch_once(&once, ^{
    cal = [[NSCalendar alloc] initWithCalendarIdentifier:NSCalendarIdentifierGregorian];
    cal.timeZone = [NSTimeZone timeZoneForSecondsFromGMT:0];
  });
  return cal;
}

/// Runs `fn()` on the main thread and returns its result: inline when already there, otherwise
/// through `dispatch_sync` on the main queue, rethrowing any exception `fn` raised on the caller.
template <typename Fn>
auto run_on_main_sync(Fn&& fn) -> std::invoke_result_t<Fn> {
  using R = std::invoke_result_t<Fn>;
  static_assert(!std::is_reference_v<R>, "run_on_main_sync does not support reference return types");
  if ([NSThread isMainThread]) return std::forward<Fn>(fn)();
  std::exception_ptr error;
  auto* error_ptr = &error;
  auto* fn_ptr = &fn;
  if constexpr (std::is_void_v<R>) {
    dispatch_sync(dispatch_get_main_queue(), ^{
      try {
        std::forward<Fn>(*fn_ptr)();
      } catch (...) {
        *error_ptr = std::current_exception();
      }
    });
    if (error) std::rethrow_exception(error);
  } else {
    std::optional<std::remove_cv_t<R>> result;
    auto* result_ptr = &result;
    dispatch_sync(dispatch_get_main_queue(), ^{
      try {
        result_ptr->emplace(std::forward<Fn>(*fn_ptr)());
      } catch (...) {
        *error_ptr = std::current_exception();
      }
    });
    if (error) std::rethrow_exception(error);
    return std::move(*result);
  }
}

/// Runs `block` on the main thread: inline when already there, otherwise queued (`dispatch_async`).
inline void run_on_main_async(void (^_Nonnull block)(void)) {
  if ([NSThread isMainThread]) {
    block();
  } else {
    dispatch_async(dispatch_get_main_queue(), block);
  }
}

#if TARGET_OS_OSX || TARGET_OS_IPHONE
#if TARGET_OS_OSX
using PlatformColor = NSColor;
#else
using PlatformColor = UIColor;
#endif

/// Packed little-endian RGBA8888 (`0xAABBGGRR`: R in the low byte, A in the high byte) as an
/// sRGB `NSColor` / `UIColor`.
[[nodiscard]] inline PlatformColor* _Nonnull color_from_rgba(uint32_t rgba) {
  const CGFloat r = static_cast<CGFloat>(rgba & 0xFFu) / 255.0;
  const CGFloat g = static_cast<CGFloat>((rgba >> 8u) & 0xFFu) / 255.0;
  const CGFloat b = static_cast<CGFloat>((rgba >> 16u) & 0xFFu) / 255.0;
  const CGFloat a = static_cast<CGFloat>((rgba >> 24u) & 0xFFu) / 255.0;
#if TARGET_OS_OSX
  return [NSColor colorWithSRGBRed:r green:g blue:b alpha:a];
#else
  return [UIColor colorWithRed:r green:g blue:b alpha:a];
#endif
}
#endif

}  // namespace nv::host::apple

#endif  // __OBJC__
