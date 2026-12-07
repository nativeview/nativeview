/* Internal shared state and helpers for the Win32 + portable C11 app-scene OS core. */
#ifndef NV_APP_SCENE_WINDOWS_INTERNAL_H
#define NV_APP_SCENE_WINDOWS_INTERNAL_H

#include <nv/app_scene/windows/shell_core.h>

#ifdef _WIN32
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#endif

#define NV_AS_WIN_MAX_BADGE_BYTES 64u

struct NvAsWinCore {
  void* owner_hwnd;
  uint8_t presence;
  uint8_t has_badge;
  size_t badge_len;
  uint8_t badge_utf8[NV_AS_WIN_MAX_BADGE_BYTES + 1u];
  nv_as_win_wake_cb wake_cb;
  void* wake_ctx;
#ifdef _WIN32
  CRITICAL_SECTION lock;
  HWND ui_hwnd;
  DWORD ui_tid;
  volatile LONG wake_pending;
  uint8_t alive;
  HICON overlay_icon;
  uint8_t com_initialized;
#endif
};

#ifdef _WIN32
static inline void nv_as_win_lock(const NvAsWinCore* core) {
  EnterCriticalSection((CRITICAL_SECTION*)&core->lock);
}

static inline void nv_as_win_unlock(const NvAsWinCore* core) {
  LeaveCriticalSection((CRITICAL_SECTION*)&core->lock);
}
#endif

#endif /* NV_APP_SCENE_WINDOWS_INTERNAL_H */
