/* NV host runtime: monotonic milliseconds for C11 OS cores (deadlines and timeouts that must not
 * follow wall-clock changes). POSIX `CLOCK_MONOTONIC`, Win32 `GetTickCount64`. */
#ifndef NV_HOST_MONOTONIC_H
#define NV_HOST_MONOTONIC_H

#include <stdint.h>

#if defined(_WIN32)
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <windows.h>
#else
#include <time.h>
#endif

/* Milliseconds on a monotonic clock with an unspecified epoch (0 when the clock is unavailable). */
static inline int64_t nv_monotonic_ms(void) {
#if defined(_WIN32)
  return (int64_t)GetTickCount64();
#else
  struct timespec ts;
  if (clock_gettime(CLOCK_MONOTONIC, &ts) != 0) return 0;
  return (int64_t)ts.tv_sec * 1000 + (int64_t)(ts.tv_nsec / 1000000L);
#endif
}

#endif /* NV_HOST_MONOTONIC_H */
