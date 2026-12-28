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

#ifdef _WIN32
#define NV_AS_WIN_WM_PROGRESS (WM_APP + 0x4F3)
#ifdef NV_APP_SCENE_WIN_RUST_BUILD
#define nv_as_win_flush_progress nv_as_win_rs_flush_progress
#define nv_as_win_release_taskbar nv_as_win_rs_release_taskbar
#define nv_as_win_end_taskbar_call nv_as_win_rs_end_taskbar_call
#endif
void nv_as_win_flush_progress(NvAsWinCore* core);
void nv_as_win_release_taskbar(NvAsWinCore* core);
void nv_as_win_end_taskbar_call(NvAsWinCore* core);
#endif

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
  uint8_t progress_visible, progress_busy, progress_failed, progress_paused, percent;
  struct ITaskbarList3* taskbar;
  uint8_t progress_pending, progress_flushing, destroy_deferred;
  unsigned taskbar_depth;
  HWND progress_hwnd;
#endif
};

#ifdef _WIN32
/* Caller holds core->lock. A running flush consumes changes before it returns. */
static inline void nv_as_win_queue_progress(NvAsWinCore* core) {
  if (core->alive && !core->progress_pending && core->ui_hwnd &&
      (core->progress_flushing || PostMessageW(core->ui_hwnd, NV_AS_WIN_WM_PROGRESS, 0, 0)))
    core->progress_pending = 1u;
}

static inline void nv_as_win_lock(const NvAsWinCore* core) {
  EnterCriticalSection((CRITICAL_SECTION*)&core->lock);
}

static inline void nv_as_win_unlock(const NvAsWinCore* core) {
  LeaveCriticalSection((CRITICAL_SECTION*)&core->lock);
}
#endif

#endif /* NV_APP_SCENE_WINDOWS_INTERNAL_H */
