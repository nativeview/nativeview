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
#include <windows.h>
#include <objbase.h>
#include <mfapi.h>
#include <mfidl.h>
#include <mfreadwrite.h>
#include <mfcaptureengine.h>
#include <mferror.h>
#include <d3d10.h>
#include <d3d11.h>
#include <d3d11_1.h>
#ifdef __has_include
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

#ifdef __has_include
#if __has_include(<nve/camera/nve_camera_policy.generated.h>)
#include <nve/camera/nve_camera_policy.generated.h>
#else
#include "../cxx/include/nve/camera/nve_camera_policy.generated.h"
#endif
#else
#include <nve/camera/nve_camera_policy.generated.h>
#endif

/* Keep internal non-static helper symbols distinct in Cargo builds. */
#ifdef NVE_CAMERA_WIN_RUST_BUILD
#define nve_win_cam_utf8_to_wide nve_win_cam_rs_utf8_to_wide
#define nve_win_cam_wide_to_utf8 nve_win_cam_rs_wide_to_utf8
#define nve_win_cam_wcs_copy nve_win_cam_rs_wcs_copy
#define nve_win_cam_wcs_append nve_win_cam_rs_wcs_append
#define nve_win_cam_thread_com_enter nve_win_cam_rs_thread_com_enter
#define nve_win_cam_thread_com_leave nve_win_cam_rs_thread_com_leave
#define nve_win_cam_core_ensure_mf nve_win_cam_rs_core_ensure_mf
#define nve_win_cam_core_acquire nve_win_cam_rs_core_acquire
#define nve_win_cam_core_release nve_win_cam_rs_core_release
#define nve_win_cam_begin_sink_cb nve_win_cam_rs_begin_sink_cb
#define nve_win_cam_end_sink_cb nve_win_cam_rs_end_sink_cb
#define nve_win_cam_begin_frame_cb nve_win_cam_rs_begin_frame_cb
#define nve_win_cam_end_frame_cb nve_win_cam_rs_end_frame_cb
#define nve_win_cam_notify_session_closed nve_win_cam_rs_notify_session_closed
#define nve_win_cam_next_frame_seq nve_win_cam_rs_next_frame_seq
#define nve_win_cam_next_photo_seq nve_win_cam_rs_next_photo_seq
#define nve_win_cam_cancel_record nve_win_cam_rs_cancel_record
#define nve_win_cam_cancel_is_recorded nve_win_cam_rs_cancel_is_recorded
#define nve_win_cam_session_acquire nve_win_cam_rs_session_acquire
#define nve_win_cam_session_release nve_win_cam_rs_session_release
#define nve_win_cam_session_lookup_for_surface nve_win_cam_rs_session_lookup_for_surface
#define nve_win_cam_session_lookup_by_device nve_win_cam_rs_session_lookup_by_device
#define nve_win_cam_session_register nve_win_cam_rs_session_register
#define nve_win_cam_session_remove_for_surface nve_win_cam_rs_session_remove_for_surface
#define nve_win_cam_session_get_source nve_win_cam_rs_session_get_source
#define nve_win_cam_session_get_engine nve_win_cam_rs_session_get_engine
#define nve_win_cam_session_get_preview_sink nve_win_cam_rs_session_get_preview_sink
#define nve_win_cam_capabilities_impl nve_win_cam_rs_capabilities_impl
#define nve_win_cam_check_permission_impl nve_win_cam_rs_check_permission_impl
#define nve_win_cam_request_permission_impl nve_win_cam_rs_request_permission_impl
#define nve_win_cam_list_devices_impl nve_win_cam_rs_list_devices_impl
#define nve_win_cam_list_formats_impl nve_win_cam_rs_list_formats_impl
#define nve_win_cam_activate_for_config nve_win_cam_rs_activate_for_config
#define nve_win_cam_probe_device_controls nve_win_cam_rs_probe_device_controls
#define nve_win_cam_mf_subtype_to_fourcc nve_win_cam_rs_mf_subtype_to_fourcc
#define nve_win_cam_open_session_impl nve_win_cam_rs_open_session_impl
#define nve_win_cam_configure_session_impl nve_win_cam_rs_configure_session_impl
#define nve_win_cam_set_active_impl nve_win_cam_rs_set_active_impl
#define nve_win_cam_close_session_impl nve_win_cam_rs_close_session_impl
#define nve_win_cam_session_close_sync nve_win_cam_rs_session_close_sync
#define nve_win_cam_session_attach_preview nve_win_cam_rs_session_attach_preview
#define nve_win_cam_session_detach_preview nve_win_cam_rs_session_detach_preview
#define nve_win_cam_session_update_preview nve_win_cam_rs_session_update_preview
#define nve_win_cam_apply_preview_format nve_win_cam_rs_apply_preview_format
#define nve_win_cam_d3d_ring_init nve_win_cam_rs_d3d_ring_init
#define nve_win_cam_d3d_ring_destroy nve_win_cam_rs_d3d_ring_destroy
#define NVE_IID_IKsControl nve_win_rs_iid_iks_control
#define NVE_KSPROPERTYSETID_EXTENDED_CAMERA_CONTROL nve_win_rs_kspropset_ext_cam
#define NVE_IID_IDXGIResource1 nve_win_rs_iid_idxgi_resource1
#define NVE_IID_IDXGIDevice nve_win_rs_iid_idxgi_device
#define NVE_IID_IDXGIFactory2 nve_win_rs_iid_idxgi_factory2
#define NVE_IID_ID3D11Texture2D nve_win_rs_iid_id3d11_texture2d
#define NVE_IID_ID3D10Multithread nve_win_rs_iid_id3d10_multithread
#define NVE_IID_ID3D11VideoDevice nve_win_rs_iid_id3d11_video_device
#define NVE_IID_ID3D11VideoContext nve_win_rs_iid_id3d11_video_context
#define NVE_IID_ID3D11VideoContext1 nve_win_rs_iid_id3d11_video_context1
#define NVE_IID_ID3D11Device5 nve_win_rs_iid_id3d11_device5
#define NVE_IID_ID3D11Fence nve_win_rs_iid_id3d11_fence
#define NVE_IID_ID3D11DeviceContext4 nve_win_rs_iid_id3d11_device_context4
#define nve_win_cam_d3d_ring_resize nve_win_cam_rs_d3d_ring_resize
#define nve_win_cam_d3d_ring_set_preview_hwnd nve_win_cam_rs_d3d_ring_set_preview_hwnd
#define nve_win_cam_cb_other_inflight nve_win_cam_rs_cb_other_inflight
#define nve_win_d3d_gen_acquire nve_win_rs_d3d_gen_acquire
#define nve_win_d3d_gen_release nve_win_rs_d3d_gen_release
#define nve_win_d3d_copy_tex_to_buf nve_win_rs_d3d_copy_tex_to_buf
#define nve_win_d3d_ring_ensure_gen_locked nve_win_rs_d3d_ring_ensure_gen_locked
#define nve_win_d3d_ring_ensure_vp_locked nve_win_rs_d3d_ring_ensure_vp_locked
#define nve_win_d3d_present_to_hwnd_locked nve_win_rs_d3d_present_to_hwnd_locked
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
#define nve_win_cam_take_snapshot_impl nve_win_cam_rs_take_snapshot_impl
#define nve_win_cam_start_recording_impl nve_win_cam_rs_start_recording_impl
#define nve_win_cam_pause_recording_impl nve_win_cam_rs_pause_recording_impl
#define nve_win_cam_resume_recording_impl nve_win_cam_rs_resume_recording_impl
#define nve_win_cam_stop_recording_impl nve_win_cam_rs_stop_recording_impl
#define nve_win_cam_recorder_on_video_sample nve_win_cam_rs_recorder_on_video_sample
#define nve_win_cam_recorder_cancel_sync nve_win_cam_rs_recorder_cancel_sync
#define nve_win_cam_volume_available_bytes_w nve_win_cam_rs_volume_available_bytes_w
#endif

#ifdef _WIN32

/* Explicit GUIDs defined once in `nve_camera_win_d3d11.c` (verified against Windows SDK / MinGW)
 * so linking works identically across MSVC and MinGW without `dxguid`/`ksguid` or unused-const
 * warnings. */
extern const GUID NVE_IID_IKsControl;
extern const GUID NVE_KSPROPERTYSETID_EXTENDED_CAMERA_CONTROL;
extern const GUID NVE_IID_IDXGIResource1;
extern const GUID NVE_IID_IDXGIDevice;
extern const GUID NVE_IID_IDXGIFactory2;
extern const GUID NVE_IID_ID3D11Texture2D;
extern const GUID NVE_IID_ID3D10Multithread;
extern const GUID NVE_IID_ID3D11VideoDevice;
extern const GUID NVE_IID_ID3D11VideoContext;
extern const GUID NVE_IID_ID3D11VideoContext1;
extern const GUID NVE_IID_ID3D11Device5;
extern const GUID NVE_IID_ID3D11Fence;
extern const GUID NVE_IID_ID3D11DeviceContext4;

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
  NVE_WIN_CAM_MAX_INFLIGHT_TIDS = 32u,
  NVE_WIN_CAM_CB_KIND_SINK = 1u,
  NVE_WIN_CAM_CB_KIND_FRAME = 2u,
  NVE_WIN_CAM_CB_KIND_CLOSED = 3u,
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
typedef struct NveWinD3dRingGen NveWinD3dRingGen;

typedef struct NveWinD3d11Slot {
  ID3D11Texture2D* texture;
  ID3D11VideoProcessorOutputView* vp_out_view;
  HANDLE shared_handle;
  volatile LONG in_use;
  uint32_t width;
  uint32_t height;
} NveWinD3d11Slot;

/* Atomic-refcounted D3D11 ring generation: every emitted `NveVideoFrame` lease retains a ref on
 * its `NveWinD3dRingGen` so NT shared texture/fence handles and D3D11 resources stay valid across
 * resolution changes and session teardown until all consumer leases drop. */
struct NveWinD3dRingGen {
  volatile LONG ref_count;
  uint64_t gen_id;
  CRITICAL_SECTION gpu_lock;
  ID3D11Device* device;
  ID3D11DeviceContext* context;
#if NVE_WIN_CAM_HAS_D3D11_FENCE
  ID3D11DeviceContext4* context4;
  ID3D11Fence* fence;
  HANDLE fence_shared_handle;
#endif
  NveWinD3d11Slot slots[NVE_WIN_CAM_RING_SLOTS];
  uint32_t width;
  uint32_t height;
};

typedef struct NveWinD3d11Ring {
  CRITICAL_SECTION lock;
  bool lock_init;
  ID3D11Device* device;
  ID3D11DeviceContext* context;
#if NVE_WIN_CAM_HAS_D3D11_FENCE
  ID3D11DeviceContext4* context4;
#endif
  ID3D11VideoDevice* video_device;
  ID3D11VideoContext* video_context;
  ID3D11VideoProcessorEnumerator* vp_enum;
  ID3D11VideoProcessor* vp;
  UINT dxgi_reset_token;
  IMFDXGIDeviceManager* dxgi_mgr;
  NveWinD3dRingGen* gen;
  uint64_t next_gen_id;
  uint64_t vp_gen_id;
  DXGI_FORMAT input_format;
  uint32_t input_width;
  uint32_t input_height;
  uint32_t next_slot;
  uint32_t latest_slot;
  bool has_latest;
  bool active;
  HWND swap_hwnd;
  IDXGISwapChain1* swap_chain;
  uint32_t swap_w;
  uint32_t swap_h;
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
  bool has_ev_comp;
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
  SRWLOCK op_lock;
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
  uint32_t fps_num;
  uint32_t fps_den;
  GUID video_subtype;
  uint16_t sensor_orientation_exif;
  float current_zoom;
  NveWinDeviceRanges ranges;

  IMFMediaSource* video_source;
  IMFCaptureEngine* engine;
  IMFCapturePreviewSink* preview_sink;
  DWORD preview_stream_idx;
  IMFCaptureEngineOnEventCallback* event_cb;
  IMFCaptureEngineOnSampleCallback* sample_cb;
  HANDLE init_event;
  HANDLE stop_event;
  HRESULT init_hr;

  NveWinD3d11Ring ring;
  NveWinZoomRamp zoom_ramp;
  NveWinRecorder* recorder;

  HWND preview_hwnd;
  uint8_t preview_resize_mode;
  uint8_t preview_mirror_mode;
  uint8_t preview_orientation_lock;
};

typedef struct NveWinCbThreadSlot {
  DWORD tid;
  uint8_t kind;
} NveWinCbThreadSlot;

struct NveCameraWinCore {
  volatile LONG ref_count;
  volatile LONG destroyed;
  NveModCameraHostOps ops;
  SRWLOCK lock;
  SRWLOCK cb_lock;
  CONDITION_VARIABLE cb_cv;
  uint32_t inflight_sink_cb;
  uint32_t inflight_frame_cb;
  uint32_t inflight_closed_cb;
  NveWinCbThreadSlot inflight_tids[NVE_WIN_CAM_MAX_INFLIGHT_TIDS];
  NveDirectEventSink sink;
  NveCameraWinFrameFn frame_cb;
  void* frame_ctx;
  NveCameraWinSessionClosedFn session_closed_cb;
  void* session_closed_ctx;
  volatile LONGLONG frame_seq;
  volatile LONGLONG photo_seq;
  uint32_t next_session_id;
  NveWinCameraSession* sessions[NVE_WIN_CAM_MAX_SESSIONS];
  uint64_t cancel_ring[NVE_WIN_CAM_MAX_CANCEL_TOMBSTONES];
  uint32_t cancel_head;
  uint32_t cancel_count;
  bool mf_started;
};

/* Shared Win32 UTF-8/UTF-16, bounded wide-string, and COM/MF lifetime helpers. */
bool nve_win_cam_utf8_to_wide(
    const char* utf8, size_t utf8_len, wchar_t* out_w, size_t out_cap);
size_t nve_win_cam_wide_to_utf8(
    const wchar_t* wide, char* out_utf8, size_t out_cap);
void nve_win_cam_wcs_copy(wchar_t* dst, size_t dst_cap, const wchar_t* src);
void nve_win_cam_wcs_append(wchar_t* dst, size_t dst_cap, const wchar_t* suffix);
bool nve_win_cam_thread_com_enter(bool* out_com_inited);
void nve_win_cam_thread_com_leave(bool com_inited);
bool nve_win_cam_core_ensure_mf(NveCameraWinCore* core);
void nve_win_cam_core_acquire(NveCameraWinCore* core);
void nve_win_cam_core_release(NveCameraWinCore* core);

/* Core callback-draining & session table helpers (`nve_camera_win_core_state.c`). */
uint32_t nve_win_cam_cb_other_inflight(NveCameraWinCore* core, uint8_t kind);
bool nve_win_cam_begin_sink_cb(NveCameraWinCore* core, NveDirectEventSink* out_sink);
void nve_win_cam_end_sink_cb(NveCameraWinCore* core);
bool nve_win_cam_begin_frame_cb(
    NveCameraWinCore* core, NveCameraWinFrameFn* out_cb, void** out_ctx);
void nve_win_cam_end_frame_cb(NveCameraWinCore* core);
void nve_win_cam_notify_session_closed(NveCameraWinCore* core, uint32_t session_id);
uint64_t nve_win_cam_next_frame_seq(NveCameraWinCore* core);
uint64_t nve_win_cam_next_photo_seq(NveCameraWinCore* core);
void nve_win_cam_cancel_record(NveCameraWinCore* core, uint64_t request_id);
bool nve_win_cam_cancel_is_recorded(NveCameraWinCore* core, uint64_t request_id);

void nve_win_cam_session_acquire(NveWinCameraSession* session);
void nve_win_cam_session_release(NveWinCameraSession* session);
NveWinCameraSession* nve_win_cam_session_lookup_for_surface(
    NveCameraWinCore* core, NveSurfaceToken surface, uint32_t session_id);
NveWinCameraSession* nve_win_cam_session_lookup_by_device(
    NveCameraWinCore* core, const wchar_t* device_id_w);
uint32_t nve_win_cam_session_register(
    NveCameraWinCore* core, NveWinCameraSession* session);
NveWinCameraSession* nve_win_cam_session_remove_for_surface(
    NveCameraWinCore* core, NveSurfaceToken surface, uint32_t session_id);
IMFMediaSource* nve_win_cam_session_get_source(NveWinCameraSession* session);
IMFCaptureEngine* nve_win_cam_session_get_engine(NveWinCameraSession* session);
IMFCapturePreviewSink* nve_win_cam_session_get_preview_sink(NveWinCameraSession* session);

/* Discovery & permission ops (`nve_camera_win_discovery.c`). */
uint32_t nve_win_cam_mf_subtype_to_fourcc(const GUID* sub);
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

/* Session & preview ops (`nve_camera_win_session.c`, `nve_camera_win_format.c`). */
int32_t nve_win_cam_apply_preview_format(
    NveWinCameraSession* session,
    const NveHybridCameraSessionConfigDecodeView* cfg,
    bool stop_preview_first);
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

/* D3D11 shared-texture ring (`nve_camera_win_d3d11.c`) & frame emission (`nve_camera_win_frame.c`). */
bool nve_win_cam_d3d_ring_init(NveWinD3d11Ring* ring, uint32_t w, uint32_t h);
bool nve_win_cam_d3d_ring_resize(NveWinD3d11Ring* ring, uint32_t w, uint32_t h);
void nve_win_cam_d3d_ring_destroy(NveWinD3d11Ring* ring);
void nve_win_cam_d3d_ring_set_preview_hwnd(NveWinD3d11Ring* ring, HWND hwnd);
void nve_win_d3d_gen_acquire(NveWinD3dRingGen* gen);
void nve_win_d3d_gen_release(NveWinD3dRingGen* gen);
bool nve_win_d3d_copy_tex_to_buf(
    ID3D11Device* dev, ID3D11DeviceContext* ctx, ID3D11Texture2D* tex,
    uint32_t w, uint32_t h, uint8_t** out_buf, uint32_t* out_stride);
bool nve_win_d3d_ring_ensure_gen_locked(NveWinD3d11Ring* ring, uint32_t w, uint32_t h);
bool nve_win_d3d_ring_ensure_vp_locked(
    NveWinD3d11Ring* ring, uint32_t in_w, uint32_t in_h, DXGI_FORMAT in_fmt);
void nve_win_d3d_present_to_hwnd_locked(
    NveWinD3d11Ring* ring, ID3D11Texture2D* src_tex, uint32_t w, uint32_t h);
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

/* Still photo capture & disk volume helper (`nve_camera_win_capture.c`). */
int32_t nve_win_cam_take_photo_impl(
    NveCameraWinCore* core, NveSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* opts_ptr, size_t opts_len, NveAsyncBytesDone on_done, void* done_ctx);
int32_t nve_win_cam_take_snapshot_impl(
    NveCameraWinCore* core, NveSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* opts_ptr, size_t opts_len, NveAsyncBytesDone on_done, void* done_ctx);
bool nve_win_cam_volume_available_bytes_w(const wchar_t* path_w, uint64_t* out_bytes);

/* Video & audio recording (`nve_camera_win_recorder.c`). */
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

#endif /* _WIN32 */

#endif /* NVE_CAMERA_WIN_INTERNAL_H */
