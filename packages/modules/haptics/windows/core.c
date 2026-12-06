/* Canonical C11 Windows `SimpleHapticsController` implementation. */
#include "core.h"

#include <stddef.h>

int nv_haptics_win_waveform_for_style(uint8_t style, NvHapticsWinWaveform* out) {
  if (out == NULL) {
    return 0;
  }
  switch (style) {
    case NV_HAPTICS_WIN_STYLE_SELECTION:
      out->primary_waveform = NV_HAPTICS_WIN_WF_CLICK;
      out->fallback_waveform = NV_HAPTICS_WIN_WF_PRESS;
      out->intensity = 0.45;
      return 1;
    case NV_HAPTICS_WIN_STYLE_IMPACT_LIGHT:
      out->primary_waveform = NV_HAPTICS_WIN_WF_CLICK;
      out->fallback_waveform = NV_HAPTICS_WIN_WF_PRESS;
      out->intensity = 0.40;
      return 1;
    case NV_HAPTICS_WIN_STYLE_IMPACT_MEDIUM:
      out->primary_waveform = NV_HAPTICS_WIN_WF_PRESS;
      out->fallback_waveform = NV_HAPTICS_WIN_WF_CLICK;
      out->intensity = 0.70;
      return 1;
    case NV_HAPTICS_WIN_STYLE_IMPACT_HEAVY:
      out->primary_waveform = NV_HAPTICS_WIN_WF_PRESS;
      out->fallback_waveform = NV_HAPTICS_WIN_WF_CLICK;
      out->intensity = 1.00;
      return 1;
    case NV_HAPTICS_WIN_STYLE_IMPACT_SOFT:
      out->primary_waveform = NV_HAPTICS_WIN_WF_RELEASE;
      out->fallback_waveform = NV_HAPTICS_WIN_WF_CLICK;
      out->intensity = 0.35;
      return 1;
    case NV_HAPTICS_WIN_STYLE_IMPACT_RIGID:
      out->primary_waveform = NV_HAPTICS_WIN_WF_CLICK;
      out->fallback_waveform = NV_HAPTICS_WIN_WF_PRESS;
      out->intensity = 0.95;
      return 1;
    case NV_HAPTICS_WIN_STYLE_NOTIF_SUCCESS:
      out->primary_waveform = NV_HAPTICS_WIN_WF_SUCCESS;
      out->fallback_waveform = NV_HAPTICS_WIN_WF_CLICK;
      out->intensity = 0.85;
      return 1;
    case NV_HAPTICS_WIN_STYLE_NOTIF_WARNING:
      out->primary_waveform = NV_HAPTICS_WIN_WF_ERROR;
      out->fallback_waveform = NV_HAPTICS_WIN_WF_PRESS;
      out->intensity = 0.75;
      return 1;
    case NV_HAPTICS_WIN_STYLE_NOTIF_ERROR:
      out->primary_waveform = NV_HAPTICS_WIN_WF_ERROR;
      out->fallback_waveform = NV_HAPTICS_WIN_WF_PRESS;
      out->intensity = 1.00;
      return 1;
    case NV_HAPTICS_WIN_STYLE_TOGGLE_ON:
      out->primary_waveform = NV_HAPTICS_WIN_WF_PRESS;
      out->fallback_waveform = NV_HAPTICS_WIN_WF_CLICK;
      out->intensity = 0.65;
      return 1;
    case NV_HAPTICS_WIN_STYLE_TOGGLE_OFF:
      out->primary_waveform = NV_HAPTICS_WIN_WF_RELEASE;
      out->fallback_waveform = NV_HAPTICS_WIN_WF_CLICK;
      out->intensity = 0.50;
      return 1;
    case NV_HAPTICS_WIN_STYLE_LONG_PRESS:
      out->primary_waveform = NV_HAPTICS_WIN_WF_PRESS;
      out->fallback_waveform = NV_HAPTICS_WIN_WF_CLICK;
      out->intensity = 0.90;
      return 1;
    default:
      return 0;
  }
}

static uint8_t impact_to_style(uint8_t impact) {
  switch (impact) {
    case NV_HAPTICS_WIN_IMPACT_LIGHT:  return NV_HAPTICS_WIN_STYLE_IMPACT_LIGHT;
    case NV_HAPTICS_WIN_IMPACT_MEDIUM: return NV_HAPTICS_WIN_STYLE_IMPACT_MEDIUM;
    case NV_HAPTICS_WIN_IMPACT_HEAVY:  return NV_HAPTICS_WIN_STYLE_IMPACT_HEAVY;
    case NV_HAPTICS_WIN_IMPACT_SOFT:   return NV_HAPTICS_WIN_STYLE_IMPACT_SOFT;
    case NV_HAPTICS_WIN_IMPACT_RIGID:  return NV_HAPTICS_WIN_STYLE_IMPACT_RIGID;
    default: return 0u;
  }
}

static uint8_t notif_to_style(uint8_t notif) {
  switch (notif) {
    case NV_HAPTICS_WIN_NOTIF_SUCCESS: return NV_HAPTICS_WIN_STYLE_NOTIF_SUCCESS;
    case NV_HAPTICS_WIN_NOTIF_WARNING: return NV_HAPTICS_WIN_STYLE_NOTIF_WARNING;
    case NV_HAPTICS_WIN_NOTIF_ERROR:   return NV_HAPTICS_WIN_STYLE_NOTIF_ERROR;
    default: return 0u;
  }
}

static uint8_t inter_to_style(uint8_t inter) {
  switch (inter) {
    case NV_HAPTICS_WIN_INTER_TOGGLE_ON:  return NV_HAPTICS_WIN_STYLE_TOGGLE_ON;
    case NV_HAPTICS_WIN_INTER_TOGGLE_OFF: return NV_HAPTICS_WIN_STYLE_TOGGLE_OFF;
    case NV_HAPTICS_WIN_INTER_LONG_PRESS: return NV_HAPTICS_WIN_STYLE_LONG_PRESS;
    default: return 0u;
  }
}

#if defined(_WIN32)

#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <windows.h>

/* Minimal WinRT ABI declarations so we avoid C++/WinRT and link only `kernel32` (dynamic
 * `combase.dll` lookup via `LoadLibraryW`). */
typedef void* NV_HSTRING;
typedef struct NV_HSTRING_HEADER {
  union {
    void* reserved1;
    char reserved2[24];
  } reserved;
} NV_HSTRING_HEADER;

typedef HRESULT(WINAPI* NvRoInitializeFn)(int init_type);
typedef HRESULT(WINAPI* NvRoGetActivationFactoryFn)(NV_HSTRING class_id, REFIID iid, void** out);
typedef HRESULT(WINAPI* NvWindowsCreateStringRefFn)(
    const wchar_t* src, uint32_t len, NV_HSTRING_HEADER* header, NV_HSTRING* out);

/* Minimal COM / IInspectable vtable prefixes (3 IUnknown + 3 IInspectable = 6 slots). */
typedef struct NvUnknownVtbl {
  HRESULT(STDMETHODCALLTYPE* QueryInterface)(void*, REFIID, void**);
  ULONG(STDMETHODCALLTYPE* AddRef)(void*);
  ULONG(STDMETHODCALLTYPE* Release)(void*);
} NvUnknownVtbl;

typedef struct NvInspectableVtbl {
  NvUnknownVtbl unk;
  HRESULT(STDMETHODCALLTYPE* GetIids)(void*, ULONG*, IID**);
  HRESULT(STDMETHODCALLTYPE* GetRuntimeClassName)(void*, NV_HSTRING*);
  HRESULT(STDMETHODCALLTYPE* GetTrustLevel)(void*, int*);
} NvInspectableVtbl;

typedef struct NvUnknown {
  const NvUnknownVtbl* vtbl;
} NvUnknown;

/* `Windows.Foundation.IAsyncInfo` ({00000036-0000-0000-C000-000000000046}) */
static const GUID NV_IID_IASYNC_INFO = {
    0x00000036u, 0x0000u, 0x0000u, {0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46}};

typedef struct NvAsyncInfoVtbl {
  NvInspectableVtbl base;
  HRESULT(STDMETHODCALLTYPE* get_Id)(void*, uint32_t*);
  HRESULT(STDMETHODCALLTYPE* get_Status)(void*, int32_t*);
  HRESULT(STDMETHODCALLTYPE* get_ErrorCode)(void*, HRESULT*);
  HRESULT(STDMETHODCALLTYPE* Cancel)(void*);
  HRESULT(STDMETHODCALLTYPE* Close)(void*);
} NvAsyncInfoVtbl;

typedef struct NvAsyncOpVtbl {
  NvInspectableVtbl base;
  HRESULT(STDMETHODCALLTYPE* put_Completed)(void*, void*);
  HRESULT(STDMETHODCALLTYPE* get_Completed)(void*, void**);
  HRESULT(STDMETHODCALLTYPE* GetResults)(void*, void**);
} NvAsyncOpVtbl;

/* Exact WinRT IIDs verified against Microsoft Windows SDK (`windows-0.57.0` WinMD):
 * - `IVibrationDeviceStatics`: {53E2EDED-2290-4AC9-8EB3-1A84122EB71C}
 * - `IPenDeviceStatics`:       {9DFBBE01-0966-5180-BCB4-B85060E39479}
 * - `IPenDevice2`:             {0207D327-7FB8-5566-8C34-F8342037B7F9} */
static const GUID NV_IID_IVIBRATION_DEVICE_STATICS = {
    0x53E2EDEDu, 0x2290u, 0x4AC9u, {0x8E, 0xB3, 0x1A, 0x84, 0x12, 0x2E, 0xB7, 0x1C}};
static const GUID NV_IID_IPEN_DEVICE_STATICS = {
    0x9DFBBE01u, 0x0966u, 0x5180u, {0xBC, 0xB4, 0xB8, 0x50, 0x60, 0xE3, 0x94, 0x79}};
static const GUID NV_IID_IPEN_DEVICE2 = {
    0x0207D327u, 0x7FB8u, 0x5566u, {0x8C, 0x34, 0xF8, 0x34, 0x20, 0x37, 0xB7, 0xF9}};

typedef struct NvVibrationDeviceStaticsVtbl {
  NvInspectableVtbl base;
  HRESULT(STDMETHODCALLTYPE* RequestAccessAsync)(void*, void**);
  HRESULT(STDMETHODCALLTYPE* GetDeviceSelector)(void*, NV_HSTRING*);
  HRESULT(STDMETHODCALLTYPE* FromIdAsync)(void*, NV_HSTRING, void**);
  HRESULT(STDMETHODCALLTYPE* GetDefaultAsync)(void*, void**);
  HRESULT(STDMETHODCALLTYPE* FindAllAsync)(void*, void**);
} NvVibrationDeviceStaticsVtbl;

typedef struct NvVibrationDeviceVtbl {
  NvInspectableVtbl base;
  HRESULT(STDMETHODCALLTYPE* get_Id)(void*, NV_HSTRING*);
  HRESULT(STDMETHODCALLTYPE* get_SimpleHapticsController)(void*, void**);
} NvVibrationDeviceVtbl;

typedef struct NvPenDeviceStaticsVtbl {
  NvInspectableVtbl base;
  HRESULT(STDMETHODCALLTYPE* GetFromPointerId)(void*, uint32_t, void**);
} NvPenDeviceStaticsVtbl;

typedef struct NvPenDevice2Vtbl {
  NvInspectableVtbl base;
  HRESULT(STDMETHODCALLTYPE* get_SimpleHapticsController)(void*, void**);
} NvPenDevice2Vtbl;

typedef struct NvSimpleHapticsControllerFeedbackVtbl {
  NvInspectableVtbl base;
  HRESULT(STDMETHODCALLTYPE* get_Waveform)(void*, uint16_t*);
  HRESULT(STDMETHODCALLTYPE* get_Duration)(void*, int64_t*);
} NvSimpleHapticsControllerFeedbackVtbl;

typedef struct NvFeedbackVectorViewVtbl {
  NvInspectableVtbl base;
  HRESULT(STDMETHODCALLTYPE* GetAt)(void*, uint32_t, void**);
  HRESULT(STDMETHODCALLTYPE* get_Size)(void*, uint32_t*);
} NvFeedbackVectorViewVtbl;

typedef struct NvSimpleHapticsControllerVtbl {
  NvInspectableVtbl base;
  HRESULT(STDMETHODCALLTYPE* get_Id)(void*, NV_HSTRING*);
  HRESULT(STDMETHODCALLTYPE* get_SupportedFeedback)(void*, void**);
  HRESULT(STDMETHODCALLTYPE* get_IsIntensitySupported)(void*, uint8_t*);
  HRESULT(STDMETHODCALLTYPE* get_IsPlayCountSupported)(void*, uint8_t*);
  HRESULT(STDMETHODCALLTYPE* get_IsPlayDurationSupported)(void*, uint8_t*);
  HRESULT(STDMETHODCALLTYPE* get_IsReplayPauseIntervalSupported)(void*, uint8_t*);
  HRESULT(STDMETHODCALLTYPE* StopFeedback)(void*);
  HRESULT(STDMETHODCALLTYPE* SendHapticFeedback)(void*, void*);
  HRESULT(STDMETHODCALLTYPE* SendHapticFeedbackWithIntensity)(void*, void*, double);
} NvSimpleHapticsControllerVtbl;

typedef struct NvCachedFeedback {
  uint16_t waveform;
  void* feedback; /* AddRef'd ISimpleHapticsControllerFeedback* */
} NvCachedFeedback;

#define NV_MAX_WIN_WAVEFORMS 32

typedef struct NvWinHapticsState {
  SRWLOCK lock;
  int initialized;
  int combase_loaded;
  NvRoInitializeFn ro_init;
  NvRoGetActivationFactoryFn ro_get_factory;
  NvWindowsCreateStringRefFn create_str_ref;
  void* controller; /* AddRef'd ISimpleHapticsController* */
  uint8_t intensity_supported;
  uint32_t feedback_count;
  NvCachedFeedback feedbacks[NV_MAX_WIN_WAVEFORMS];
} NvWinHapticsState;

static NvWinHapticsState g_state = {SRWLOCK_INIT, 0, 0, NULL, NULL, NULL, NULL, 0, 0, {{0, NULL}}};

static void nv_release(void* obj) {
  if (obj != NULL) {
    ((NvUnknown*)obj)->vtbl->Release(obj);
  }
}

static void nv_clear_controller_locked(void) {
  for (uint32_t i = 0; i < g_state.feedback_count; ++i) {
    nv_release(g_state.feedbacks[i].feedback);
    g_state.feedbacks[i].feedback = NULL;
    g_state.feedbacks[i].waveform = 0u;
  }
  g_state.feedback_count = 0u;
  g_state.intensity_supported = 0u;
  nv_release(g_state.controller);
  g_state.controller = NULL;
}

static int nv_load_combase_locked(void) {
  if (g_state.combase_loaded) {
    return g_state.ro_get_factory != NULL && g_state.create_str_ref != NULL;
  }
  g_state.combase_loaded = 1;
  HMODULE mod = LoadLibraryW(L"combase.dll");
  if (mod == NULL) {
    return 0;
  }
  g_state.ro_init = (NvRoInitializeFn)(void*)GetProcAddress(mod, "RoInitialize");
  g_state.ro_get_factory =
      (NvRoGetActivationFactoryFn)(void*)GetProcAddress(mod, "RoGetActivationFactory");
  g_state.create_str_ref =
      (NvWindowsCreateStringRefFn)(void*)GetProcAddress(mod, "WindowsCreateStringReference");
  if (g_state.ro_init != NULL) {
    /* 1 = RO_INIT_MULTITHREADED; RPC_E_CHANGED_MODE if caller already init'd STA is fine. */
    (void)g_state.ro_init(1);
  }
  return g_state.ro_get_factory != NULL && g_state.create_str_ref != NULL;
}

/* Bounded non-blocking poll for short WinRT device-discovery async ops (<= 25 ms). */
static HRESULT nv_await_async_op(void* async_op, void** out_result) {
  if (async_op == NULL) return E_POINTER;
  void* info = NULL;
  HRESULT hr = ((NvUnknown*)async_op)->vtbl->QueryInterface(async_op, &NV_IID_IASYNC_INFO, &info);
  if (FAILED(hr) || info == NULL) return hr;
  const NvAsyncInfoVtbl* iv = (const NvAsyncInfoVtbl*)((NvUnknown*)info)->vtbl;
  int32_t status = 0; /* 0 = Started, 1 = Completed, 2 = Canceled, 3 = Error */
  for (int i = 0; i < 25; ++i) {
    hr = iv->get_Status(info, &status);
    if (FAILED(hr) || status != 0) break;
    Sleep(1);
  }
  nv_release(info);
  if (FAILED(hr) || status != 1) return E_FAIL;
  if (out_result == NULL) return S_OK;
  const NvAsyncOpVtbl* ov = (const NvAsyncOpVtbl*)((NvUnknown*)async_op)->vtbl;
  return ov->GetResults(async_op, out_result);
}

static void nv_install_controller_locked(void* controller) {
  nv_clear_controller_locked();
  if (controller == NULL) return;
  g_state.controller = controller; /* Takes caller's ref. */
  const NvSimpleHapticsControllerVtbl* cv =
      (const NvSimpleHapticsControllerVtbl*)((NvUnknown*)controller)->vtbl;
  uint8_t intensity_ok = 0u;
  if (SUCCEEDED(cv->get_IsIntensitySupported(controller, &intensity_ok))) {
    g_state.intensity_supported = intensity_ok != 0u ? 1u : 0u;
  }
  void* vec = NULL;
  if (SUCCEEDED(cv->get_SupportedFeedback(controller, &vec)) && vec != NULL) {
    const NvFeedbackVectorViewVtbl* vv =
        (const NvFeedbackVectorViewVtbl*)((NvUnknown*)vec)->vtbl;
    uint32_t count = 0u;
    if (SUCCEEDED(vv->get_Size(vec, &count))) {
      if (count > NV_MAX_WIN_WAVEFORMS) count = NV_MAX_WIN_WAVEFORMS;
      for (uint32_t i = 0u; i < count; ++i) {
        void* fb = NULL;
        if (SUCCEEDED(vv->GetAt(vec, i, &fb)) && fb != NULL) {
          uint16_t wf = 0u;
          const NvSimpleHapticsControllerFeedbackVtbl* fv =
              (const NvSimpleHapticsControllerFeedbackVtbl*)((NvUnknown*)fb)->vtbl;
          if (SUCCEEDED(fv->get_Waveform(fb, &wf))) {
            g_state.feedbacks[g_state.feedback_count].waveform = wf;
            g_state.feedbacks[g_state.feedback_count].feedback = fb;
            g_state.feedback_count += 1u;
          } else {
            nv_release(fb);
          }
        }
      }
    }
    nv_release(vec);
  }
}

static void nv_discover_default_controller_locked(void) {
  if (g_state.initialized) return;
  g_state.initialized = 1;
  if (!nv_load_combase_locked()) return;

  static const wchar_t kVibClass[] = L"Windows.Devices.Haptics.VibrationDevice";
  NV_HSTRING_HEADER hdr;
  NV_HSTRING hcls = NULL;
  if (FAILED(g_state.create_str_ref(
          kVibClass, (uint32_t)(sizeof(kVibClass) / sizeof(wchar_t) - 1u), &hdr, &hcls))) {
    return;
  }
  void* statics = NULL;
  if (FAILED(g_state.ro_get_factory(hcls, &NV_IID_IVIBRATION_DEVICE_STATICS, &statics)) ||
      statics == NULL) {
    return;
  }
  const NvVibrationDeviceStaticsVtbl* sv =
      (const NvVibrationDeviceStaticsVtbl*)((NvUnknown*)statics)->vtbl;

  void* access_op = NULL;
  if (SUCCEEDED(sv->RequestAccessAsync(statics, &access_op)) && access_op != NULL) {
    (void)nv_await_async_op(access_op, NULL);
    nv_release(access_op);
  }
  void* dev_op = NULL;
  if (SUCCEEDED(sv->GetDefaultAsync(statics, &dev_op)) && dev_op != NULL) {
    void* vib_dev = NULL;
    if (SUCCEEDED(nv_await_async_op(dev_op, &vib_dev)) && vib_dev != NULL) {
      const NvVibrationDeviceVtbl* dv =
          (const NvVibrationDeviceVtbl*)((NvUnknown*)vib_dev)->vtbl;
      void* controller = NULL;
      if (SUCCEEDED(dv->get_SimpleHapticsController(vib_dev, &controller)) && controller != NULL) {
        nv_install_controller_locked(controller);
      }
      nv_release(vib_dev);
    }
    nv_release(dev_op);
  }
  nv_release(statics);
}

static void* nv_find_feedback_locked(uint16_t primary, uint16_t fallback) {
  for (uint32_t i = 0u; i < g_state.feedback_count; ++i) {
    if (g_state.feedbacks[i].waveform == primary) return g_state.feedbacks[i].feedback;
  }
  for (uint32_t i = 0u; i < g_state.feedback_count; ++i) {
    if (g_state.feedbacks[i].waveform == fallback) return g_state.feedbacks[i].feedback;
  }
  return g_state.feedback_count > 0u ? g_state.feedbacks[0].feedback : NULL;
}

int32_t nv_haptics_win_bind_pen_pointer(uint32_t pointer_id) {
  AcquireSRWLockExclusive(&g_state.lock);
  if (!nv_load_combase_locked()) {
    ReleaseSRWLockExclusive(&g_state.lock);
    return NV_HAPTICS_WIN_UNSUPPORTED;
  }
  static const wchar_t kPenClass[] = L"Windows.Devices.Input.PenDevice";
  NV_HSTRING_HEADER hdr;
  NV_HSTRING hcls = NULL;
  int32_t rc = NV_HAPTICS_WIN_UNSUPPORTED;
  if (SUCCEEDED(g_state.create_str_ref(
          kPenClass, (uint32_t)(sizeof(kPenClass) / sizeof(wchar_t) - 1u), &hdr, &hcls))) {
    void* statics = NULL;
    if (SUCCEEDED(g_state.ro_get_factory(hcls, &NV_IID_IPEN_DEVICE_STATICS, &statics)) &&
        statics != NULL) {
      const NvPenDeviceStaticsVtbl* ps =
          (const NvPenDeviceStaticsVtbl*)((NvUnknown*)statics)->vtbl;
      void* pen = NULL;
      if (SUCCEEDED(ps->GetFromPointerId(statics, pointer_id, &pen)) && pen != NULL) {
        void* pen2 = NULL;
        if (SUCCEEDED(((NvUnknown*)pen)->vtbl->QueryInterface(pen, &NV_IID_IPEN_DEVICE2, &pen2)) &&
            pen2 != NULL) {
          const NvPenDevice2Vtbl* pv2 = (const NvPenDevice2Vtbl*)((NvUnknown*)pen2)->vtbl;
          void* controller = NULL;
          if (SUCCEEDED(pv2->get_SimpleHapticsController(pen2, &controller)) &&
              controller != NULL) {
            nv_install_controller_locked(controller);
            g_state.initialized = 1;
            rc = NV_HAPTICS_WIN_OK;
          }
          nv_release(pen2);
        }
        nv_release(pen);
      }
      nv_release(statics);
    }
  }
  ReleaseSRWLockExclusive(&g_state.lock);
  return rc;
}

static int32_t nv_play_style(uint8_t style) {
  NvHapticsWinWaveform spec;
  if (!nv_haptics_win_waveform_for_style(style, &spec)) {
    return NV_HAPTICS_WIN_INVALID_ARG;
  }
  AcquireSRWLockExclusive(&g_state.lock);
  nv_discover_default_controller_locked();
  if (g_state.controller == NULL) {
    ReleaseSRWLockExclusive(&g_state.lock);
    return NV_HAPTICS_WIN_UNSUPPORTED;
  }
  void* fb = nv_find_feedback_locked(spec.primary_waveform, spec.fallback_waveform);
  if (fb == NULL) {
    ReleaseSRWLockExclusive(&g_state.lock);
    return NV_HAPTICS_WIN_UNSUPPORTED;
  }
  const NvSimpleHapticsControllerVtbl* cv =
      (const NvSimpleHapticsControllerVtbl*)((NvUnknown*)g_state.controller)->vtbl;
  HRESULT hr = g_state.intensity_supported
                   ? cv->SendHapticFeedbackWithIntensity(g_state.controller, fb, spec.intensity)
                   : cv->SendHapticFeedback(g_state.controller, fb);
  if (FAILED(hr)) {
    /* Controller disconnected or invalidated: clear cache so next call can re-discover. */
    nv_clear_controller_locked();
    g_state.initialized = 0;
    ReleaseSRWLockExclusive(&g_state.lock);
    return NV_HAPTICS_WIN_UNSUPPORTED;
  }
  ReleaseSRWLockExclusive(&g_state.lock);
  return NV_HAPTICS_WIN_OK;
}

int32_t nv_haptics_win_prepare(uint8_t style) {
  NvHapticsWinWaveform spec;
  if (!nv_haptics_win_waveform_for_style(style, &spec)) {
    return NV_HAPTICS_WIN_INVALID_ARG;
  }
  AcquireSRWLockExclusive(&g_state.lock);
  nv_discover_default_controller_locked();
  const int32_t rc =
      (g_state.controller != NULL && g_state.feedback_count > 0u)
          ? NV_HAPTICS_WIN_OK
          : NV_HAPTICS_WIN_UNSUPPORTED;
  ReleaseSRWLockExclusive(&g_state.lock);
  return rc;
}

#else /* Portable non-Windows build (waveform mapping + honest UNSUPPORTED). */

int32_t nv_haptics_win_bind_pen_pointer(uint32_t pointer_id) {
  (void)pointer_id;
  return NV_HAPTICS_WIN_UNSUPPORTED;
}

static int32_t nv_play_style(uint8_t style) {
  NvHapticsWinWaveform spec;
  if (!nv_haptics_win_waveform_for_style(style, &spec)) {
    return NV_HAPTICS_WIN_INVALID_ARG;
  }
  return NV_HAPTICS_WIN_UNSUPPORTED;
}

int32_t nv_haptics_win_prepare(uint8_t style) {
  NvHapticsWinWaveform spec;
  if (!nv_haptics_win_waveform_for_style(style, &spec)) {
    return NV_HAPTICS_WIN_INVALID_ARG;
  }
  return NV_HAPTICS_WIN_UNSUPPORTED;
}

#endif

int32_t nv_haptics_win_impact(uint8_t style) {
  return nv_play_style(impact_to_style(style));
}

int32_t nv_haptics_win_notification(uint8_t kind) {
  return nv_play_style(notif_to_style(kind));
}

int32_t nv_haptics_win_selection(void) {
  return nv_play_style(NV_HAPTICS_WIN_STYLE_SELECTION);
}

int32_t nv_haptics_win_interaction(uint8_t kind) {
  return nv_play_style(inter_to_style(kind));
}
