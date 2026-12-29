/* Canonical Win32 + portable C11 app-scene OS core.
 * Strictly C11 (`/std:c11` MSVC `/W4 /WX` + MinGW `-std=gnu11 -Wall -Wextra -Werror` clean). */
#include "internal.h"

#include <nv/os_modules/win_display_layout.h>

#include <stdlib.h>
#include <string.h>

#ifdef _WIN32
#include <dwmapi.h>
#include <objbase.h>

#ifndef DWMWA_WINDOW_CORNER_PREFERENCE
#define DWMWA_WINDOW_CORNER_PREFERENCE 33
#endif
#ifndef DWMWCP_DONOTROUND
#define DWMWCP_DONOTROUND 1
#endif
#ifndef DWMWCP_ROUND
#define DWMWCP_ROUND 2
#endif
#ifndef DWMWCP_ROUNDSMALL
#define DWMWCP_ROUNDSMALL 3
#endif
#ifndef DWMWA_SYSTEMBACKDROP_TYPE
#define DWMWA_SYSTEMBACKDROP_TYPE 38
#endif
#ifndef DWMSBT_NONE
#define DWMSBT_NONE 1
#endif
#ifndef DWMSBT_MAINWINDOW
#define DWMSBT_MAINWINDOW 2
#endif
#ifndef DWMSBT_TRANSIENTWINDOW
#define DWMSBT_TRANSIENTWINDOW 3
#endif

typedef HRESULT(WINAPI* NvGetDpiForMonitorFn)(HMONITOR, int, UINT*, UINT*);
#endif

#ifdef _WIN32
static INIT_ONCE g_shcore_once = INIT_ONCE_STATIC_INIT;
static NvGetDpiForMonitorFn g_get_dpi_for_monitor = NULL;

static BOOL CALLBACK nv_as_win_init_shcore(PINIT_ONCE once, PVOID param, PVOID* ctx) {
  HMODULE shcore;
  (void)once;
  (void)param;
  (void)ctx;
  shcore = LoadLibraryW(L"Shcore.dll");
  if (shcore != NULL) {
    FARPROC proc = GetProcAddress(shcore, "GetDpiForMonitor");
    if (proc != NULL) memcpy(&g_get_dpi_for_monitor, &proc, sizeof(g_get_dpi_for_monitor));
  }
  return TRUE;
}

static NvGetDpiForMonitorFn nv_as_win_shcore_get_dpi(void) {
  (void)InitOnceExecuteOnce(&g_shcore_once, nv_as_win_init_shcore, NULL, NULL);
  return g_get_dpi_for_monitor;
}

static const wchar_t kNvAsUiMsgClass[] = L"NvAppSceneWinUiMsg";

static LRESULT CALLBACK nv_as_win_ui_msg_proc(
    HWND hwnd, UINT msg, WPARAM wparam, LPARAM lparam) {
  NvAsWinCore* core = NULL;
  if (msg == WM_NCCREATE) {
    const CREATESTRUCTW* cs = (const CREATESTRUCTW*)lparam;
    if (cs != NULL) {
      SetWindowLongPtrW(hwnd, GWLP_USERDATA, (LONG_PTR)cs->lpCreateParams);
    }
    return DefWindowProcW(hwnd, msg, wparam, lparam);
  }
  core = (NvAsWinCore*)GetWindowLongPtrW(hwnd, GWLP_USERDATA);
  if (msg == NV_AS_WIN_WM_INVOKE && wparam != 0u) {
    nv_as_win_invoke_cb cb = NULL;
    memcpy(&cb, &wparam, sizeof(cb));
    if (cb != NULL) cb((void*)lparam);
    return 1;
  }
  if (msg == NV_AS_WIN_WM_PROGRESS && core != NULL) {
    nv_as_win_flush_progress(core);
    return 0;
  }
  if (msg == NV_AS_WIN_WM_WAKE && core != NULL) {
    nv_as_win_wake_cb cb = NULL;
    void* ctx = NULL;
    InterlockedExchange(&core->wake_pending, 0);
    nv_as_win_lock(core);
    if (core->alive != 0u) {
      cb = core->wake_cb;
      ctx = core->wake_ctx;
    }
    nv_as_win_unlock(core);
    if (cb != NULL) cb(ctx);
    return 0;
  }
  return DefWindowProcW(hwnd, msg, wparam, lparam);
}

static void nv_as_win_create_ui_hwnd(NvAsWinCore* core) {
  WNDCLASSEXW wc;
  HINSTANCE hinst = GetModuleHandleW(NULL);
  memset(&wc, 0, sizeof(wc));
  wc.cbSize = (UINT)sizeof(wc);
  wc.lpfnWndProc = nv_as_win_ui_msg_proc;
  wc.hInstance = hinst;
  wc.lpszClassName = kNvAsUiMsgClass;
  (void)RegisterClassExW(&wc);
  core->ui_hwnd = CreateWindowExW(
      0, kNvAsUiMsgClass, L"", 0, 0, 0, 0, 0, HWND_MESSAGE, NULL, hinst, core);
}

typedef struct {
  NvAsWinCore* core;
  uint8_t deferred;
} NvAsWinTeardown;

static void nv_as_win_teardown_on_ui(void* ctx) {
  NvAsWinTeardown* request = (NvAsWinTeardown*)ctx;
  NvAsWinCore* core = request->core;
  if (GetCurrentThreadId() != core->ui_tid) return;
  /* Only the apartment thread touches taskbar_depth. An STA call can dispatch
   * this very message while the outer frame still borrows both core and COM. */
  if (core->taskbar_depth) {
    request->deferred = 1u;
    core->destroy_deferred = 1u;
    if (core->progress_flushing) core->progress_pending = 1u;
    return;
  }
  nv_as_win_flush_progress(core);
  if (core->overlay_icon != NULL) {
    DestroyIcon(core->overlay_icon);
    core->overlay_icon = NULL;
  }
  nv_as_win_release_taskbar(core);
  if (core->com_initialized != 0u) {
    CoUninitialize();
    core->com_initialized = 0u;
  }
  if (core->ui_hwnd != NULL) {
    if (IsWindow(core->ui_hwnd)) {
      SetWindowLongPtrW(core->ui_hwnd, GWLP_USERDATA, 0);
      DestroyWindow(core->ui_hwnd);
    }
    core->ui_hwnd = NULL;
  }
}

static void nv_as_win_free_core(NvAsWinCore* core) {
  DeleteCriticalSection(&core->lock);
  free(core);
}

/* Must be the last use of core by a taskbar operation. */
void nv_as_win_end_taskbar_call(NvAsWinCore* core) {
  if (--core->taskbar_depth == 0u && core->destroy_deferred) {
    NvAsWinTeardown request;
    request.core = core;
    request.deferred = 0u;
    core->destroy_deferred = 0u;
    nv_as_win_teardown_on_ui(&request);
    nv_as_win_free_core(core);
  }
}

typedef struct NvAsWinRawEnumCtx {
  NvWinRawMonitor* out;
  size_t cap;
  size_t count;
  NvGetDpiForMonitorFn get_dpi;
} NvAsWinRawEnumCtx;

static BOOL CALLBACK nv_as_win_enum_raw_proc(
    HMONITOR hmon, HDC hdc, LPRECT lprc, LPARAM data) {
  NvAsWinRawEnumCtx* ctx = (NvAsWinRawEnumCtx*)data;
  MONITORINFO mi;
  UINT dpi_x = 96u;
  UINT dpi_y = 96u;
  (void)hdc;
  (void)lprc;
  if (ctx == NULL) return FALSE;
  memset(&mi, 0, sizeof(mi));
  mi.cbSize = (DWORD)sizeof(mi);
  if (!GetMonitorInfoW(hmon, &mi)) return TRUE;
  if (ctx->get_dpi != NULL &&
      (FAILED(ctx->get_dpi(hmon, 0 /* MDT_EFFECTIVE_DPI */, &dpi_x, &dpi_y)) || dpi_x == 0u)) {
    dpi_x = 96u;
  }
  if (ctx->out != NULL && ctx->count < ctx->cap) {
    NvWinRawMonitor* dst = &ctx->out[ctx->count];
    memset(dst, 0, sizeof(*dst));
    dst->mon_left = (int32_t)mi.rcMonitor.left;
    dst->mon_top = (int32_t)mi.rcMonitor.top;
    dst->mon_right = (int32_t)mi.rcMonitor.right;
    dst->mon_bottom = (int32_t)mi.rcMonitor.bottom;
    dst->work_left = (int32_t)mi.rcWork.left;
    dst->work_top = (int32_t)mi.rcWork.top;
    dst->work_right = (int32_t)mi.rcWork.right;
    dst->work_bottom = (int32_t)mi.rcWork.bottom;
    dst->dpi = (uint32_t)dpi_x;
    dst->display_id = (uint32_t)(ctx->count + 1u);
    dst->is_primary = (mi.dwFlags & MONITORINFOF_PRIMARY) != 0 ? 1u : 0u;
  }
  ctx->count += 1u;
  return TRUE;
}

static size_t nv_as_win_collect_logical_monitors(NvWinLogicalMonitor* out, size_t cap) {
  NvWinRawMonitor raw[NV_WIN_LAYOUT_MAX_MONITORS];
  NvAsWinRawEnumCtx ctx;
  size_t n;
  memset(&ctx, 0, sizeof(ctx));
  ctx.out = raw;
  ctx.cap = cap < NV_WIN_LAYOUT_MAX_MONITORS ? cap : NV_WIN_LAYOUT_MAX_MONITORS;
  ctx.get_dpi = nv_as_win_shcore_get_dpi();
  (void)EnumDisplayMonitors(NULL, NULL, nv_as_win_enum_raw_proc, (LPARAM)&ctx);
  n = ctx.count < ctx.cap ? ctx.count : ctx.cap;
  if (n > 0u) nv_win_layout_monitors(raw, n, out);
  return n;
}

static void nv_as_win_apply_ex_tool_topmost(HWND hwnd, uint8_t always_on_top) {
  LONG_PTR ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
  ex_style &= ~(LONG_PTR)(WS_EX_APPWINDOW);
  ex_style |= (LONG_PTR)(WS_EX_TOOLWINDOW);
  if (always_on_top != 0u) {
    ex_style |= (LONG_PTR)(WS_EX_TOPMOST);
  } else {
    ex_style &= ~(LONG_PTR)(WS_EX_TOPMOST);
  }
  SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex_style);
  SetWindowPos(hwnd, always_on_top != 0u ? HWND_TOPMOST : HWND_NOTOPMOST,
               0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED);
}
#endif

NvAsWinCore* nv_as_win_core_create(void) {
  NvAsWinCore* core = (NvAsWinCore*)calloc(1u, sizeof(NvAsWinCore));
  if (core == NULL) return NULL;
  core->presence = NV_AS_WIN_PRESENCE_STANDARD;
#ifdef _WIN32
  InitializeCriticalSection(&core->lock);
  core->ui_tid = GetCurrentThreadId();
  core->alive = 1u;
  nv_as_win_create_ui_hwnd(core);
#endif
  return core;
}

void nv_as_win_core_destroy(NvAsWinCore* core) {
  if (core == NULL) return;
#ifdef _WIN32
  NvAsWinTeardown request;
  request.core = core;
  request.deferred = 0u;
  nv_as_win_lock(core);
  if (!core->alive) {
    nv_as_win_unlock(core);
    return;
  }
  core->alive = 0u;
  core->wake_cb = NULL;
  core->wake_ctx = NULL;
  nv_as_win_unlock(core);
  if (core->ui_hwnd != NULL && IsWindow(core->ui_hwnd) && GetCurrentThreadId() != core->ui_tid) {
    WPARAM wp = 0u;
    nv_as_win_invoke_cb cb = nv_as_win_teardown_on_ui;
    memcpy(&wp, &cb, sizeof(cb));
    (void)SendMessageW(core->ui_hwnd, NV_AS_WIN_WM_INVOKE, wp, (LPARAM)&request);
  } else if (GetCurrentThreadId() == core->ui_tid) {
    nv_as_win_teardown_on_ui(&request);
  } else {
    /* Off-thread teardown when ui_hwnd is gone: never touch STA COM or CoUninitialize. */
    if (core->overlay_icon != NULL) {
      DestroyIcon(core->overlay_icon);
      core->overlay_icon = NULL;
    }
  }
  /* After SendMessageW the apartment may already have freed core. Read only
   * the caller-owned acknowledgement to determine who owns the final release. */
  if (!request.deferred) nv_as_win_free_core(core);
#else
  free(core);
#endif
}

void nv_as_win_capabilities(const NvAsWinCore* core, NvAsWinCapabilities* out) {
  (void)core;
  if (out == NULL) return;
  memset(out, 0, sizeof(*out));
  out->supports_multi_surface = 1u;
  out->supports_accessory_mode = 1u;
  out->supports_anchored_flyout = 1u;
  out->supports_status_item_anchor = 1u;
  out->supports_global_positioning = 1u;
  out->supports_sheet = 1u;
  out->supports_pip = 1u;
  /* Honest capability: DWM Acrylic/Mica requires premultiplied transparent composition. */
  out->supports_backdrop_material = 0u;
  out->supports_app_badge = 1u;
}

void nv_as_win_set_owner_hwnd(NvAsWinCore* core, void* hwnd) {
  if (core == NULL) return;
#ifdef _WIN32
  nv_as_win_lock(core);
  core->owner_hwnd = hwnd;
  if (core->progress_visible || core->progress_hwnd || core->progress_flushing)
    nv_as_win_queue_progress(core);
  nv_as_win_unlock(core);
#else
  core->owner_hwnd = hwnd;
#endif
}

void* nv_as_win_owner_hwnd(const NvAsWinCore* core) {
  void* res;
  if (core == NULL) return NULL;
#ifdef _WIN32
  nv_as_win_lock(core);
  res = core->owner_hwnd;
  nv_as_win_unlock(core);
#else
  res = core->owner_hwnd;
#endif
  return res;
}

int32_t nv_as_win_set_presence(NvAsWinCore* core, uint8_t presence) {
  if (core == NULL) return NV_AS_WIN_INVALID_ARG;
  if (presence != NV_AS_WIN_PRESENCE_STANDARD &&
      presence != NV_AS_WIN_PRESENCE_ACCESSORY &&
      presence != NV_AS_WIN_PRESENCE_ADAPTIVE) {
    return NV_AS_WIN_INVALID_ARG;
  }
#ifdef _WIN32
  nv_as_win_lock(core);
  core->presence = presence;
  nv_as_win_unlock(core);
#else
  core->presence = presence;
#endif
  return NV_AS_WIN_OK;
}

uint8_t nv_as_win_presence(const NvAsWinCore* core) {
  uint8_t p;
  if (core == NULL) return NV_AS_WIN_PRESENCE_STANDARD;
#ifdef _WIN32
  nv_as_win_lock(core);
  p = core->presence;
  nv_as_win_unlock(core);
#else
  p = core->presence;
#endif
  return p;
}

void* nv_as_win_residency_hwnd(const NvAsWinCore* core) {
#ifdef _WIN32
  void* res = NULL;
  if (core == NULL) return NULL;
  nv_as_win_lock(core);
  if (core->presence != NV_AS_WIN_PRESENCE_STANDARD) {
    res = (void*)core->ui_hwnd;
  }
  nv_as_win_unlock(core);
  return res;
#else
  (void)core;
  return NULL;
#endif
}

int32_t nv_as_win_invoke_on_ui(NvAsWinCore* core, nv_as_win_invoke_cb cb, void* ctx) {
  if (cb == NULL) return NV_AS_WIN_INVALID_ARG;
  if (core == NULL) {
    cb(ctx);
    return NV_AS_WIN_OK;
  }
#ifdef _WIN32
  {
    HWND target = NULL;
    DWORD ui_tid = 0u;
    uint8_t alive = 0u;
    nv_as_win_lock(core);
    alive = core->alive;
    target = core->ui_hwnd;
    ui_tid = core->ui_tid;
    nv_as_win_unlock(core);
    if (alive == 0u) return NV_AS_WIN_CANCELLED;
    if (GetCurrentThreadId() == ui_tid || target == NULL || !IsWindow(target)) {
      cb(ctx);
      return NV_AS_WIN_OK;
    }
    {
      WPARAM wp = 0u;
      memcpy(&wp, &cb, sizeof(cb));
      return SendMessageW(target, NV_AS_WIN_WM_INVOKE, wp, (LPARAM)ctx) != 0
                 ? NV_AS_WIN_OK
                 : NV_AS_WIN_CANCELLED;
    }
  }
#else
  cb(ctx);
  return NV_AS_WIN_OK;
#endif
}

void nv_as_win_set_wake_callback(NvAsWinCore* core, nv_as_win_wake_cb cb, void* ctx) {
  if (core == NULL) return;
#ifdef _WIN32
  nv_as_win_lock(core);
  core->wake_cb = cb;
  core->wake_ctx = ctx;
  nv_as_win_unlock(core);
#else
  core->wake_cb = cb;
  core->wake_ctx = ctx;
#endif
}

uint8_t nv_as_win_post_wake(NvAsWinCore* core) {
  if (core == NULL) return 0u;
#ifdef _WIN32
  {
    HWND target = NULL;
    uint8_t alive = 0u;
    nv_as_win_lock(core);
    alive = core->alive;
    target = core->ui_hwnd;
    nv_as_win_unlock(core);
    if (alive == 0u || target == NULL || !IsWindow(target)) return 0u;
    if (InterlockedExchange(&core->wake_pending, 1) != 0) return 1u;
    if (!PostMessageW(target, NV_AS_WIN_WM_WAKE, 0, 0)) {
      InterlockedExchange(&core->wake_pending, 0);
      return 0u;
    }
    return 1u;
  }
#else
  return 0u;
#endif
}

static void nv_as_win_logical_to_display(const NvWinLogicalMonitor* m, NvAsWinDisplayInfo* out) {
  memset(out, 0, sizeof(*out));
  out->display_id = m->raw.display_id != 0u ? m->raw.display_id : 1u;
  out->bounds_x = m->bounds_x; out->bounds_y = m->bounds_y;
  out->bounds_width = m->bounds_width; out->bounds_height = m->bounds_height;
  out->work_x = m->work_x; out->work_y = m->work_y;
  out->work_width = m->work_width; out->work_height = m->work_height;
  out->scale_factor = m->scale_factor; out->is_primary = m->raw.is_primary != 0u ? 1u : 0u;
}

void nv_as_win_convert_monitor_rect(
    int32_t mon_left, int32_t mon_top, int32_t mon_right, int32_t mon_bottom,
    int32_t work_left, int32_t work_top, int32_t work_right, int32_t work_bottom,
    uint32_t dpi, uint8_t is_primary, uint32_t display_id, NvAsWinDisplayInfo* out) {
  NvWinRawMonitor raw; NvWinLogicalMonitor logical;
  if (out == NULL) return;
  memset(&raw, 0, sizeof(raw));
  raw.mon_left = mon_left; raw.mon_top = mon_top; raw.mon_right = mon_right; raw.mon_bottom = mon_bottom;
  raw.work_left = work_left; raw.work_top = work_top; raw.work_right = work_right; raw.work_bottom = work_bottom;
  raw.dpi = dpi; raw.display_id = display_id != 0u ? display_id : 1u; raw.is_primary = is_primary != 0u ? 1u : 0u;
  nv_win_layout_monitors(&raw, 1u, &logical);
  nv_as_win_logical_to_display(&logical, out);
}

size_t nv_as_win_list_displays(
    const NvAsWinCore* core, NvAsWinDisplayInfo* out, size_t cap) {
  (void)core;
#ifdef _WIN32
  {
    NvWinLogicalMonitor logical[NV_WIN_LAYOUT_MAX_MONITORS];
    size_t count = nv_as_win_collect_logical_monitors(logical, NV_WIN_LAYOUT_MAX_MONITORS);
    size_t i;
    if (out != NULL && cap > 0u) {
      size_t n = count < cap ? count : cap;
      for (i = 0u; i < n; ++i) {
        nv_as_win_logical_to_display(&logical[i], &out[i]);
      }
    }
    return count;
  }
#else
  if (out != NULL && cap > 0u) {
    nv_as_win_convert_monitor_rect(0, 0, 1920, 1080, 0, 0, 1920, 1040, 96u, 1u, 1u, &out[0]);
  }
  return 1u;
#endif
}

void nv_as_win_logical_rect_to_physical(
    float lx, float ly, float lw, float lh,
    int32_t* out_x, int32_t* out_y, int32_t* out_w, int32_t* out_h, uint32_t* out_dpi) {
#ifdef _WIN32
  NvWinLogicalMonitor logical[NV_WIN_LAYOUT_MAX_MONITORS];
  size_t count = nv_as_win_collect_logical_monitors(logical, NV_WIN_LAYOUT_MAX_MONITORS);
  nv_win_logical_rect_to_phys(logical, count, lx, ly, lw, lh, out_x, out_y, out_w, out_h, out_dpi);
#else
  NvWinRawMonitor raw; NvWinLogicalMonitor logical;
  memset(&raw, 0, sizeof(raw));
  raw.mon_right = 1920; raw.mon_bottom = 1080; raw.work_right = 1920; raw.work_bottom = 1040;
  raw.dpi = 96u; raw.display_id = 1u; raw.is_primary = 1u;
  nv_win_layout_monitors(&raw, 1u, &logical);
  nv_win_logical_rect_to_phys(&logical, 1u, lx, ly, lw, lh, out_x, out_y, out_w, out_h, out_dpi);
#endif
}

int32_t nv_as_win_apply_flyout_style(void* hwnd_ptr, uint8_t material, uint8_t always_on_top, uint8_t rounded) {
#ifdef _WIN32
  HWND hwnd = (HWND)hwnd_ptr;
  LONG_PTR style; DWORD backdrop = (DWORD)DWMSBT_NONE;
  if (hwnd == NULL || !IsWindow(hwnd)) return NV_AS_WIN_INVALID_ARG;
  style = (GetWindowLongPtrW(hwnd, GWL_STYLE) & ~(LONG_PTR)(WS_OVERLAPPEDWINDOW)) | (LONG_PTR)(WS_POPUP | WS_CLIPCHILDREN);
  SetWindowLongPtrW(hwnd, GWL_STYLE, style);
  nv_as_win_apply_ex_tool_topmost(hwnd, always_on_top);
  if (rounded != 0u) { DWORD pref = (DWORD)DWMWCP_ROUND; (void)DwmSetWindowAttribute(hwnd, (DWORD)DWMWA_WINDOW_CORNER_PREFERENCE, &pref, (DWORD)sizeof(pref)); }
  if (material == NV_AS_WIN_MATERIAL_POPOVER_VIBRANCY) backdrop = (DWORD)DWMSBT_TRANSIENTWINDOW;
  else if (material == NV_AS_WIN_MATERIAL_WINDOW_BACKDROP) backdrop = (DWORD)DWMSBT_MAINWINDOW;
  (void)DwmSetWindowAttribute(hwnd, (DWORD)DWMWA_SYSTEMBACKDROP_TYPE, &backdrop, (DWORD)sizeof(backdrop));
  return NV_AS_WIN_OK;
#else
  (void)hwnd_ptr; (void)material; (void)always_on_top; (void)rounded; return NV_AS_WIN_UNSUPPORTED;
#endif
}

int32_t nv_as_win_apply_flyout_morph(
    void* hwnd_ptr, float lx, float ly, float lw, float lh, float corner_radius, float vibrancy_alpha) {
#ifdef _WIN32
  HWND hwnd = (HWND)hwnd_ptr;
  int32_t px = 0, py = 0, pw = 0, ph = 0;
  uint32_t dpi = 96u;
  if (hwnd == NULL || !IsWindow(hwnd) || lw <= 0.0f || lh <= 0.0f) return NV_AS_WIN_INVALID_ARG;
  nv_as_win_logical_rect_to_physical(lx, ly, lw, lh, &px, &py, &pw, &ph, &dpi);
  SetWindowPos(hwnd, NULL, px, py, pw > 0 ? pw : 1, ph > 0 ? ph : 1, SWP_NOZORDER | SWP_NOACTIVATE);
  if (corner_radius >= 0.0f) {
    DWORD pref = corner_radius < 1.0f ? (DWORD)DWMWCP_DONOTROUND
                 : (corner_radius <= 6.0f ? (DWORD)DWMWCP_ROUNDSMALL : (DWORD)DWMWCP_ROUND);
    (void)DwmSetWindowAttribute(hwnd, (DWORD)DWMWA_WINDOW_CORNER_PREFERENCE, &pref, (DWORD)sizeof(pref));
  }
  if (vibrancy_alpha >= 0.0f && (GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & WS_EX_LAYERED) != 0) {
    float a = vibrancy_alpha > 1.0f ? 1.0f : vibrancy_alpha;
    (void)SetLayeredWindowAttributes(hwnd, 0, (BYTE)(a * 255.0f + 0.5f), LWA_ALPHA);
  }
  return NV_AS_WIN_OK;
#else
  (void)hwnd_ptr; (void)lx; (void)ly; (void)lw; (void)lh; (void)corner_radius; (void)vibrancy_alpha;
  return NV_AS_WIN_UNSUPPORTED;
#endif
}

int32_t nv_as_win_apply_tool_window_style(void* hwnd_ptr, uint8_t always_on_top) {
#ifdef _WIN32
  HWND hwnd = (HWND)hwnd_ptr;
  if (hwnd == NULL || !IsWindow(hwnd)) return NV_AS_WIN_INVALID_ARG;
  nv_as_win_apply_ex_tool_topmost(hwnd, always_on_top);
  return NV_AS_WIN_OK;
#else
  (void)hwnd_ptr;
  (void)always_on_top;
  return NV_AS_WIN_UNSUPPORTED;
#endif
}
