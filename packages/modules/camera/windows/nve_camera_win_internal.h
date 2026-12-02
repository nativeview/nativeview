/* Private internal declarations shared across NveCameraWinCore C11 translation units. */
#ifndef NVE_CAMERA_WIN_INTERNAL_H
#define NVE_CAMERA_WIN_INTERNAL_H

#ifdef _WIN32
#ifndef COBJMACROS
#define COBJMACROS
#endif
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#ifndef INITGUID
/* Individual TUs do not define INITGUID; we link mfuuid/uuid/strmiids/dxguid and declare
 * extended camera GUIDs explicitly where needed. */
#endif
#include <windows.h>
#include <objbase.h>
#include <mfapi.h>
#include <mfidl.h>
#include <mfreadwrite.h>
#include <mfcaptureengine.h>
#include <mferror.h>
#include <d3d11.h>
#include <d3d11_1.h>
#if defined(__has_include)
#if __has_include(<d3d11_3.h>)
#include <d3d11_3.h>
#endif
#if __has_include(<d3d11_4.h>)
#include <d3d11_4.h>
#endif
#elif defined(_MSC_VER)
#include <d3d11_4.h>
#endif
#include <dxgi1_2.h>
#include <strmif.h>
#include <ks.h>
#include <ksmedia.h>
#include <ksproxy.h>
#include <wincodec.h>
#include <shlwapi.h>
#endif /* _WIN32 */

#include "nve_camera_win_core.h"

#include <nve/camera/CameraHybridWire.generated.h>

#if defined(__has_include) && __has_include(<nve/camera/nve_camera_policy.generated.h>)
#include <nve/camera/nve_camera_policy.generated.h>
#else
#include "../cxx/include/nve/camera/nve_camera_policy.generated.h"
#endif

/* Keep internal non-static helper symbols distinct in Cargo builds. */
#ifdef NVE_CAMERA_WIN_RUST_BUILD
#define nve_win_cam_utf8_to_wide nve_win_cam_rs_utf8_to_wide
#define nve_win_cam_wide_to_utf8 nve_win_cam_rs_wide_to_utf8
#define nve_win_cam_ensure_com_mf nve_win_cam_rs_ensure_com_mf
#define nve_win_cam_release_com_mf nve_win_cam_rs_release_com_mf
#define nve_win_cam_get_sink nve_win_cam_rs_get_sink
#define nve_win_cam_get_frame_cb nve_win_cam_rs_get_frame_cb
#define nve_win_cam_notify_session_closed nve_win_cam_rs_notify_session_closed
#define nve_win_cam_next_frame_seq nve_win_cam_rs_next_frame_seq
#define nve_win_cam_cancel_record nve_win_cam_rs_cancel_record
#define nve_win_cam_cancel_is_recorded nve_win_cam_rs_cancel_is_recorded
#define nve_win_cam_session_acquire nve_win_cam_rs_session_acquire
#define nve_win_cam_session_release nve_win_cam_rs_session_release
#define nve_win_cam_session_lookup_for_surface nve_win_cam_rs_session_lookup_for_surface
#define nve_win_cam_session_register nve_win_cam_rs_session_register
#define nve_win_cam_session_remove_for_surface nve_win_cam_rs_session_remove_for_surface
#define nve_win_cam_capabilities_impl nve_win_cam_rs_capabilities_impl
#define nve_win_cam_check_permission_impl nve_win_cam_rs_check_permission_impl
#define nve_win_cam_request_permission_impl nve_win_cam_rs_request_permission_impl
#define nve_win_cam_list_devices_impl nve_win_cam_rs_list_devices_impl
#define nve_win_cam_list_formats_impl nve_win_cam_rs_list_formats_impl
#define nve_win_cam_activate_for_config nve_win_cam_rs_activate_for_config
#define nve_win_cam_probe_device_controls nve_win_cam_rs_probe_device_controls
#define nve_win_cam_open_session_impl nve_win_cam_rs_open_session_impl
#define nve_win_cam_configure_session_impl nve_win_cam_rs_configure_session_impl
#define nve_win_cam_set_active_impl nve_win_cam_rs_set_active_impl
#define nve_win_cam_close_session_impl nve_win_cam_rs_close_session_impl
#define nve_win_cam_session_close_sync nve_win_cam_rs_session_close_sync
#define nve_win_cam_session_attach_preview nve_win_cam_rs_session_attach_preview
#define nve_win_cam_session_detach_preview nve_win_cam_rs_session_detach_preview
#define nve_win_cam_session_update_preview nve_win_cam_rs_session_update_preview
#define nve_win_cam_d3d_ring_init nve_win_cam_rs_d3d_ring_init
#define nve_win_cam_d3d_ring_destroy nve_win_cam_rs_d3d_ring_destroy
#define nve_win_cam_session_emit_sample nve_win_cam_rs_session_emit_sample
#define nve_win_cam_session_copy_latest_bgra nve_win_cam_rs_session_copy_latest_bgra
#define nve_win_cam_set_zoom_impl nve_win_cam_rs_set_zoom_impl
#define nve_win_cam_ramp_zoom_impl nve_win_cam_rs_ramp_zoom_impl
#define nve_win_cam_cancel_zoom_ramp_impl nve_win_cam_rs_cancel_zoom_ramp_impl
#define nve_win_cam_set_torch_impl nve_win_cam_rs_set_torch_impl
#define nve_win_cam_focus_point_impl nve_win_cam_rs_focus_point_impl
#define nve_win_cam_set_exposure_bias_impl nve_win_cam_rs_set_exposure_bias_impl
#define nve_win_cam_set_manual_exposure_impl nve_win_cam_rs_set_manual_exposure_impl
#define nve_win_cam_set_white_balance_impl nve_win_cam_rs_set_white_balance_impl
#define nve_win_cam_set_3a_lock_impl nve_win_cam_rs_set_3a_lock_impl
#define nve_win_cam_stop_zoom_ramp_sync nve_win_cam_rs_stop_zoom_ramp_sync
#define nve_win_cam_take_photo_impl nve_win_cam_rs_take_photo_impl
#define nve_win_cam_start_recording_impl nve_win_cam_rs_start_recording_impl
#define nve_win_cam_pause_recording_impl nve_win_cam_rs_pause_recording_impl
#define nve_win_cam_resume_recording_impl nve_win_cam_rs_resume_recording_impl
#define nve_win_cam_stop_recording_impl nve_win_cam_rs_stop_recording_impl
#define nve_win_cam_recorder_on_video_sample nve_win_cam_rs_recorder_on_video_sample
#define nve_win_cam_recorder_cancel_sync nve_win_cam_rs_recorder_cancel_sync
#define nve_win_cam_volume_available_bytes_w nve_win_cam_rs_volume_available_bytes_w
#endif

#ifdef _WIN32

/* Guarded Windows SDK Extended Camera Control constants for MinGW compatibility (verified
 * byte-for-byte against Microsoft win32metadata `Windows.Win32.Media.KernelStreaming`). */
static const GUID NVE_KSPROPERTYSETID_EXTENDED_CAMERA_CONTROL = {
    0x1cb79112u, 0xc0d2u, 0x4213u, {0x9cu, 0xa6u, 0xcdu, 0x4fu, 0xdbu, 0x92u, 0x79u, 0x72u}
};

#ifndef KSCAMERA_EXTENDEDPROP_FILTERSCOPE
#define KSCAMERA_EXTENDEDPROP_FILTERSCOPE 0xFFFFFFFFu
#define KSPROPERTY_CAMERACONTROL_EXTENDED_TORCHMODE 8u
#define KSPROPERTY_CAMERACONTROL_EXTENDED_WHITEBALANCEMODE 11u
#define KSPROPERTY_CAMERACONTROL_EXTENDED_EXPOSUREMODE 12u
#define KSPROPERTY_CAMERACONTROL_EXTENDED_FOCUSMODE 13u
#define KSPROPERTY_CAMERACONTROL_EXTENDED_EVCOMPENSATION 16u
#define KSPROPERTY_CAMERACONTROL_EXTENDED_ROI_ISPCONTROL 22u
#define KSPROPERTY_CAMERACONTROL_EXTENDED_ZOOM 24u
#define KSPROPERTY_CAMERACONTROL_EXTENDED_ISO_ADVANCED 26u

#define KSCAMERA_EXTENDEDPROP_VIDEOTORCH_OFF 0ULL
#define KSCAMERA_EXTENDEDPROP_VIDEOTORCH_ON 1ULL
#define KSCAMERA_EXTENDEDPROP_VIDEOTORCH_ON_ADJUSTABLEPOWER 2ULL

#define KSCAMERA_EXTENDEDPROP_VIDEOPROCFLAG_AUTO 1ULL
#define KSCAMERA_EXTENDEDPROP_VIDEOPROCFLAG_MANUAL 2ULL
#define KSCAMERA_EXTENDEDPROP_VIDEOPROCFLAG_LOCK 4ULL

#define KSCAMERA_EXTENDEDPROP_FOCUS_CONTINUOUS 256ULL
#define KSCAMERA_EXTENDEDPROP_FOCUS_CONTINUOUSLOCK 512ULL
#define KSCAMERA_EXTENDEDPROP_FOCUS_UNLOCK 1024ULL
#define KSCAMERA_EXTENDEDPROP_FOCUS_REGIONBASED 4096ULL

#define KSCAMERA_EXTENDEDPROP_ISO_AUTO 1ULL
#define KSCAMERA_EXTENDEDPROP_ISO_MANUAL 36028797018963968ULL

#define KSCAMERA_EXTENDEDPROP_EVCOMP_SIXTHSTEP 1ULL
#define KSCAMERA_EXTENDEDPROP_EVCOMP_QUARTERSTEP 2ULL
#define KSCAMERA_EXTENDEDPROP_EVCOMP_THIRDSTEP 4ULL
#define KSCAMERA_EXTENDEDPROP_EVCOMP_HALFSTEP 8ULL
#define KSCAMERA_EXTENDEDPROP_EVCOMP_FULLSTEP 16ULL

#define KSCAMERA_EXTENDEDPROP_WHITEBALANCE_TEMPERATURE 1u
#define KSCAMERA_EXTENDEDPROP_ZOOM_DEFAULT 0ULL
#define KSCAMERA_EXTENDEDPROP_ZOOM_DIRECT 1ULL

typedef struct NveKsCameraExtHeader {
  ULONG Version;
  ULONG PinId;
  ULONG Size;
  ULONG Result;
  ULONGLONG Flags;
  ULONGLONG Capability;
} NveKsCameraExtHeader;

typedef union NveKsCameraExtValueUnion {
  double dbl;
  ULONGLONG ull;
  ULONG ul;
  ULONGLONG ratio;
  LONG l;
  LONGLONG ll;
} NveKsCameraExtValueUnion;

typedef struct NveKsCameraExtValue {
  NveKsCameraExtValueUnion Value;
} NveKsCameraExtValue;

typedef struct NveKsCameraExtVideoProcSetting {
  ULONG Mode;
  LONG Min;
  LONG Max;
  LONG Step;
  NveKsCameraExtValue VideoProc;
  ULONGLONG Reserved;
} NveKsCameraExtVideoProcSetting;

typedef struct NveKsCameraExtEvComp {
  ULONG Mode;
  LONG Min;
  LONG Max;
  LONG Value;
  ULONGLONG Reserved;
} NveKsCameraExtEvComp;

typedef struct NveKsCameraExtRoiHeader {
  ULONG Size;
  ULONG ControlCount;
  ULONGLONG Reserved;
} NveKsCameraExtRoiHeader;

typedef struct NveKsCameraExtRoiControl {
  ULONG ControlId;
  ULONG ROICount;
  ULONG Result;
  ULONG Reserved;
} NveKsCameraExtRoiControl;

typedef struct NveKsCameraExtRoiInfo {
  RECT Region;
  ULONGLONG Flags;
  LONG Weight;
  LONG RegionOfInterestType;
} NveKsCameraExtRoiInfo;

typedef struct NveKsCameraExtRoiFocus {
  NveKsCameraExtRoiInfo ROIInfo;
  ULONGLONG Reserved;
} NveKsCameraExtRoiFocus;
#else
typedef KSCAMERA_EXTENDEDPROP_HEADER NveKsCameraExtHeader;
typedef KSCAMERA_EXTENDEDPROP_VALUE NveKsCameraExtValue;
typedef KSCAMERA_EXTENDEDPROP_VIDEOPROCSETTING NveKsCameraExtVideoProcSetting;
typedef KSCAMERA_EXTENDEDPROP_EVCOMPENSATION NveKsCameraExtEvComp;
typedef KSCAMERA_EXTENDEDPROP_ROI_ISPCONTROLHEADER NveKsCameraExtRoiHeader;
typedef KSCAMERA_EXTENDEDPROP_ROI_ISPCONTROL NveKsCameraExtRoiControl;
typedef KSCAMERA_EXTENDEDPROP_ROI_INFO NveKsCameraExtRoiInfo;
typedef KSCAMERA_EXTENDEDPROP_ROI_FOCUS NveKsCameraExtRoiFocus;
#endif

#if defined(__ID3D11Device5_INTERFACE_DEFINED__) && \
    defined(__ID3D11Fence_INTERFACE_DEFINED__) && \
    defined(__ID3D11DeviceContext4_INTERFACE_DEFINED__)
#define NVE_WIN_CAM_HAS_D3D11_FENCE 1
#else
#define NVE_WIN_CAM_HAS_D3D11_FENCE 0
#endif

enum {
  NVE_WIN_CAM_MAX_SESSIONS = 16u,
  NVE_WIN_CAM_RING_SLOTS = 3u,
  NVE_WIN_CAM_MAX_CANCEL_TOMBSTONES = 256u,
};

#define NVE_COM_SAFE_RELEASE(p)                                \
  do {                                                         \
    if ((p) != NULL) {                                         \
      IUnknown_Release((IUnknown*)(p));                        \
      (p) = NULL;                                              \
    }                                                          \
  } while (0)

typedef struct NveWinCameraSession NveWinCameraSession;
typedef struct NveWinRecorder NveWinRecorder;

typedef struct NveWinD3d11Slot {
  ID3D11Texture2D* texture;
  ID3D11VideoProcessorOutputView* vp_out_view;
  HANDLE shared_handle;
  volatile LONG in_use;
  uint32_t width;
  uint32_t height;
} NveWinD3d11Slot;

typedef struct NveWinD3d11Ring {
  CRITICAL_SECTION lock;
  bool lock_init;
  ID3D11Device* device;
  ID3D11DeviceContext* context;
  ID3D11VideoDevice* video_device;
  ID3D11VideoContext* video_context;
  ID3D11VideoProcessorEnumerator* vp_enum;
  ID3D11VideoProcessor* vp;
  ID3D11Texture2D* cpu_upload_tex;
  ID3D11Texture2D* staging_tex;
  UINT dxgi_reset_token;
  IMFDXGIDeviceManager* dxgi_mgr;
#if NVE_WIN_CAM_HAS_D3D11_FENCE
  ID3D11Fence* fence;
  HANDLE fence_shared_handle;
#endif
  NveWinD3d11Slot slots[NVE_WIN_CAM_RING_SLOTS];
  uint32_t width;
  uint32_t height;
  DXGI_FORMAT input_format;
  uint32_t input_width;
  uint32_t input_height;
  uint32_t next_slot;
  uint32_t latest_slot;
  bool has_latest;
  bool active;
} NveWinD3d11Ring;

typedef struct NveWinDeviceRanges {
  bool has_zoom;
  LONG zoom_min;
  LONG zoom_max;
  LONG zoom_step;
  float min_zoom;
  float max_zoom;
  bool has_exposure;
  LONG exp_min;
  LONG exp_max;
  LONG exp_step;
  float min_ev;
  float max_ev;
  bool has_wb;
  LONG wb_min;
  LONG wb_max;
  LONG wb_step;
  bool has_focus;
  bool has_torch;
  bool supports_manual_3a;
  float min_iso;
  float max_iso;
  uint64_t min_exp_ns;
  uint64_t max_exp_ns;
} NveWinDeviceRanges;

typedef struct NveWinZoomRamp {
  HANDLE thread;
  HANDLE cancel_event;
  float target_zoom;
  float rate;
  volatile LONG running;
} NveWinZoomRamp;

struct NveWinCameraSession {
  volatile LONG ref_count;
  volatile LONG closed;
  NveCameraWinCore* core;
  uint32_t session_id;
  NveSurfaceToken surface;
  SRWLOCK state_lock;

  wchar_t device_id_w[512];
  bool is_front;
  bool headless;
  bool active;
  bool hdr_enabled;
  bool enable_audio;
  uint32_t width;
  uint32_t height;
  float current_zoom;
  NveWinDeviceRanges ranges;

  IMFMediaSource* video_source;
  IMFCaptureEngine* engine;
  IMFCapturePreviewSink* preview_sink;
  IMFCapturePhotoSink* photo_sink;
  IMFCaptureEngineOnEventCallback* event_cb;
  IMFCaptureEngineOnSampleCallback* sample_cb;
  HANDLE init_event;
  HRESULT init_hr;

  NveWinD3d11Ring ring;
  NveWinZoomRamp zoom_ramp;
  NveWinRecorder* recorder;

  HWND preview_hwnd;
  uint8_t preview_resize_mode;
  uint8_t preview_mirror_mode;
  uint8_t preview_orientation_lock;
};

struct NveCameraWinCore {
  NveModCameraHostOps ops;
  SRWLOCK lock;
  NveDirectEventSink sink;
  NveCameraWinFrameFn frame_cb;
  void* frame_ctx;
  NveCameraWinSessionClosedFn session_closed_cb;
  void* session_closed_ctx;
  volatile LONGLONG frame_seq;
  uint32_t next_session_id;
  NveWinCameraSession* sessions[NVE_WIN_CAM_MAX_SESSIONS];
  uint64_t cancel_ring[NVE_WIN_CAM_MAX_CANCEL_TOMBSTONES];
  uint32_t cancel_head;
  uint32_t cancel_count;
  bool destroyed;
};

/* Shared Win32 UTF-8/UTF-16 and COM/MF helpers. */
bool nve_win_cam_utf8_to_wide(
    const char* utf8, size_t utf8_len, wchar_t* out_w, size_t out_cap);
size_t nve_win_cam_wide_to_utf8(
    const wchar_t* wide, char* out_utf8, size_t out_cap);
bool nve_win_cam_ensure_com_mf(bool* out_com_inited, bool* out_mf_started);
void nve_win_cam_release_com_mf(bool com_inited, bool mf_started);

/* Core state & session table helpers (`nve_camera_win_ops.c`). */
NveDirectEventSink nve_win_cam_get_sink(NveCameraWinCore* core);
void nve_win_cam_get_frame_cb(
    NveCameraWinCore* core, NveCameraWinFrameFn* out_cb, void** out_ctx);
void nve_win_cam_notify_session_closed(NveCameraWinCore* core, uint32_t session_id);
uint64_t nve_win_cam_next_frame_seq(NveCameraWinCore* core);
void nve_win_cam_cancel_record(NveCameraWinCore* core, uint64_t request_id);
bool nve_win_cam_cancel_is_recorded(NveCameraWinCore* core, uint64_t request_id);

void nve_win_cam_session_acquire(NveWinCameraSession* session);
void nve_win_cam_session_release(NveWinCameraSession* session);
NveWinCameraSession* nve_win_cam_session_lookup_for_surface(
    NveCameraWinCore* core, NveSurfaceToken surface, uint32_t session_id);
uint32_t nve_win_cam_session_register(
    NveCameraWinCore* core, NveWinCameraSession* session);
NveWinCameraSession* nve_win_cam_session_remove_for_surface(
    NveCameraWinCore* core, NveSurfaceToken surface, uint32_t session_id);

/* Discovery & permission ops (`nve_camera_win_discovery.c`). */
int32_t nve_win_cam_capabilities_impl(
    void* host_ctx, NveSurfaceToken surface, NveHybridCameraCapabilities* out_ok);
int32_t nve_win_cam_check_permission_impl(
    void* host_ctx, NveSurfaceToken surface, uint8_t include_audio,
    NveHybridCameraPermissionState* out_ok);
int32_t nve_win_cam_request_permission_impl(
    void* host_ctx, NveSurfaceToken surface, uint64_t request_id, uint8_t include_audio,
    NveAsyncBytesDone on_done, void* done_ctx);
int32_t nve_win_cam_list_devices_impl(
    void* host_ctx, NveSurfaceToken surface, NveBytesSink on_ok, void* ok_ctx);
int32_t nve_win_cam_list_formats_impl(
    void* host_ctx, NveSurfaceToken surface, const uint8_t* device_id_ptr, size_t device_id_len,
    NveBytesSink on_ok, void* ok_ctx);
IMFActivate* nve_win_cam_activate_for_config(
    const NveHybridCameraSessionConfigDecodeView* cfg,
    wchar_t* out_symlink,
    size_t out_symlink_cap,
    bool* out_is_front);
void nve_win_cam_probe_device_controls(
    IMFMediaSource* source, NveWinDeviceRanges* out_ranges);

/* Session & D3D11 ring ops (`nve_camera_win_session.c`). */
int32_t nve_win_cam_open_session_impl(
    NveCameraWinCore* core, NveSurfaceToken surface, uint64_t request_id,
    const uint8_t* config_ptr, size_t config_len, NveAsyncBytesDone on_done, void* done_ctx);
int32_t nve_win_cam_configure_session_impl(
    NveCameraWinCore* core, NveSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* config_ptr, size_t config_len, NveAsyncBytesDone on_done, void* done_ctx);
int32_t nve_win_cam_set_active_impl(
    NveCameraWinCore* core, NveSurfaceToken surface, uint32_t session_id, uint8_t active);
int32_t nve_win_cam_close_session_impl(
    NveCameraWinCore* core, NveSurfaceToken surface, uint32_t session_id);
void nve_win_cam_session_close_sync(NveWinCameraSession* session);
int32_t nve_win_cam_session_attach_preview(
    NveWinCameraSession* session, HWND hwnd, uint8_t resize_mode,
    uint8_t mirror_mode, uint8_t orientation_lock);
void nve_win_cam_session_detach_preview(NveWinCameraSession* session, HWND hwnd);
void nve_win_cam_session_update_preview(
    NveWinCameraSession* session, HWND hwnd, uint8_t resize_mode,
    uint8_t mirror_mode, uint8_t orientation_lock);

/* D3D11 shared-texture ring & zero-copy frame emission (`nve_camera_win_d3d11.c`). */
bool nve_win_cam_d3d_ring_init(NveWinD3d11Ring* ring, uint32_t w, uint32_t h);
void nve_win_cam_d3d_ring_destroy(NveWinD3d11Ring* ring);
void nve_win_cam_session_emit_sample(NveWinCameraSession* session, IMFSample* sample);
bool nve_win_cam_session_copy_latest_bgra(
    NveWinCameraSession* session, uint8_t** out_pixels, uint32_t* out_w, uint32_t* out_h);

/* Controls (`nve_camera_win_controls.c`). */
int32_t nve_win_cam_set_zoom_impl(
    NveCameraWinCore* core, NveSurfaceToken surface, uint32_t session_id, float zoom);
int32_t nve_win_cam_ramp_zoom_impl(
    NveCameraWinCore* core, NveSurfaceToken surface, uint32_t session_id, float zoom, float rate);
int32_t nve_win_cam_cancel_zoom_ramp_impl(
    NveCameraWinCore* core, NveSurfaceToken surface, uint32_t session_id);
int32_t nve_win_cam_set_torch_impl(
    NveCameraWinCore* core, NveSurfaceToken surface, uint32_t session_id,
    NveHybridCameraTorchMode mode);
int32_t nve_win_cam_focus_point_impl(
    NveCameraWinCore* core, NveSurfaceToken surface, uint32_t session_id, float x, float y);
int32_t nve_win_cam_set_exposure_bias_impl(
    NveCameraWinCore* core, NveSurfaceToken surface, uint32_t session_id, float ev);
int32_t nve_win_cam_set_manual_exposure_impl(
    NveCameraWinCore* core, NveSurfaceToken surface, uint32_t session_id,
    float iso, uint64_t duration_ns);
int32_t nve_win_cam_set_white_balance_impl(
    NveCameraWinCore* core, NveSurfaceToken surface, uint32_t session_id,
    NveHybridCameraWhiteBalanceMode mode, float temperature_k, float tint);
int32_t nve_win_cam_set_3a_lock_impl(
    NveCameraWinCore* core, NveSurfaceToken surface, uint32_t session_id,
    uint8_t lock_af, uint8_t lock_ae, uint8_t lock_awb);
void nve_win_cam_stop_zoom_ramp_sync(NveWinCameraSession* session);

/* Capture & recording (`nve_camera_win_capture.c`). */
int32_t nve_win_cam_take_photo_impl(
    NveCameraWinCore* core, NveSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* opts_ptr, size_t opts_len, NveAsyncBytesDone on_done, void* done_ctx);
int32_t nve_win_cam_start_recording_impl(
    NveCameraWinCore* core, NveSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* opts_ptr, size_t opts_len, NveAsyncBytesDone on_done, void* done_ctx);
int32_t nve_win_cam_pause_recording_impl(
    NveCameraWinCore* core, NveSurfaceToken surface, uint32_t session_id);
int32_t nve_win_cam_resume_recording_impl(
    NveCameraWinCore* core, NveSurfaceToken surface, uint32_t session_id);
int32_t nve_win_cam_stop_recording_impl(
    NveCameraWinCore* core, NveSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    NveAsyncBytesDone on_done, void* done_ctx);
void nve_win_cam_recorder_on_video_sample(
    NveWinCameraSession* session, IMFSample* sample);
void nve_win_cam_recorder_cancel_sync(NveWinCameraSession* session);
bool nve_win_cam_volume_available_bytes_w(const wchar_t* path_w, uint64_t* out_bytes);

#endif /* _WIN32 */

#endif /* NVE_CAMERA_WIN_INTERNAL_H */
