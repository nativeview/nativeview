/* Single-sourced C11 Win32 touch keyboard (`IInputPaneInterop` -> `InputPane` `Showing`/`Hiding`)
 * observer shared by both C++ D2D (`packages/backends/windows`) and Rust Skia (`skia-desktop`).
 * Strictly C11 (`/std:c11 /W4 /WX` MSVC + `-std=c11 -Wall -Wextra -Werror` MinGW/Clang clean). */
#include <nv/app_scene/windows/input_pane.h>

#include <math.h>
#include <stdlib.h>
#include <string.h>

#ifdef NV_KEYBOARD_DOCK_MIN_WIDTH_PCT
static const float kNvDockMinWidthRatio = (float)NV_KEYBOARD_DOCK_MIN_WIDTH_PCT / 100.0f;
#else
static const float kNvDockMinWidthRatio = 0.9f;
#endif
static const float kNvBottomEdgeToleranceDips = 2.0f;

static int nv_finite_nonneg(float v) { return isfinite(v) && v >= 0.0f; }

NvKeyboardInsets nv_as_win_input_pane_occluded_to_insets(
    NvWinInputPaneRect occluded_dips,
    float client_width_dips,
    float client_height_dips) {
  const NvKeyboardInsets hidden = {0.0f, 0u, 0u};
  float x0, x1, y0, y1, bottom_inset;
  if (!isfinite(client_width_dips) || !isfinite(client_height_dips) ||
      client_width_dips <= 0.0f || client_height_dips <= 0.0f) {
    return hidden;
  }
  if (!isfinite(occluded_dips.x) || !isfinite(occluded_dips.y) ||
      !nv_finite_nonneg(occluded_dips.width) || !nv_finite_nonneg(occluded_dips.height) ||
      occluded_dips.width <= 0.0f || occluded_dips.height <= 0.0f) {
    return hidden;
  }
  x0 = occluded_dips.x > 0.0f ? occluded_dips.x : 0.0f;
  x1 = (occluded_dips.x + occluded_dips.width) < client_width_dips
           ? (occluded_dips.x + occluded_dips.width)
           : client_width_dips;
  if (x1 - x0 < client_width_dips * kNvDockMinWidthRatio) {
    return hidden;
  }
  y0 = occluded_dips.y > 0.0f ? occluded_dips.y : 0.0f;
  y1 = (occluded_dips.y + occluded_dips.height) < client_height_dips
           ? (occluded_dips.y + occluded_dips.height)
           : client_height_dips;
  if (y1 - y0 <= 0.5f) {
    return hidden;
  }
  if (occluded_dips.y + occluded_dips.height < client_height_dips - kNvBottomEdgeToleranceDips) {
    return hidden;
  }
  bottom_inset = client_height_dips - y0;
  if (bottom_inset < 0.0f) bottom_inset = 0.0f;
  if (bottom_inset > client_height_dips) bottom_inset = client_height_dips;
  if (bottom_inset <= 0.5f) {
    return hidden;
  }
  {
    NvKeyboardInsets out;
    out.height = bottom_inset;
    out.animation_duration_ms = 0u;
    out.flags = (uint16_t)NV_KEYBOARD_INSET_FLAG_VISIBLE;
    return out;
  }
}

void nv_as_win_encode_keyboard_insets(NvKeyboardInsets insets, uint8_t out_le[8]) {
  float clean_h;
  uint16_t flags;
  uint32_t h_bits = 0u;
  if (out_le == NULL) return;
  clean_h = (isfinite(insets.height) && insets.height > 0.0f) ? insets.height : 0.0f;
  flags = (uint16_t)(insets.flags & 0x0007u);
  if (clean_h <= 0.0f) {
    flags = (uint16_t)(flags & ~(uint16_t)NV_KEYBOARD_INSET_FLAG_VISIBLE);
  }
  memcpy(&h_bits, &clean_h, 4u);
  out_le[0] = (uint8_t)(h_bits & 0xFFu);
  out_le[1] = (uint8_t)((h_bits >> 8u) & 0xFFu);
  out_le[2] = (uint8_t)((h_bits >> 16u) & 0xFFu);
  out_le[3] = (uint8_t)((h_bits >> 24u) & 0xFFu);
  out_le[4] = (uint8_t)(insets.animation_duration_ms & 0xFFu);
  out_le[5] = (uint8_t)((insets.animation_duration_ms >> 8u) & 0xFFu);
  out_le[6] = (uint8_t)(flags & 0xFFu);
  out_le[7] = (uint8_t)((flags >> 8u) & 0xFFu);
}

#if defined(_WIN32)

#ifndef COBJMACROS
#define COBJMACROS
#endif
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <windows.h>
#include <unknwn.h>

/* Exact WinRT HSTRING_HEADER ABI layout: 24 bytes on 64-bit, 20 bytes on 32-bit x86. */
typedef void* NvHSTRING;
typedef struct NvHSTRING_HEADER {
  union {
    void* Reserved1;
#if defined(_WIN64)
    char Reserved2[24];
#else
    char Reserved2[20];
#endif
  } Reserved;
} NvHSTRING_HEADER;

_Static_assert(sizeof(NvHSTRING_HEADER) == (sizeof(void*) == 8u ? 24u : 20u),
               "NvHSTRING_HEADER size must match WinRT HSTRING_HEADER");
_Static_assert(_Alignof(NvHSTRING_HEADER) == _Alignof(void*),
               "NvHSTRING_HEADER alignment must match pointer alignment");

typedef struct NvEventRegistrationToken {
  int64_t value;
} NvEventRegistrationToken;

typedef struct NvWinRtRect {
  float X;
  float Y;
  float Width;
  float Height;
} NvWinRtRect;

static const GUID kIidUnknown = {
    0x00000000u, 0x0000u, 0x0000u, {0xC0u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x46u}};
static const GUID kIidAgileObject = {
    0x94EA2B94u, 0xE9CCu, 0x49E0u, {0xC0u, 0xFFu, 0xEEu, 0x64u, 0xCAu, 0x8Fu, 0x5Bu, 0x90u}};
static const GUID kIidTypedEventHandlerInputPane = {
    0xB813D684u, 0xD953u, 0x5A8Au, {0x9Bu, 0x30u, 0x78u, 0xB7u, 0x9Fu, 0xB9u, 0x14u, 0x7Bu}};
static const GUID kIidInputPaneInterop = {
    0x75CF2C57u, 0x9195u, 0x4931u, {0x83u, 0x32u, 0xF0u, 0xB4u, 0x09u, 0xE9u, 0x16u, 0xAFu}};
static const GUID kIidInputPane = {
    0x640ADA70u, 0x06F3u, 0x4C87u, {0xA6u, 0x78u, 0x98u, 0x29u, 0xC9u, 0x12u, 0x7Cu, 0x28u}};

typedef struct NvIInputPaneInterop NvIInputPaneInterop;
typedef struct NvIInputPane NvIInputPane;
typedef struct NvIInputPaneVisibilityEventArgs NvIInputPaneVisibilityEventArgs;
typedef struct NvITypedEventHandler NvITypedEventHandler;

typedef struct NvIInputPaneInteropVtbl {
  HRESULT(STDMETHODCALLTYPE* QueryInterface)(NvIInputPaneInterop*, REFIID, void**);
  ULONG(STDMETHODCALLTYPE* AddRef)(NvIInputPaneInterop*);
  ULONG(STDMETHODCALLTYPE* Release)(NvIInputPaneInterop*);
  HRESULT(STDMETHODCALLTYPE* GetIids)(NvIInputPaneInterop*, ULONG*, IID**);
  HRESULT(STDMETHODCALLTYPE* GetRuntimeClassName)(NvIInputPaneInterop*, NvHSTRING*);
  HRESULT(STDMETHODCALLTYPE* GetTrustLevel)(NvIInputPaneInterop*, int32_t*);
  HRESULT(STDMETHODCALLTYPE* GetForWindow)(NvIInputPaneInterop*, HWND, REFIID, void**);
} NvIInputPaneInteropVtbl;
struct NvIInputPaneInterop { const NvIInputPaneInteropVtbl* lpVtbl; };

typedef struct NvIInputPaneVtbl {
  HRESULT(STDMETHODCALLTYPE* QueryInterface)(NvIInputPane*, REFIID, void**);
  ULONG(STDMETHODCALLTYPE* AddRef)(NvIInputPane*);
  ULONG(STDMETHODCALLTYPE* Release)(NvIInputPane*);
  HRESULT(STDMETHODCALLTYPE* GetIids)(NvIInputPane*, ULONG*, IID**);
  HRESULT(STDMETHODCALLTYPE* GetRuntimeClassName)(NvIInputPane*, NvHSTRING*);
  HRESULT(STDMETHODCALLTYPE* GetTrustLevel)(NvIInputPane*, int32_t*);
  HRESULT(STDMETHODCALLTYPE* add_Showing)(NvIInputPane*, NvITypedEventHandler*, NvEventRegistrationToken*);
  HRESULT(STDMETHODCALLTYPE* remove_Showing)(NvIInputPane*, NvEventRegistrationToken);
  HRESULT(STDMETHODCALLTYPE* add_Hiding)(NvIInputPane*, NvITypedEventHandler*, NvEventRegistrationToken*);
  HRESULT(STDMETHODCALLTYPE* remove_Hiding)(NvIInputPane*, NvEventRegistrationToken);
  HRESULT(STDMETHODCALLTYPE* get_OccludedRect)(NvIInputPane*, NvWinRtRect*);
} NvIInputPaneVtbl;
struct NvIInputPane { const NvIInputPaneVtbl* lpVtbl; };

typedef struct NvIInputPaneVisibilityEventArgsVtbl {
  HRESULT(STDMETHODCALLTYPE* QueryInterface)(NvIInputPaneVisibilityEventArgs*, REFIID, void**);
  ULONG(STDMETHODCALLTYPE* AddRef)(NvIInputPaneVisibilityEventArgs*);
  ULONG(STDMETHODCALLTYPE* Release)(NvIInputPaneVisibilityEventArgs*);
  HRESULT(STDMETHODCALLTYPE* GetIids)(NvIInputPaneVisibilityEventArgs*, ULONG*, IID**);
  HRESULT(STDMETHODCALLTYPE* GetRuntimeClassName)(NvIInputPaneVisibilityEventArgs*, NvHSTRING*);
  HRESULT(STDMETHODCALLTYPE* GetTrustLevel)(NvIInputPaneVisibilityEventArgs*, int32_t*);
  HRESULT(STDMETHODCALLTYPE* get_OccludedRect)(NvIInputPaneVisibilityEventArgs*, NvWinRtRect*);
} NvIInputPaneVisibilityEventArgsVtbl;
struct NvIInputPaneVisibilityEventArgs { const NvIInputPaneVisibilityEventArgsVtbl* lpVtbl; };

typedef struct NvITypedEventHandlerVtbl {
  HRESULT(STDMETHODCALLTYPE* QueryInterface)(NvITypedEventHandler*, REFIID, void**);
  ULONG(STDMETHODCALLTYPE* AddRef)(NvITypedEventHandler*);
  ULONG(STDMETHODCALLTYPE* Release)(NvITypedEventHandler*);
  HRESULT(STDMETHODCALLTYPE* Invoke)(NvITypedEventHandler*, NvIInputPane*, NvIInputPaneVisibilityEventArgs*);
} NvITypedEventHandlerVtbl;
struct NvITypedEventHandler { const NvITypedEventHandlerVtbl* lpVtbl; };

typedef HRESULT(WINAPI* NvRoInitializeFn)(int initType);
typedef void(WINAPI* NvRoUninitializeFn)(void);
typedef HRESULT(WINAPI* NvRoGetActivationFactoryFn)(NvHSTRING, REFIID, void**);
typedef HRESULT(WINAPI* NvWindowsCreateStringRefFn)(PCWSTR, UINT32, NvHSTRING_HEADER*, NvHSTRING*);
typedef UINT(WINAPI* NvGetDpiForWindowFn)(HWND);

typedef struct NvCombaseApi {
  NvRoInitializeFn ro_initialize;
  NvRoUninitializeFn ro_uninitialize;
  NvRoGetActivationFactoryFn ro_get_activation_factory;
  NvWindowsCreateStringRefFn win_create_string_ref;
} NvCombaseApi;

static int nv_load_combase(NvCombaseApi* out) {
  HMODULE mod;
  FARPROC p;
  memset(out, 0, sizeof(*out));
  mod = GetModuleHandleW(L"combase.dll");
  if (mod == NULL) mod = LoadLibraryW(L"combase.dll");
  if (mod == NULL) return 0;
  p = GetProcAddress(mod, "RoInitialize");
  if (p != NULL) memcpy(&out->ro_initialize, &p, sizeof(out->ro_initialize));
  p = GetProcAddress(mod, "RoUninitialize");
  if (p != NULL) memcpy(&out->ro_uninitialize, &p, sizeof(out->ro_uninitialize));
  p = GetProcAddress(mod, "RoGetActivationFactory");
  if (p != NULL) memcpy(&out->ro_get_activation_factory, &p, sizeof(out->ro_get_activation_factory));
  p = GetProcAddress(mod, "WindowsCreateStringReference");
  if (p != NULL) memcpy(&out->win_create_string_ref, &p, sizeof(out->win_create_string_ref));
  return out->ro_get_activation_factory != NULL && out->win_create_string_ref != NULL;
}

static float nv_window_dpi_scale(HWND hwnd) {
  HMODULE u32 = GetModuleHandleW(L"user32.dll");
  NvGetDpiForWindowFn get_dpi = NULL;
  UINT dpi = 96u;
  if (u32 != NULL) {
    FARPROC p = GetProcAddress(u32, "GetDpiForWindow");
    if (p != NULL) memcpy(&get_dpi, &p, sizeof(get_dpi));
  }
  if (get_dpi != NULL && hwnd != NULL) dpi = get_dpi(hwnd);
  return dpi > 0u ? ((float)dpi / 96.0f) : 1.0f;
}

static NvKeyboardInsets nv_map_hwnd_occluded_rect(HWND hwnd, NvWinRtRect occluded) {
  const NvKeyboardInsets hidden = {0.0f, 0u, 0u};
  RECT rc;
  float scale;
  NvWinInputPaneRect rect;
  if (hwnd == NULL || !IsWindow(hwnd) || !GetClientRect(hwnd, &rc)) return hidden;
  scale = nv_window_dpi_scale(hwnd);
  rect.x = occluded.X;
  rect.y = occluded.Y;
  rect.width = occluded.Width;
  rect.height = occluded.Height;
  return nv_as_win_input_pane_occluded_to_insets(
      rect, (float)(rc.right - rc.left) / scale, (float)(rc.bottom - rc.top) / scale);
}

/* Refcounted delivery sink shared by observer + COM handlers. Keeps `ctx` alive across any
 * in-flight `Invoke` (invoked strictly outside `cs`) and invokes `release_ctx` only when the
 * last reference drops to 0. */
typedef struct NvInputPaneSink {
  volatile LONG refs;
  CRITICAL_SECTION cs;
  HWND hwnd;
  NvAsWinInputPaneCallback cb;
  void* ctx;
  NvAsWinInputPaneReleaseCtx release_ctx;
  int revoked;
} NvInputPaneSink;

static NvInputPaneSink* nv_sink_create(
    HWND hwnd, NvAsWinInputPaneCallback cb, void* ctx, NvAsWinInputPaneReleaseCtx release_ctx) {
  NvInputPaneSink* s = (NvInputPaneSink*)calloc(1u, sizeof(NvInputPaneSink));
  if (s == NULL) return NULL;
  s->refs = 1;
  InitializeCriticalSection(&s->cs);
  s->hwnd = hwnd;
  s->cb = cb;
  s->ctx = ctx;
  s->release_ctx = release_ctx;
  s->revoked = 0;
  return s;
}

static void nv_sink_add_ref(NvInputPaneSink* s) {
  if (s != NULL) (void)InterlockedIncrement(&s->refs);
}

static void nv_sink_release(NvInputPaneSink* s) {
  if (s == NULL) return;
  if (InterlockedDecrement(&s->refs) == 0) {
    NvAsWinInputPaneReleaseCtx rel = s->release_ctx;
    void* ctx = s->ctx;
    DeleteCriticalSection(&s->cs);
    free(s);
    if (rel != NULL) rel(ctx);
  }
}

static void nv_sink_revoke(NvInputPaneSink* s) {
  if (s == NULL) return;
  EnterCriticalSection(&s->cs);
  s->revoked = 1;
  s->hwnd = NULL;
  LeaveCriticalSection(&s->cs);
}

typedef struct NvHandlerObj {
  NvITypedEventHandler iface;
  volatile LONG refs;
  int is_hiding;
  NvInputPaneSink* sink;
} NvHandlerObj;

static HRESULT STDMETHODCALLTYPE nv_handler_qi(NvITypedEventHandler* self, REFIID riid, void** ppv) {
  if (ppv == NULL) return E_POINTER;
  if (memcmp(riid, &kIidUnknown, sizeof(GUID)) == 0 ||
      memcmp(riid, &kIidTypedEventHandlerInputPane, sizeof(GUID)) == 0 ||
      memcmp(riid, &kIidAgileObject, sizeof(GUID)) == 0) {
    *ppv = self;
    self->lpVtbl->AddRef(self);
    return S_OK;
  }
  *ppv = NULL;
  return E_NOINTERFACE;
}

static ULONG STDMETHODCALLTYPE nv_handler_add_ref(NvITypedEventHandler* self) {
  NvHandlerObj* obj = (NvHandlerObj*)self;
  return (ULONG)InterlockedIncrement(&obj->refs);
}

static ULONG STDMETHODCALLTYPE nv_handler_release(NvITypedEventHandler* self) {
  NvHandlerObj* obj = (NvHandlerObj*)self;
  ULONG next = (ULONG)InterlockedDecrement(&obj->refs);
  if (next == 0u) {
    nv_sink_release(obj->sink);
    free(obj);
  }
  return next;
}

static HRESULT STDMETHODCALLTYPE nv_handler_invoke(
    NvITypedEventHandler* self, NvIInputPane* sender, NvIInputPaneVisibilityEventArgs* args) {
  NvHandlerObj* obj = (NvHandlerObj*)self;
  NvInputPaneSink* sink = obj->sink;
  NvAsWinInputPaneCallback cb = NULL;
  void* ctx = NULL;
  HWND hwnd = NULL;
  NvKeyboardInsets insets = {0.0f, 0u, 0u};
  (void)sender;
  if (sink == NULL) return S_OK;
  EnterCriticalSection(&sink->cs);
  if (!sink->revoked && sink->cb != NULL && sink->hwnd != NULL) {
    cb = sink->cb;
    ctx = sink->ctx;
    hwnd = sink->hwnd;
    nv_sink_add_ref(sink);
  }
  LeaveCriticalSection(&sink->cs);
  if (cb == NULL) return S_OK;
  if (!obj->is_hiding && args != NULL) {
    NvWinRtRect rect = {0.0f, 0.0f, 0.0f, 0.0f};
    if (SUCCEEDED(args->lpVtbl->get_OccludedRect(args, &rect))) {
      insets = nv_map_hwnd_occluded_rect(hwnd, rect);
    }
  }
  cb(ctx, insets);
  nv_sink_release(sink);
  return S_OK;
}

static const NvITypedEventHandlerVtbl kNvHandlerVtbl = {
    nv_handler_qi,
    nv_handler_add_ref,
    nv_handler_release,
    nv_handler_invoke,
};

static NvHandlerObj* nv_handler_create(NvInputPaneSink* sink, int is_hiding) {
  NvHandlerObj* obj = (NvHandlerObj*)calloc(1u, sizeof(NvHandlerObj));
  if (obj == NULL) return NULL;
  obj->iface.lpVtbl = &kNvHandlerVtbl;
  obj->refs = 1;
  obj->is_hiding = is_hiding;
  obj->sink = sink;
  nv_sink_add_ref(sink);
  return obj;
}

struct NvAsWinInputPane {
  NvIInputPane* pane;
  NvHandlerObj* showing_handler;
  NvHandlerObj* hiding_handler;
  NvInputPaneSink* sink;
  NvEventRegistrationToken showing_token;
  NvEventRegistrationToken hiding_token;
  NvRoUninitializeFn ro_uninitialize;
  DWORD owner_tid;
  int has_showing;
  int has_hiding;
  int ro_initialized;
};

NvAsWinInputPane* nv_as_win_input_pane_create(
    void* raw_hwnd,
    NvAsWinInputPaneCallback cb,
    void* ctx,
    NvAsWinInputPaneReleaseCtx release_ctx) {
  HWND hwnd = (HWND)raw_hwnd;
  NvCombaseApi api;
  int ro_init = 0;
  DWORD owner_tid = GetCurrentThreadId();
  NvHSTRING_HEADER header;
  NvHSTRING hstr = NULL;
  NvIInputPaneInterop* interop = NULL;
  NvIInputPane* pane = NULL;
  NvInputPaneSink* sink = NULL;
  NvAsWinInputPane* obs = NULL;
  static const wchar_t kClassName[] = L"Windows.UI.ViewManagement.InputPane";

  if (hwnd == NULL || cb == NULL || !IsWindow(hwnd) || !nv_load_combase(&api)) {
    if (release_ctx != NULL) release_ctx(ctx);
    return NULL;
  }

  /* Balance WinRT apartment initialization on the HWND owner thread. `RPC_E_CHANGED_MODE` means
   * the thread already has a compatible apartment (e.g. MTA) and must not call RoUninitialize. */
  if (api.ro_initialize != NULL) {
    const HRESULT ro_hr = api.ro_initialize(0 /* RO_INIT_SINGLETHREADED */);
    if (ro_hr == S_OK || ro_hr == S_FALSE) {
      ro_init = 1;
    } else if (ro_hr != (HRESULT)0x80010106L /* RPC_E_CHANGED_MODE */) {
      if (release_ctx != NULL) release_ctx(ctx);
      return NULL;
    }
  }

  memset(&header, 0, sizeof(header));
  if (FAILED(api.win_create_string_ref(
          kClassName, (UINT32)(sizeof(kClassName) / sizeof(wchar_t) - 1u), &header, &hstr))) {
    if (ro_init && api.ro_uninitialize != NULL) api.ro_uninitialize();
    if (release_ctx != NULL) release_ctx(ctx);
    return NULL;
  }
  if (FAILED(api.ro_get_activation_factory(hstr, &kIidInputPaneInterop, (void**)&interop)) ||
      interop == NULL) {
    if (ro_init && api.ro_uninitialize != NULL) api.ro_uninitialize();
    if (release_ctx != NULL) release_ctx(ctx);
    return NULL;
  }
  if (FAILED(interop->lpVtbl->GetForWindow(interop, hwnd, &kIidInputPane, (void**)&pane)) ||
      pane == NULL) {
    interop->lpVtbl->Release(interop);
    if (ro_init && api.ro_uninitialize != NULL) api.ro_uninitialize();
    if (release_ctx != NULL) release_ctx(ctx);
    return NULL;
  }
  interop->lpVtbl->Release(interop);

  sink = nv_sink_create(hwnd, cb, ctx, release_ctx);
  if (sink == NULL) {
    pane->lpVtbl->Release(pane);
    if (ro_init && api.ro_uninitialize != NULL) api.ro_uninitialize();
    if (release_ctx != NULL) release_ctx(ctx);
    return NULL;
  }

  obs = (NvAsWinInputPane*)calloc(1u, sizeof(NvAsWinInputPane));
  if (obs == NULL) {
    nv_sink_release(sink);
    pane->lpVtbl->Release(pane);
    if (ro_init && api.ro_uninitialize != NULL) api.ro_uninitialize();
    return NULL;
  }
  obs->pane = pane;
  obs->sink = sink;
  obs->ro_uninitialize = api.ro_uninitialize;
  obs->owner_tid = owner_tid;
  obs->ro_initialized = ro_init;
  obs->showing_handler = nv_handler_create(sink, 0);
  obs->hiding_handler = nv_handler_create(sink, 1);
  if (obs->showing_handler == NULL || obs->hiding_handler == NULL) {
    nv_as_win_input_pane_destroy(obs);
    return NULL;
  }

  /* Require BOTH Showing and Hiding registrations so a half-subscribed pane can never leave a
   * permanent stale keyboard inset. Roll back Showing if Hiding registration fails. */
  if (FAILED(pane->lpVtbl->add_Showing(pane, &obs->showing_handler->iface, &obs->showing_token))) {
    nv_as_win_input_pane_destroy(obs);
    return NULL;
  }
  obs->has_showing = 1;
  if (FAILED(pane->lpVtbl->add_Hiding(pane, &obs->hiding_handler->iface, &obs->hiding_token))) {
    nv_as_win_input_pane_destroy(obs);
    return NULL;
  }
  obs->has_hiding = 1;

  {
    NvWinRtRect initial = {0.0f, 0.0f, 0.0f, 0.0f};
    if (SUCCEEDED(pane->lpVtbl->get_OccludedRect(pane, &initial)) && initial.Height > 0.5f) {
      const NvKeyboardInsets insets = nv_map_hwnd_occluded_rect(hwnd, initial);
      if (insets.height > 0.0f) cb(ctx, insets);
    }
  }
  return obs;
}

void nv_as_win_input_pane_destroy(NvAsWinInputPane* obs) {
  NvRoUninitializeFn ro_uninit;
  int should_uninit;
  if (obs == NULL) return;
  nv_sink_revoke(obs->sink);
  if (obs->pane != NULL) {
    if (obs->has_showing) (void)obs->pane->lpVtbl->remove_Showing(obs->pane, obs->showing_token);
    if (obs->has_hiding) (void)obs->pane->lpVtbl->remove_Hiding(obs->pane, obs->hiding_token);
    obs->pane->lpVtbl->Release(obs->pane);
    obs->pane = NULL;
  }
  if (obs->showing_handler != NULL) {
    obs->showing_handler->iface.lpVtbl->Release(&obs->showing_handler->iface);
    obs->showing_handler = NULL;
  }
  if (obs->hiding_handler != NULL) {
    obs->hiding_handler->iface.lpVtbl->Release(&obs->hiding_handler->iface);
    obs->hiding_handler = NULL;
  }
  nv_sink_release(obs->sink);
  obs->sink = NULL;
  ro_uninit = obs->ro_uninitialize;
  should_uninit = obs->ro_initialized && (GetCurrentThreadId() == obs->owner_tid);
  free(obs);
  if (should_uninit && ro_uninit != NULL) ro_uninit();
}

#else

NvAsWinInputPane* nv_as_win_input_pane_create(
    void* hwnd,
    NvAsWinInputPaneCallback cb,
    void* ctx,
    NvAsWinInputPaneReleaseCtx release_ctx) {
  (void)hwnd;
  (void)cb;
  if (release_ctx != NULL) release_ctx(ctx);
  return NULL;
}

void nv_as_win_input_pane_destroy(NvAsWinInputPane* pane) { (void)pane; }

#endif
