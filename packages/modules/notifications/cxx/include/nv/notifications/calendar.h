/* Calendar trigger math shared by the C notification cores (Linux scheduler, Windows toasts).
 * Local wall time via `localtime_r` / `localtime_s` + `mktime`, so DST changes keep the authored
 * `hour:minute`. Translation units must define `_POSIX_C_SOURCE` (POSIX) before any include. */
#ifndef NV_NOTIFICATIONS_CALENDAR_H
#define NV_NOTIFICATIONS_CALENDAR_H

#include <stdint.h>
#include <time.h>

#ifdef __cplusplus
extern "C" {
#endif

static inline int nv_notif_local_tm(time_t t, struct tm* out) {
#if defined(_WIN32)
  return localtime_s(out, &t) == 0;
#else
  return localtime_r(&t, out) != NULL;
#endif
}

/* Unix ms of the first local `hour:minute` (on ISO `weekday` 1 = Monday .. 7 = Sunday, or any
 * day when `weekday == 0`) strictly after `after_ms`; -1 when the local time is unrepresentable.
 * A wall time inside a spring-forward gap resolves to the time `mktime` normalizes it to. */
static inline int64_t nv_notif_calendar_after(uint8_t hour, uint8_t minute, uint8_t weekday,
                                              int64_t after_ms) {
  const int64_t secs = after_ms / 1000 - ((after_ms % 1000 != 0 && after_ms < 0) ? 1 : 0);
  struct tm base;
  if (!nv_notif_local_tm((time_t)secs, &base)) return -1;
  for (int day = 0; day <= 8; ++day) {
    struct tm c = base;
    c.tm_mday += day;
    c.tm_hour = hour;
    c.tm_min = minute;
    c.tm_sec = 0;
    c.tm_isdst = -1;
    time_t at = mktime(&c);
    if (at == (time_t)-1) {
      /* Some C libraries reject a wall time inside a spring-forward gap: use the first valid
       * minute after the gap (the top of the next hour). */
      c = base;
      c.tm_mday += day;
      c.tm_hour = hour + 1;
      c.tm_min = 0;
      c.tm_sec = 0;
      c.tm_isdst = -1;
      at = mktime(&c);
      if (at == (time_t)-1) continue;
    }
    if (weekday != 0u && ((c.tm_wday == 0) ? 7 : c.tm_wday) != (int)weekday) continue;
    if ((int64_t)at > INT64_MAX / 1000 || (int64_t)at < INT64_MIN / 1000) return -1;
    if ((int64_t)at * 1000 > after_ms) return (int64_t)at * 1000;
  }
  return -1;
}

#ifdef __cplusplus
}
#endif

#endif /* NV_NOTIFICATIONS_CALENDAR_H */
