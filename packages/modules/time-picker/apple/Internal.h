#pragma once

#import <Foundation/Foundation.h>

#include <nv/host/platform/apple_objc.hpp>
#include <nv/time_picker/state.hpp>

#include <algorithm>
#include <cstdint>
#include <limits>
#include <optional>
#include <utility>

namespace nv::time_picker::apple {

/// Maps `step_seconds` to a valid UIKit `UIDatePicker.minuteInterval` in `1..=30` dividing `60`.
/// Returns `1` whenever `shows_seconds(step_seconds)` is true so non-minute steps never make
/// intermediate minutes unreachable on iOS.
[[nodiscard]] constexpr NSInteger ios_minute_interval(uint32_t step_seconds) noexcept {
  if (shows_seconds(step_seconds)) return 1;
  const uint32_t normalized = normalize_step_seconds(step_seconds);
  const uint32_t mins = std::clamp(normalized / 60u, 1u, 30u);
  constexpr uint32_t kDivisors[] = {1u, 2u, 3u, 4u, 5u, 6u, 10u, 12u, 15u, 20u, 30u};
  uint32_t best = 1u;
  uint32_t best_dist = std::numeric_limits<uint32_t>::max();
  for (uint32_t d : kDivisors) {
    const uint32_t dist = d > mins ? (d - mins) : (mins - d);
    if (dist < best_dist) {
      best_dist = dist;
      best = d;
    }
  }
  return static_cast<NSInteger>(best);
}

inline NSLocale *_Nonnull locale_for_clock(bool use_24h) {
  static NSLocale *loc24 = nil;
  static NSLocale *loc12 = nil;
  static dispatch_once_t onceToken;
  dispatch_once(&onceToken, ^{
    loc24 = [NSLocale localeWithLocaleIdentifier:@"en_GB"];
    loc12 = [NSLocale localeWithLocaleIdentifier:@"en_US"];
  });
  return use_24h ? loc24 : loc12;
}

inline NSDate *_Nullable nsdate_from_seconds(int32_t secs) {
  const auto wt = unpack_time(secs);
  if (!wt) return nil;
  NSCalendar *cal = nv::host::apple::utc_gregorian_calendar();
  NSDateComponents *dc = [[NSDateComponents alloc] init];
  dc.calendar = cal;
  dc.timeZone = cal.timeZone;
  dc.era = 1;
  dc.year = 2000;
  dc.month = 1;
  dc.day = 1;
  dc.hour = wt->hour;
  dc.minute = wt->minute;
  dc.second = wt->second;
  return [cal dateFromComponents:dc];
}

inline int32_t seconds_from_nsdate(NSDate *_Nullable date) noexcept {
  if (date == nil) return kTimeNone;
  NSCalendar *cal = nv::host::apple::utc_gregorian_calendar();
  NSDateComponents *dc =
      [cal components:(NSCalendarUnitHour | NSCalendarUnitMinute | NSCalendarUnitSecond) fromDate:date];
  if (dc.hour < 0 || dc.hour >= 24 || dc.minute < 0 || dc.minute >= 60 || dc.second < 0 || dc.second >= 60) {
    return kTimeNone;
  }
  return pack_time(static_cast<uint8_t>(dc.hour), static_cast<uint8_t>(dc.minute),
                   static_cast<uint8_t>(dc.second))
      .value_or(kTimeNone);
}

inline int32_t display_seconds_for(int32_t secs, int32_t lo, int32_t hi) noexcept {
  const int32_t clamped = clamp_time(secs, lo, hi);
  if (clamped != kTimeNone) return clamped;
  if (lo != kTimeNone) return lo;
  if (hi != kTimeNone) return hi;
  return 0;
}

inline NSDate *_Nonnull display_nsdate_for(int32_t secs, int32_t lo, int32_t hi) {
  NSDate *d = nsdate_from_seconds(display_seconds_for(secs, lo, hi));
  return d != nil ? d : [NSDate dateWithTimeIntervalSinceReferenceDate:0];
}

inline NSString *_Nullable format_display_time_nsstring(int32_t secs, bool use_24h, bool include_seconds) {
  const auto wt = unpack_time(secs);
  if (!wt) return nil;
  char buf[12]{};
  size_t len = 0u;
  if (use_24h) {
    buf[len++] = static_cast<char>('0' + (wt->hour / 10u));
    buf[len++] = static_cast<char>('0' + (wt->hour % 10u));
  } else {
    const uint8_t h12 = (wt->hour % 12u) == 0u ? 12u : static_cast<uint8_t>(wt->hour % 12u);
    if (h12 >= 10u) buf[len++] = static_cast<char>('0' + (h12 / 10u));
    buf[len++] = static_cast<char>('0' + (h12 % 10u));
  }
  buf[len++] = ':';
  buf[len++] = static_cast<char>('0' + (wt->minute / 10u));
  buf[len++] = static_cast<char>('0' + (wt->minute % 10u));
  if (include_seconds) {
    buf[len++] = ':';
    buf[len++] = static_cast<char>('0' + (wt->second / 10u));
    buf[len++] = static_cast<char>('0' + (wt->second % 10u));
  }
  if (!use_24h) {
    buf[len++] = ' ';
    buf[len++] = wt->hour >= 12u ? 'P' : 'A';
    buf[len++] = 'M';
  }
  return [[NSString alloc] initWithBytes:buf length:len encoding:NSUTF8StringEncoding];
}

}  // namespace nv::time_picker::apple
