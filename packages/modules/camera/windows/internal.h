/* Private internal declarations shared across NvCameraWinCore C11 translation units. */
#ifndef NV_CAMERA_WIN_INTERNAL_H
#define NV_CAMERA_WIN_INTERNAL_H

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
#include <d3d10_1.h>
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

#include "nv/camera/windows/core.h"

#include <nv/camera/CameraHybridWire.generated.h>

#ifdef __has_include
#if __has_include(<nv/camera/nv_camera_policy.generated.h>)
#include <nv/camera/nv_camera_policy.generated.h>
#else
#include "../cxx/include/nv/camera/nv_camera_policy.generated.h"
#endif
#else
#include <nv/camera/nv_camera_policy.generated.h>
#endif

/* Keep internal non-static helper symbols distinct in Cargo builds. */
#ifdef NV_CAMERA_WIN_RUST_BUILD
#define nv_win_cam_utf8_to_wide nv_win_cam_rs_utf8_to_wide
#define nv_win_cam_wide_to_utf8 nv_win_cam_rs_wide_to_utf8
#define nv_win_cam_wcs_copy nv_win_cam_rs_wcs_copy
#define nv_win_cam_wcs_append nv_win_cam_rs_wcs_append
#define nv_win_cam_thread_com_enter nv_win_cam_rs_thread_com_enter
#define nv_win_cam_thread_com_leave nv_win_cam_rs_thread_com_leave
#define nv_win_cam_core_ensure_mf nv_win_cam_rs_core_ensure_mf
#define nv_win_cam_core_acquire nv_win_cam_rs_core_acquire
#define nv_win_cam_core_release nv_win_cam_rs_core_release
#define nv_win_cam_begin_sink_cb nv_win_cam_rs_begin_sink_cb
#define nv_win_cam_end_sink_cb nv_win_cam_rs_end_sink_cb
#define nv_win_cam_begin_frame_cb nv_win_cam_rs_begin_frame_cb
#define nv_win_cam_end_frame_cb nv_win_cam_rs_end_frame_cb
#define nv_win_cam_notify_session_closed nv_win_cam_rs_notify_session_closed
#define nv_win_cam_notify_barcode_config nv_win_cam_rs_notify_barcode_config
#define nv_win_cam_next_frame_seq nv_win_cam_rs_next_frame_seq
#define nv_win_cam_next_photo_seq nv_win_cam_rs_next_photo_seq
#define nv_win_cam_cancel_record nv_win_cam_rs_cancel_record
#define nv_win_cam_cancel_is_recorded nv_win_cam_rs_cancel_is_recorded
#define nv_win_cam_session_acquire nv_win_cam_rs_session_acquire
#define nv_win_cam_session_release nv_win_cam_rs_session_release
#define nv_win_cam_session_lookup_for_surface nv_win_cam_rs_session_lookup_for_surface
#define nv_win_cam_session_lookup_by_device nv_win_cam_rs_session_lookup_by_device
#define nv_win_cam_session_register nv_win_cam_rs_session_register
#define nv_win_cam_session_remove_for_surface nv_win_cam_rs_session_remove_for_surface
#define nv_win_cam_session_get_source nv_win_cam_rs_session_get_source
#define nv_win_cam_session_get_engine nv_win_cam_rs_session_get_engine
#define nv_win_cam_session_get_preview_sink nv_win_cam_rs_session_get_preview_sink
#define nv_win_cam_capabilities_impl nv_win_cam_rs_capabilities_impl
#define nv_win_cam_check_permission_impl nv_win_cam_rs_check_permission_impl
#define nv_win_cam_request_permission_impl nv_win_cam_rs_request_permission_impl
#define nv_win_cam_list_devices_impl nv_win_cam_rs_list_devices_impl
#define nv_win_cam_list_formats_impl nv_win_cam_rs_list_formats_impl
#define nv_win_cam_activate_for_config nv_win_cam_rs_activate_for_config
#define nv_win_cam_probe_device_controls nv_win_cam_rs_probe_device_controls
#define nv_win_cam_mf_subtype_to_fourcc nv_win_cam_rs_mf_subtype_to_fourcc
#define nv_win_cam_open_session_impl nv_win_cam_rs_open_session_impl
#define nv_win_cam_configure_session_impl nv_win_cam_rs_configure_session_impl
#define nv_win_cam_set_active_impl nv_win_cam_rs_set_active_impl
#define nv_win_cam_close_session_impl nv_win_cam_rs_close_session_impl
#define nv_win_cam_session_close_sync nv_win_cam_rs_session_close_sync
#define nv_win_cam_session_attach_preview nv_win_cam_rs_session_attach_preview
#define nv_win_cam_session_detach_preview nv_win_cam_rs_session_detach_preview
#define nv_win_cam_session_update_preview nv_win_cam_rs_session_update_preview
#define nv_win_cam_apply_preview_format nv_win_cam_rs_apply_preview_format
#define nv_win_cam_d3d_ring_init nv_win_cam_rs_d3d_ring_init
#define nv_win_cam_d3d_ring_destroy nv_win_cam_rs_d3d_ring_destroy
#define NV_IID_IKsControl nv_win_rs_iid_iks_control
#define NV_KSPROPERTYSETID_EXTENDED_CAMERA_CONTROL nv_win_rs_kspropset_ext_cam
#define NV_IID_IDXGIResource1 nv_win_rs_iid_idxgi_resource1
#define NV_IID_IDXGIDevice nv_win_rs_iid_idxgi_device
#define NV_IID_IDXGIFactory2 nv_win_rs_iid_idxgi_factory2
#define NV_IID_ID3D11Texture2D nv_win_rs_iid_id3d11_texture2d
#define NV_IID_ID3D10Multithread nv_win_rs_iid_id3d10_multithread
#define NV_IID_ID3D11VideoDevice nv_win_rs_iid_id3d11_video_device
#define NV_IID_ID3D11VideoContext nv_win_rs_iid_id3d11_video_context
#define NV_IID_ID3D11VideoContext1 nv_win_rs_iid_id3d11_video_context1
#define NV_IID_ID3D11Device5 nv_win_rs_iid_id3d11_device5
#define NV_IID_ID3D11Fence nv_win_rs_iid_id3d11_fence
#define NV_IID_ID3D11DeviceContext4 nv_win_rs_iid_id3d11_device_context4
#define nv_win_cam_d3d_ring_resize nv_win_cam_rs_d3d_ring_resize
#define nv_win_cam_d3d_ring_set_preview_hwnd nv_win_cam_rs_d3d_ring_set_preview_hwnd
#define nv_win_cam_cb_other_inflight nv_win_cam_rs_cb_other_inflight
#define nv_win_d3d_gen_acquire nv_win_rs_d3d_gen_acquire
#define nv_win_d3d_gen_release nv_win_rs_d3d_gen_release
#define nv_win_d3d_copy_tex_into_buf nv_win_rs_d3d_copy_tex_into_buf
#define nv_win_d3d_ring_ensure_gen_locked nv_win_rs_d3d_ring_ensure_gen_locked
#define nv_win_d3d_ring_ensure_vp_locked nv_win_rs_d3d_ring_ensure_vp_locked
#define nv_win_d3d_present_to_hwnd_locked nv_win_rs_d3d_present_to_hwnd_locked
#define nv_win_cam_session_emit_sample nv_win_cam_rs_session_emit_sample
#define nv_win_cam_session_copy_latest_bgra nv_win_cam_rs_session_copy_latest_bgra
#define nv_win_cam_set_zoom_impl nv_win_cam_rs_set_zoom_impl
#define nv_win_cam_ramp_zoom_impl nv_win_cam_rs_ramp_zoom_impl
#define nv_win_cam_cancel_zoom_ramp_impl nv_win_cam_rs_cancel_zoom_ramp_impl
#define nv_win_cam_set_torch_impl nv_win_cam_rs_set_torch_impl
#define nv_win_cam_focus_point_impl nv_win_cam_rs_focus_point_impl
#define nv_win_cam_set_exposure_bias_impl nv_win_cam_rs_set_exposure_bias_impl
#define nv_win_cam_set_manual_exposure_impl nv_win_cam_rs_set_manual_exposure_impl
#define nv_win_cam_set_white_balance_impl nv_win_cam_rs_set_white_balance_impl
#define nv_win_cam_set_3a_lock_impl nv_win_cam_rs_set_3a_lock_impl
#define nv_win_cam_stop_zoom_ramp_sync nv_win_cam_rs_stop_zoom_ramp_sync
#define nv_win_cam_take_photo_impl nv_win_cam_rs_take_photo_impl
#define nv_win_cam_take_snapshot_impl nv_win_cam_rs_take_snapshot_impl
#define nv_win_cam_start_recording_impl nv_win_cam_rs_start_recording_impl
#define nv_win_cam_pause_recording_impl nv_win_cam_rs_pause_recording_impl
#define nv_win_cam_resume_recording_impl nv_win_cam_rs_resume_recording_impl
#define nv_win_cam_stop_recording_impl nv_win_cam_rs_stop_recording_impl
#define nv_win_cam_recorder_on_video_sample nv_win_cam_rs_recorder_on_video_sample
#define nv_win_cam_recorder_cancel_sync nv_win_cam_rs_recorder_cancel_sync
#define nv_win_cam_volume_available_bytes_w nv_win_cam_rs_volume_available_bytes_w
#endif

#ifdef _WIN32

/* Explicit GUIDs defined once in `d3d11.c` (verified against Windows SDK / MinGW)
 * so linking works identically across MSVC and MinGW without `dxguid`/`ksguid` or unused-const
 * warnings. */
extern const GUID NV_IID_IKsControl;
extern const GUID NV_KSPROPERTYSETID_EXTENDED_CAMERA_CONTROL;
extern const GUID NV_IID_IDXGIResource1;
extern const GUID NV_IID_IDXGIDevice;
extern const GUID NV_IID_IDXGIFactory2;
extern const GUID NV_IID_ID3D11Texture2D;
extern const GUID NV_IID_ID3D10Multithread;
extern const GUID NV_IID_ID3D11VideoDevice;
extern const GUID NV_IID_ID3D11VideoContext;
extern const GUID NV_IID_ID3D11VideoContext1;
extern const GUID NV_IID_ID3D11Device5;
extern const GUID NV_IID_ID3D11Fence;
extern const GUID NV_IID_ID3D11DeviceContext4;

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

typedef struct NvKsCameraExtHeader {
  ULONG Version;
  ULONG PinId;
  ULONG Size;
  ULONG Result;
  ULONGLONG Flags;
  ULONGLONG Capability;
} NvKsCameraExtHeader;

typedef union NvKsCameraExtValueUnion {
  double dbl;
  ULONGLONG ull;
  ULONG ul;
  ULONGLONG ratio;
  LONG l;
  LONGLONG ll;
} NvKsCameraExtValueUnion;

typedef struct NvKsCameraExtValue {
  NvKsCameraExtValueUnion Value;
} NvKsCameraExtValue;

typedef struct NvKsCameraExtVideoProcSetting {
  ULONG Mode;
  LONG Min;
  LONG Max;
  LONG Step;
  NvKsCameraExtValue VideoProc;
  ULONGLONG Reserved;
} NvKsCameraExtVideoProcSetting;

typedef struct NvKsCameraExtEvComp {
  ULONG Mode;
  LONG Min;
  LONG Max;
  LONG Value;
  ULONGLONG Reserved;
} NvKsCameraExtEvComp;

typedef struct NvKsCameraExtRoiHeader {
  ULONG Size;
  ULONG ControlCount;
  ULONGLONG Reserved;
} NvKsCameraExtRoiHeader;

typedef struct NvKsCameraExtRoiControl {
  ULONG ControlId;
  ULONG ROICount;
  ULONG Result;
  ULONG Reserved;
} NvKsCameraExtRoiControl;

typedef struct NvKsCameraExtRoiInfo {
  RECT Region;
  ULONGLONG Flags;
  LONG Weight;
  LONG RegionOfInterestType;
} NvKsCameraExtRoiInfo;

typedef struct NvKsCameraExtRoiFocus {
  NvKsCameraExtRoiInfo ROIInfo;
  ULONGLONG Reserved;
} NvKsCameraExtRoiFocus;
#else
typedef KSCAMERA_EXTENDEDPROP_HEADER NvKsCameraExtHeader;
typedef KSCAMERA_EXTENDEDPROP_VALUE NvKsCameraExtValue;
typedef KSCAMERA_EXTENDEDPROP_VIDEOPROCSETTING NvKsCameraExtVideoProcSetting;
typedef KSCAMERA_EXTENDEDPROP_EVCOMPENSATION NvKsCameraExtEvComp;
typedef KSCAMERA_EXTENDEDPROP_ROI_ISPCONTROLHEADER NvKsCameraExtRoiHeader;
typedef KSCAMERA_EXTENDEDPROP_ROI_ISPCONTROL NvKsCameraExtRoiControl;
typedef KSCAMERA_EXTENDEDPROP_ROI_INFO NvKsCameraExtRoiInfo;
typedef KSCAMERA_EXTENDEDPROP_ROI_FOCUS NvKsCameraExtRoiFocus;
#endif

#if defined(__ID3D11Device5_INTERFACE_DEFINED__) && \
    defined(__ID3D11Fence_INTERFACE_DEFINED__) && \
    defined(__ID3D11DeviceContext4_INTERFACE_DEFINED__)
#define NV_WIN_CAM_HAS_D3D11_FENCE 1
#else
#define NV_WIN_CAM_HAS_D3D11_FENCE 0
#endif

enum {
  NV_WIN_CAM_MAX_SESSIONS = 16u,
  NV_WIN_CAM_RING_SLOTS = 3u,
  NV_WIN_CAM_MAX_CANCEL_TOMBSTONES = 256u,
  NV_WIN_CAM_MAX_INFLIGHT_TIDS = 32u,
  NV_WIN_CAM_CB_KIND_SINK = 1u,
  NV_WIN_CAM_CB_KIND_FRAME = 2u,
  NV_WIN_CAM_CB_KIND_CLOSED = 3u,
  NV_WIN_CAM_CB_KIND_BARCODE = 4u,
};

#define NV_COM_SAFE_RELEASE(p)                                \
  do {                                                         \
    if ((p) != NULL) {                                         \
      IUnknown_Release((IUnknown*)(p));                        \
      (p) = NULL;                                              \
    }                                                          \
  } while (0)

typedef struct NvWinCameraSession NvWinCameraSession;
typedef struct NvWinRecorder NvWinRecorder;
typedef struct NvWinD3dRingGen NvWinD3dRingGen;

typedef struct NvWinFrameLeaseBox {
  volatile LONG ref_count, map_state;
  NvWinD3dRingGen* gen;
  uint32_t slot_index, cpu_stride, cpu_height;
  uint8_t* cpu_buf;
  size_t cpu_buf_cap;
} NvWinFrameLeaseBox;

typedef struct NvWinD3d11Slot {
  ID3D11Texture2D* texture;
  ID3D11VideoProcessorOutputView* vp_out_view;
  HANDLE shared_handle;
  volatile LONG in_use;
  uint32_t width, height;
  NvWinFrameLeaseBox lease;
} NvWinD3d11Slot;

/* Atomic-refcounted D3D11 ring generation: every emitted `NvVideoFrame` lease retains a ref on
 * its `NvWinD3dRingGen` so NT shared texture/fence handles and D3D11 resources stay valid across
 * resolution changes and session teardown until all consumer leases drop. */
struct NvWinD3dRingGen {
  volatile LONG ref_count;
  uint64_t gen_id;
  CRITICAL_SECTION gpu_lock;
  ID3D11Device* device;
  ID3D11DeviceContext* context;
  ID3D11Texture2D* staging_tex;
#if NV_WIN_CAM_HAS_D3D11_FENCE
  ID3D11DeviceContext4* context4;
  ID3D11Fence* fence;
  HANDLE fence_shared_handle;
#endif
  NvWinD3d11Slot slots[NV_WIN_CAM_RING_SLOTS];
  uint32_t width, height;
};

typedef struct NvWinD3d11Ring {
  CRITICAL_SECTION lock;
  bool lock_init, has_latest, active;
  ID3D11Device* device;
  ID3D11DeviceContext* context;
#if NV_WIN_CAM_HAS_D3D11_FENCE
  ID3D11DeviceContext4* context4;
#endif
  ID3D11VideoDevice* video_device;
  ID3D11VideoContext* video_context;
  ID3D11VideoProcessorEnumerator* vp_enum;
  ID3D11VideoProcessor* vp;
  UINT dxgi_reset_token;
  IMFDXGIDeviceManager* dxgi_mgr;
  NvWinD3dRingGen* gen;
  uint64_t next_gen_id, vp_gen_id;
  DXGI_FORMAT input_format;
  uint32_t input_width, input_height, next_slot, latest_slot, swap_w, swap_h;
  HWND swap_hwnd;
  IDXGISwapChain1* swap_chain;
  uint8_t* flip_scratch;
  size_t flip_scratch_cap;
} NvWinD3d11Ring;

typedef struct NvWinDeviceRanges {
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
} NvWinDeviceRanges;

typedef struct NvWinZoomRamp {
  SRWLOCK op_lock;
  HANDLE thread;
  HANDLE cancel_event;
  float target_zoom;
  float rate;
  volatile LONG running;
} NvWinZoomRamp;

struct NvWinCameraSession {
  volatile LONG ref_count;
  volatile LONG closed;
  NvCameraWinCore* core;
  uint32_t session_id;
  NvSurfaceToken surface;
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
  NvWinDeviceRanges ranges;

  IMFMediaSource* video_source;
  IMFCaptureEngine* engine;
  IMFCapturePreviewSink* preview_sink;
  DWORD preview_stream_idx;
  IMFCaptureEngineOnEventCallback* event_cb;
  IMFCaptureEngineOnSampleCallback* sample_cb;
  HANDLE init_event;
  HANDLE stop_event;
  HRESULT init_hr;

  NvWinD3d11Ring ring;
  NvWinZoomRamp zoom_ramp;
  NvWinRecorder* recorder;

  HWND preview_hwnd;
  uint8_t preview_resize_mode;
  uint8_t preview_mirror_mode;
  uint8_t preview_orientation_lock;
};

typedef struct NvWinCbThreadSlot {
  DWORD tid;
  uint8_t kind;
} NvWinCbThreadSlot;

struct NvCameraWinCore {
  volatile LONG ref_count;
  volatile LONG destroyed;
  NvModCameraHostOps ops;
  SRWLOCK lock;
  SRWLOCK cb_lock;
  CONDITION_VARIABLE cb_cv;
  uint32_t inflight_sink_cb;
  uint32_t inflight_frame_cb;
  uint32_t inflight_closed_cb;
  uint32_t inflight_barcode_cb;
  NvWinCbThreadSlot inflight_tids[NV_WIN_CAM_MAX_INFLIGHT_TIDS];
  NvDirectEventSink sink;
  NvCameraWinFrameFn frame_cb;
  void* frame_ctx;
  NvCameraWinSessionClosedFn session_closed_cb;
  void* session_closed_ctx;
  NvCameraWinBarcodeConfigFn barcode_config_cb;
  void* barcode_config_ctx;
  volatile LONGLONG frame_seq;
  volatile LONGLONG photo_seq;
  uint32_t next_session_id;
  NvWinCameraSession* sessions[NV_WIN_CAM_MAX_SESSIONS];
  uint64_t cancel_ring[NV_WIN_CAM_MAX_CANCEL_TOMBSTONES];
  uint32_t cancel_head;
  uint32_t cancel_count;
  bool mf_started;
};

/* Shared Win32 UTF-8/UTF-16, bounded wide-string, and COM/MF lifetime helpers. */
bool nv_win_cam_utf8_to_wide(
    const char* utf8, size_t utf8_len, wchar_t* out_w, size_t out_cap);
size_t nv_win_cam_wide_to_utf8(
    const wchar_t* wide, char* out_utf8, size_t out_cap);
void nv_win_cam_wcs_copy(wchar_t* dst, size_t dst_cap, const wchar_t* src);
void nv_win_cam_wcs_append(wchar_t* dst, size_t dst_cap, const wchar_t* suffix);
bool nv_win_cam_thread_com_enter(bool* out_com_inited);
void nv_win_cam_thread_com_leave(bool com_inited);
bool nv_win_cam_core_ensure_mf(NvCameraWinCore* core);
void nv_win_cam_core_acquire(NvCameraWinCore* core);
void nv_win_cam_core_release(NvCameraWinCore* core);

/* Core callback-draining & session table helpers (`core_state.c`). */
uint32_t nv_win_cam_cb_other_inflight(NvCameraWinCore* core, uint8_t kind);
bool nv_win_cam_begin_sink_cb(NvCameraWinCore* core, NvDirectEventSink* out_sink);
void nv_win_cam_end_sink_cb(NvCameraWinCore* core);
bool nv_win_cam_begin_frame_cb(
    NvCameraWinCore* core, NvCameraWinFrameFn* out_cb, void** out_ctx);
void nv_win_cam_end_frame_cb(NvCameraWinCore* core);
void nv_win_cam_notify_session_closed(NvCameraWinCore* core, uint32_t session_id);
void nv_win_cam_notify_barcode_config(
    NvCameraWinCore* core,
    uint32_t session_id,
    NvSurfaceToken surface,
    const NvHybridBarcodeScanConfigDecodeView* scan);
uint64_t nv_win_cam_next_frame_seq(NvCameraWinCore* core);
uint64_t nv_win_cam_next_photo_seq(NvCameraWinCore* core);
void nv_win_cam_cancel_record(NvCameraWinCore* core, uint64_t request_id);
bool nv_win_cam_cancel_is_recorded(NvCameraWinCore* core, uint64_t request_id);

void nv_win_cam_session_acquire(NvWinCameraSession* session);
void nv_win_cam_session_release(NvWinCameraSession* session);
NvWinCameraSession* nv_win_cam_session_lookup_for_surface(
    NvCameraWinCore* core, NvSurfaceToken surface, uint32_t session_id);
NvWinCameraSession* nv_win_cam_session_lookup_by_device(
    NvCameraWinCore* core, const wchar_t* device_id_w);
uint32_t nv_win_cam_session_register(
    NvCameraWinCore* core, NvWinCameraSession* session);
NvWinCameraSession* nv_win_cam_session_remove_for_surface(
    NvCameraWinCore* core, NvSurfaceToken surface, uint32_t session_id);
IMFMediaSource* nv_win_cam_session_get_source(NvWinCameraSession* session);
IMFCaptureEngine* nv_win_cam_session_get_engine(NvWinCameraSession* session);
IMFCapturePreviewSink* nv_win_cam_session_get_preview_sink(NvWinCameraSession* session);

/* Discovery & permission ops (`discovery.c`). */
uint32_t nv_win_cam_mf_subtype_to_fourcc(const GUID* sub);
int32_t nv_win_cam_capabilities_impl(
    void* host_ctx, NvSurfaceToken surface, NvHybridCameraCapabilities* out_ok);
int32_t nv_win_cam_check_permission_impl(
    void* host_ctx, NvSurfaceToken surface, uint8_t include_audio,
    NvHybridCameraPermissionState* out_ok);
int32_t nv_win_cam_request_permission_impl(
    void* host_ctx, NvSurfaceToken surface, uint64_t request_id, uint8_t include_audio,
    NvAsyncBytesDone on_done, void* done_ctx);
int32_t nv_win_cam_list_devices_impl(
    void* host_ctx, NvSurfaceToken surface, NvBytesSink on_ok, void* ok_ctx);
int32_t nv_win_cam_list_formats_impl(
    void* host_ctx, NvSurfaceToken surface, const uint8_t* device_id_ptr, size_t device_id_len,
    NvBytesSink on_ok, void* ok_ctx);
IMFActivate* nv_win_cam_activate_for_config(
    const NvHybridCameraSessionConfigDecodeView* cfg,
    wchar_t* out_symlink,
    size_t out_symlink_cap,
    bool* out_is_front);
void nv_win_cam_probe_device_controls(
    IMFMediaSource* source, NvWinDeviceRanges* out_ranges);

/* Session & preview ops (`session.c`, `format.c`). */
int32_t nv_win_cam_apply_preview_format(
    NvWinCameraSession* session,
    const NvHybridCameraSessionConfigDecodeView* cfg,
    bool stop_preview_first);
int32_t nv_win_cam_open_session_impl(
    NvCameraWinCore* core, NvSurfaceToken surface, uint64_t request_id,
    const uint8_t* config_ptr, size_t config_len, NvAsyncBytesDone on_done, void* done_ctx);
int32_t nv_win_cam_configure_session_impl(
    NvCameraWinCore* core, NvSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* config_ptr, size_t config_len, NvAsyncBytesDone on_done, void* done_ctx);
int32_t nv_win_cam_set_active_impl(
    NvCameraWinCore* core, NvSurfaceToken surface, uint32_t session_id, uint8_t active);
int32_t nv_win_cam_close_session_impl(
    NvCameraWinCore* core, NvSurfaceToken surface, uint32_t session_id);
void nv_win_cam_session_close_sync(NvWinCameraSession* session);
int32_t nv_win_cam_session_attach_preview(
    NvWinCameraSession* session, HWND hwnd, uint8_t resize_mode,
    uint8_t mirror_mode, uint8_t orientation_lock);
void nv_win_cam_session_detach_preview(NvWinCameraSession* session, HWND hwnd);
void nv_win_cam_session_update_preview(
    NvWinCameraSession* session, HWND hwnd, uint8_t resize_mode,
    uint8_t mirror_mode, uint8_t orientation_lock);

/* D3D11 shared-texture ring (`d3d11.c`) & frame emission (`frame.c`). */
bool nv_win_cam_d3d_ring_init(NvWinD3d11Ring* ring, uint32_t w, uint32_t h);
bool nv_win_cam_d3d_ring_resize(NvWinD3d11Ring* ring, uint32_t w, uint32_t h);
void nv_win_cam_d3d_ring_destroy(NvWinD3d11Ring* ring);
void nv_win_cam_d3d_ring_set_preview_hwnd(NvWinD3d11Ring* ring, HWND hwnd);
void nv_win_d3d_gen_acquire(NvWinD3dRingGen* gen);
void nv_win_d3d_gen_release(NvWinD3dRingGen* gen);
bool nv_win_d3d_copy_tex_into_buf(
    NvWinD3dRingGen* gen, ID3D11Texture2D* tex, uint32_t w, uint32_t h,
    uint8_t** io_buf, size_t* io_cap, uint32_t* out_stride);
bool nv_win_d3d_ring_ensure_gen_locked(NvWinD3d11Ring* ring, uint32_t w, uint32_t h);
bool nv_win_d3d_ring_ensure_vp_locked(
    NvWinD3d11Ring* ring, uint32_t in_w, uint32_t in_h, DXGI_FORMAT in_fmt);
void nv_win_d3d_present_to_hwnd_locked(
    NvWinD3d11Ring* ring, ID3D11Texture2D* src_tex, uint32_t w, uint32_t h);
void nv_win_cam_session_emit_sample(NvWinCameraSession* session, IMFSample* sample);
bool nv_win_cam_session_copy_latest_bgra(
    NvWinCameraSession* session, uint8_t** out_pixels, uint32_t* out_w, uint32_t* out_h);

/* Controls (`controls.c`). */
int32_t nv_win_cam_set_zoom_impl(
    NvCameraWinCore* core, NvSurfaceToken surface, uint32_t session_id, float zoom);
int32_t nv_win_cam_ramp_zoom_impl(
    NvCameraWinCore* core, NvSurfaceToken surface, uint32_t session_id, float zoom, float rate);
int32_t nv_win_cam_cancel_zoom_ramp_impl(
    NvCameraWinCore* core, NvSurfaceToken surface, uint32_t session_id);
int32_t nv_win_cam_set_torch_impl(
    NvCameraWinCore* core, NvSurfaceToken surface, uint32_t session_id,
    NvHybridCameraTorchMode mode);
int32_t nv_win_cam_focus_point_impl(
    NvCameraWinCore* core, NvSurfaceToken surface, uint32_t session_id, float x, float y);
int32_t nv_win_cam_set_exposure_bias_impl(
    NvCameraWinCore* core, NvSurfaceToken surface, uint32_t session_id, float ev);
int32_t nv_win_cam_set_manual_exposure_impl(
    NvCameraWinCore* core, NvSurfaceToken surface, uint32_t session_id,
    float iso, uint64_t duration_ns);
int32_t nv_win_cam_set_white_balance_impl(
    NvCameraWinCore* core, NvSurfaceToken surface, uint32_t session_id,
    NvHybridCameraWhiteBalanceMode mode, float temperature_k, float tint);
int32_t nv_win_cam_set_3a_lock_impl(
    NvCameraWinCore* core, NvSurfaceToken surface, uint32_t session_id,
    uint8_t lock_af, uint8_t lock_ae, uint8_t lock_awb);
void nv_win_cam_stop_zoom_ramp_sync(NvWinCameraSession* session);

/* Still photo capture & disk volume helper (`capture.c`). */
int32_t nv_win_cam_take_photo_impl(
    NvCameraWinCore* core, NvSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* opts_ptr, size_t opts_len, NvAsyncBytesDone on_done, void* done_ctx);
int32_t nv_win_cam_take_snapshot_impl(
    NvCameraWinCore* core, NvSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* opts_ptr, size_t opts_len, NvAsyncBytesDone on_done, void* done_ctx);
bool nv_win_cam_volume_available_bytes_w(const wchar_t* path_w, uint64_t* out_bytes);

/* Video & audio recording (`recorder.c`). */
int32_t nv_win_cam_start_recording_impl(
    NvCameraWinCore* core, NvSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* opts_ptr, size_t opts_len, NvAsyncBytesDone on_done, void* done_ctx);
int32_t nv_win_cam_pause_recording_impl(
    NvCameraWinCore* core, NvSurfaceToken surface, uint32_t session_id);
int32_t nv_win_cam_resume_recording_impl(
    NvCameraWinCore* core, NvSurfaceToken surface, uint32_t session_id);
int32_t nv_win_cam_stop_recording_impl(
    NvCameraWinCore* core, NvSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    NvAsyncBytesDone on_done, void* done_ctx);
void nv_win_cam_recorder_on_video_sample(
    NvWinCameraSession* session, IMFSample* sample);
void nv_win_cam_recorder_cancel_sync(NvWinCameraSession* session);

#endif /* _WIN32 */

#endif /* NV_CAMERA_WIN_INTERNAL_H */
