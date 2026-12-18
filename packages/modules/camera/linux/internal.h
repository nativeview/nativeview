/* Private internal declarations shared across Linux C11 camera core translation units. */
#ifndef NV_CAMERA_LINUX_INTERNAL_H
#define NV_CAMERA_LINUX_INTERNAL_H

#include "nv/camera/linux/core.h"
#include "nv/camera/linux/logic.h"

#include <nv/camera/CameraHybridWire.generated.h>
#include <nv/camera/nv_camera_policy.generated.h>

#include <pthread.h>
#include <stdatomic.h>

#ifdef NV_CAMERA_LINUX_RUST_BUILD
/* Keep every cross-TU internal helper symbol distinct in Cargo builds. */
#define nv_cam_linux_portal_is_sandboxed nv_cam_linux_rs_portal_is_sandboxed
#define nv_cam_linux_portal_check_permission nv_cam_linux_rs_portal_check_permission
#define nv_cam_linux_portal_request_permission_async nv_cam_linux_rs_portal_request_permission_async
#define nv_cam_linux_portal_open_pipewire_fd nv_cam_linux_rs_portal_open_pipewire_fd
#define nv_cam_linux_portal_gate_destroy nv_cam_linux_rs_portal_gate_destroy
#define nv_cam_linux_pw_backend nv_cam_linux_rs_pw_backend
#define nv_cam_linux_pw_init_once nv_cam_linux_rs_pw_init_once
#define nv_cam_linux_pw_connect_core nv_cam_linux_rs_pw_connect_core
#define nv_cam_linux_pw_is_available nv_cam_linux_rs_pw_is_available
#define nv_cam_linux_pw_list_devices nv_cam_linux_rs_pw_list_devices
#define nv_cam_linux_pw_list_formats nv_cam_linux_rs_pw_list_formats
#define nv_cam_linux_pw_spa_format_to_portable nv_cam_linux_rs_pw_spa_format_to_portable
#define nv_cam_linux_pw_build_format_pod nv_cam_linux_rs_pw_build_format_pod
#define nv_cam_linux_v4l2_backend nv_cam_linux_rs_v4l2_backend
#define nv_cam_linux_v4l2_xioctl nv_cam_linux_rs_v4l2_xioctl
#define nv_cam_linux_v4l2_set_zoom nv_cam_linux_rs_v4l2_set_zoom
#define nv_cam_linux_v4l2_set_torch nv_cam_linux_rs_v4l2_set_torch
#define nv_cam_linux_v4l2_focus_point nv_cam_linux_rs_v4l2_focus_point
#define nv_cam_linux_v4l2_set_exposure_bias nv_cam_linux_rs_v4l2_set_exposure_bias
#define nv_cam_linux_v4l2_set_manual_exposure nv_cam_linux_rs_v4l2_set_manual_exposure
#define nv_cam_linux_v4l2_set_white_balance nv_cam_linux_rs_v4l2_set_white_balance
#define nv_cam_linux_v4l2_set_3a_lock nv_cam_linux_rs_v4l2_set_3a_lock
#define nv_cam_linux_v4l2_probe_device_controls nv_cam_linux_rs_v4l2_probe_device_controls
#define nv_cam_linux_core_emit_frame nv_cam_linux_rs_core_emit_frame
#define nv_cam_linux_core_emit_error nv_cam_linux_rs_core_emit_error
#define nv_cam_linux_core_emit_session_state nv_cam_linux_rs_core_emit_session_state
#define nv_cam_linux_core_emit_interrupted nv_cam_linux_rs_core_emit_interrupted
#define nv_cam_linux_core_emit_recording_progress nv_cam_linux_rs_core_emit_recording_progress
#define nv_cam_linux_core_next_frame_seq nv_cam_linux_rs_core_next_frame_seq
#define nv_cam_linux_session_retain nv_cam_linux_rs_session_retain
#define nv_cam_linux_session_release nv_cam_linux_rs_session_release
#define nv_cam_linux_session_wants_snapshot nv_cam_linux_rs_session_wants_snapshot
#define nv_cam_linux_session_update_latest_video_frame \
  nv_cam_linux_rs_session_update_latest_video_frame
#define nv_cam_linux_session_update_latest_mjpeg nv_cam_linux_rs_session_update_latest_mjpeg
#define nv_cam_linux_session_clear_latest_locked nv_cam_linux_rs_session_clear_latest_locked
#define nv_cam_linux_session_take_photo nv_cam_linux_rs_session_take_photo
#define nv_cam_linux_session_take_snapshot nv_cam_linux_rs_session_take_snapshot
#define nv_cam_linux_recorder_start nv_cam_linux_rs_recorder_start
#define nv_cam_linux_recorder_retain nv_cam_linux_rs_recorder_retain
#define nv_cam_linux_recorder_release nv_cam_linux_rs_recorder_release
#define nv_cam_linux_recorder_append_frame nv_cam_linux_rs_recorder_append_frame
#define nv_cam_linux_recorder_append_planes nv_cam_linux_rs_recorder_append_planes
#define nv_cam_linux_recorder_pause nv_cam_linux_rs_recorder_pause
#define nv_cam_linux_recorder_resume nv_cam_linux_rs_recorder_resume
#define nv_cam_linux_recorder_stop nv_cam_linux_rs_recorder_stop
#define nv_cam_linux_recorder_cancel nv_cam_linux_rs_recorder_cancel
#define nv_cam_linux_cpu_frame_map_planes nv_cam_linux_rs_cpu_frame_map_planes
#define nv_cam_linux_leased_cpu_frame_init nv_cam_linux_rs_leased_cpu_frame_init
#define nv_cam_linux_frame_pool_create nv_cam_linux_rs_frame_pool_create
#define nv_cam_linux_frame_pool_release nv_cam_linux_rs_frame_pool_release
#define nv_cam_linux_frame_pool_acquire nv_cam_linux_rs_frame_pool_acquire
#define nv_cam_linux_frame_pool_commit nv_cam_linux_rs_frame_pool_commit
#define nv_cam_linux_frame_pool_abort nv_cam_linux_rs_frame_pool_abort
#define nv_cam_linux_monotonic_ns nv_cam_linux_rs_monotonic_ns
#define nv_cam_linux_cond_init_monotonic nv_cam_linux_rs_cond_init_monotonic
#define nv_cam_linux_cond_timedwait_ms nv_cam_linux_rs_cond_timedwait_ms
#define nv_cam_linux_encode_baseline_jpeg nv_cam_linux_rs_encode_baseline_jpeg
#define nv_cam_linux_encode_baseline_jpeg_planes nv_cam_linux_rs_encode_baseline_jpeg_planes
#define nv_cam_linux_core_find_session nv_cam_linux_rs_core_find_session
#define nv_cam_linux_core_cancel_is_recorded nv_cam_linux_rs_core_cancel_is_recorded
#define nv_cam_linux_session_stop_zoom_ramp nv_cam_linux_rs_session_stop_zoom_ramp
#define nv_cam_linux_op_set_zoom nv_cam_linux_rs_op_set_zoom
#define nv_cam_linux_op_ramp_zoom nv_cam_linux_rs_op_ramp_zoom
#define nv_cam_linux_op_cancel_zoom_ramp nv_cam_linux_rs_op_cancel_zoom_ramp
#define nv_cam_linux_op_set_torch nv_cam_linux_rs_op_set_torch
#define nv_cam_linux_op_focus_point nv_cam_linux_rs_op_focus_point
#define nv_cam_linux_op_set_exposure_bias nv_cam_linux_rs_op_set_exposure_bias
#define nv_cam_linux_op_set_manual_exposure nv_cam_linux_rs_op_set_manual_exposure
#define nv_cam_linux_op_set_white_balance nv_cam_linux_rs_op_set_white_balance
#define nv_cam_linux_op_set_3a_lock nv_cam_linux_rs_op_set_3a_lock
#define nv_cam_linux_op_take_photo nv_cam_linux_rs_op_take_photo
#define nv_cam_linux_op_take_snapshot nv_cam_linux_rs_op_take_snapshot
#define nv_cam_linux_op_start_recording nv_cam_linux_rs_op_start_recording
#define nv_cam_linux_op_pause_recording nv_cam_linux_rs_op_pause_recording
#define nv_cam_linux_op_resume_recording nv_cam_linux_rs_op_resume_recording
#define nv_cam_linux_op_stop_recording nv_cam_linux_rs_op_stop_recording
#define nv_cam_linux_select_active_backend nv_cam_linux_rs_select_active_backend
#define nv_cam_linux_select_device_and_format nv_cam_linux_rs_select_device_and_format
#define nv_cam_linux_op_capabilities nv_cam_linux_rs_op_capabilities
#define nv_cam_linux_op_check_permission nv_cam_linux_rs_op_check_permission
#define nv_cam_linux_op_request_permission nv_cam_linux_rs_op_request_permission
#define nv_cam_linux_op_list_devices nv_cam_linux_rs_op_list_devices
#define nv_cam_linux_op_list_formats nv_cam_linux_rs_op_list_formats
#define nv_cam_linux_core_notify_session_closed nv_cam_linux_rs_core_notify_session_closed
#define nv_cam_linux_core_notify_barcode_config nv_cam_linux_rs_core_notify_barcode_config
#define nv_cam_linux_session_begin_close nv_cam_linux_rs_session_begin_close
#define nv_cam_linux_op_on_surface_teardown nv_cam_linux_rs_op_on_surface_teardown
#define nv_cam_linux_op_open_session nv_cam_linux_rs_op_open_session
#define nv_cam_linux_op_configure_session nv_cam_linux_rs_op_configure_session
#define nv_cam_linux_op_set_active nv_cam_linux_rs_op_set_active
#define nv_cam_linux_op_close_session nv_cam_linux_rs_op_close_session
#ifndef nv_camera_linux_core_insert_headless_session
#define nv_camera_linux_core_insert_headless_session nv_camera_linux_rs_core_insert_headless_session
#endif
#endif

enum {
  NV_CAM_LINUX_MAX_DEVICES = 32u,
  NV_CAM_LINUX_MAX_FORMATS = 128u,
  NV_CAM_LINUX_MAX_SESSIONS = 16u,
  NV_CAM_LINUX_MAX_CANCEL_TOMBSTONES = 256u,
  NV_CAM_LINUX_MAX_INFLIGHT_TIDS = 32u,
  NV_CAM_LINUX_POOL_SLOTS = 4u,
  NV_CAM_LINUX_STR_CAP = 128u,
  NV_CAM_LINUX_PATH_CAP = 512u,
};

typedef struct NvCamLinuxDeviceInfo {
  char id[NV_CAM_LINUX_STR_CAP];
  char name[NV_CAM_LINUX_STR_CAP];
  char dev_path[NV_CAM_LINUX_STR_CAP];
  uint32_t pw_node_id;
  NvHybridCameraPosition position;
  NvHybridCameraLensKind lens_kind;
  bool has_flash;
  bool has_torch;
  bool is_multi_cam;
  float min_zoom;
  float max_zoom;
  float neutral_zoom;
  float min_exposure_bias;
  float max_exposure_bias;
  uint16_t sensor_orientation_deg;
  float min_iso;
  float max_iso;
  uint64_t min_exposure_duration_ns;
  uint64_t max_exposure_duration_ns;
  bool supports_manual_3a;
  bool supports_wb_gains;
  bool supports_raw;
} NvCamLinuxDeviceInfo;

typedef struct NvCamLinuxFormatList {
  NvCamLinuxFormatCandidate items[NV_CAM_LINUX_MAX_FORMATS];
  size_t count;
} NvCamLinuxFormatList;

typedef struct NvCamLinuxDeviceList {
  NvCamLinuxDeviceInfo items[NV_CAM_LINUX_MAX_DEVICES];
  size_t count;
} NvCamLinuxDeviceList;

/* Refcounted latest frame for on-demand still-photo/snapshot capture.
 * Non-MJPEG frames store a retained `NvVideoFrame` (0 copies, 0 allocs); `mjpeg_data` is used
 * only for compressed MJPEG V4L2 packets that have no `NvVideoFrame`. */
typedef struct NvCamLinuxLatestFrame {
  bool has_frame;
  NvVideoFrame frame;
  uint8_t* mjpeg_data;
  size_t mjpeg_len;
  size_t mjpeg_cap;
  uint32_t width;
  uint32_t height;
  uint32_t stride_bytes;
  uint8_t pixel_format;
  bool is_mjpeg;
  uint64_t timestamp_ns;
  uint64_t generation;
} NvCamLinuxLatestFrame;

typedef struct NvCamLinuxFramePool NvCamLinuxFramePool;
typedef struct NvCamLinuxPoolSlot NvCamLinuxPoolSlot;

typedef struct NvCamLinuxRecorder NvCamLinuxRecorder;
typedef struct NvCamLinuxSession NvCamLinuxSession;
typedef struct NvCamLinuxPortalGate NvCamLinuxPortalGate;

typedef struct NvCamLinuxBackendVtable {
  const char* name;
  bool (*is_available)(bool use_portal);
  int32_t (*list_devices)(bool use_portal, NvCamLinuxDeviceList* out_list);
  int32_t (*list_formats)(
      bool use_portal,
      const NvCamLinuxDeviceInfo* device,
      NvCamLinuxFormatList* out_list);
  int32_t (*open_stream)(
      NvCameraLinuxCore* core,
      NvCamLinuxSession* session,
      bool use_portal,
      const NvCamLinuxDeviceInfo* device,
      const NvCamLinuxFormatCandidate* format,
      float target_fps,
      bool start_active,
      void** out_handle);
  void (*retain_stream)(void* handle);
  void (*release_stream)(void* handle);
  int32_t (*set_active)(void* handle, bool active);
  void (*close_stream)(void* handle);
  int32_t (*set_zoom)(void* handle, float zoom);
  int32_t (*set_torch)(void* handle, NvHybridCameraTorchMode mode);
  int32_t (*focus_point)(void* handle, float x, float y);
  int32_t (*set_exposure_bias)(void* handle, float ev);
  int32_t (*set_manual_exposure)(void* handle, float iso, uint64_t duration_ns);
  int32_t (*set_white_balance)(
      void* handle,
      NvHybridCameraWhiteBalanceMode mode,
      float temperature_k,
      float tint);
  int32_t (*set_3a_lock)(void* handle, bool lock_af, bool lock_ae, bool lock_awb);
} NvCamLinuxBackendVtable;

struct NvCamLinuxSession {
  atomic_uint_fast32_t refs;
  NvCameraLinuxCore* core;
  uint32_t session_id;
  NvSurfaceToken surface;
  atomic_bool closed;
  atomic_bool recording_active;
  atomic_uint_fast32_t photo_waiters;
  bool headless;
  atomic_bool active;
  bool hdr_enabled;
  bool audio_enabled;
  uint32_t width;
  uint32_t height;
  float target_fps;
  float current_zoom;
  NvCamLinuxDeviceInfo device;
  const NvCamLinuxBackendVtable* backend;
  void* backend_handle;

  pthread_mutex_t state_lock;
  pthread_cond_t photo_cond;
  bool photo_cond_monotonic;
  NvCamLinuxLatestFrame latest;
  NvCamLinuxFramePool* frame_pool;
  NvCamLinuxRecorder* recorder;

  /* Smooth exponential zoom ramp worker. */
  pthread_mutex_t ramp_lock;
  pthread_cond_t ramp_cond;
  bool ramp_cond_monotonic;
  pthread_t ramp_thread;
  bool ramp_thread_started;
  bool ramp_active;
  bool ramp_stop_thread;
  uint64_t ramp_gen;
  double ramp_target_zoom;
  double ramp_rate;
};

struct NvCameraLinuxCore {
  NvModCameraHostOps ops;
  pthread_mutex_t lock;
  pthread_cond_t cb_cond;
  uint32_t inflight_barcode_cb;
  pthread_t inflight_barcode_tids[NV_CAM_LINUX_MAX_INFLIGHT_TIDS];
  bool inflight_barcode_used[NV_CAM_LINUX_MAX_INFLIGHT_TIDS];
  NvDirectEventSink sink;
  NvCameraLinuxFrameFn frame_cb;
  void* frame_ctx;
  NvCameraLinuxSessionClosedFn session_closed_cb;
  void* session_closed_ctx;
  NvCameraLinuxBarcodeConfigFn barcode_config_cb;
  void* barcode_config_ctx;
  atomic_uint_fast64_t frame_seq;
  uint32_t next_session_id;
  uint32_t photo_seq;
  uint64_t min_start_disk_bytes;
  uint64_t min_stop_disk_bytes;
  uint64_t cancel_ring[NV_CAM_LINUX_MAX_CANCEL_TOMBSTONES];
  uint32_t cancel_head;
  uint32_t cancel_count;
  bool destroyed;
  atomic_bool portal_granted;
  bool caps_valid;
  NvHybridCameraCapabilities cached_caps;
  NvHybridCameraPermissionState cached_permission;
  NvCamLinuxPortalGate* portal_gate;
  NvCamLinuxSession* sessions[NV_CAM_LINUX_MAX_SESSIONS];
  size_t session_count;
};

/* Monotonic clock & condvar helpers (`ops.c`). */
uint64_t nv_cam_linux_monotonic_ns(void);
void nv_cam_linux_cond_init_monotonic(pthread_cond_t* cond, bool* out_monotonic);
int nv_cam_linux_cond_timedwait_ms(
    pthread_cond_t* cond, pthread_mutex_t* lock, bool is_monotonic, uint32_t delay_ms);

/* Session refcounting & lifecycle (`session.c`). */
void nv_cam_linux_session_retain(NvCamLinuxSession* s);
void nv_cam_linux_session_release(NvCamLinuxSession* s);
void nv_cam_linux_session_begin_close(NvCamLinuxSession* s);
void nv_cam_linux_core_notify_session_closed(NvCameraLinuxCore* core, uint32_t session_id);
void nv_cam_linux_core_notify_barcode_config(
    NvCameraLinuxCore* core,
    uint32_t session_id,
    NvSurfaceToken surface,
    const NvHybridBarcodeScanConfigDecodeView* scan);
void nv_cam_linux_op_on_surface_teardown(void* host_ctx, NvSurfaceToken surface);
int32_t nv_cam_linux_op_open_session(
    void* host_ctx, NvSurfaceToken surface, uint64_t request_id,
    const uint8_t* config_ptr, size_t config_len, NvAsyncBytesDone on_done, void* done_ctx);
int32_t nv_cam_linux_op_configure_session(
    void* host_ctx, NvSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* config_ptr, size_t config_len, NvAsyncBytesDone on_done, void* done_ctx);
int32_t nv_cam_linux_op_set_active(
    void* host_ctx, NvSurfaceToken surface, uint32_t session_id, uint8_t active);
int32_t nv_cam_linux_op_close_session(void* host_ctx, NvSurfaceToken surface, uint32_t session_id);

/* XDG Portal (`org.freedesktop.portal.Camera`) helpers (`portal.c`). */
bool nv_cam_linux_portal_is_sandboxed(void);
NvHybridCameraPermissionState nv_cam_linux_portal_check_permission(void);
int nv_cam_linux_portal_open_pipewire_fd(void);
int32_t nv_cam_linux_portal_request_permission_async(
    NvCameraLinuxCore* core, uint64_t request_id, NvAsyncBytesDone on_done, void* done_ctx);
void nv_cam_linux_portal_gate_destroy(NvCamLinuxPortalGate* gate);

/* Backend vtables (PipeWire & V4L2). */
const NvCamLinuxBackendVtable* nv_cam_linux_pw_backend(void);
const NvCamLinuxBackendVtable* nv_cam_linux_v4l2_backend(void);

/* PipeWire discovery helpers (`pipewire_discovery.c`). */
void nv_cam_linux_pw_init_once(void);
void* nv_cam_linux_pw_connect_core(void* pw_ctx_ptr, bool use_portal);
bool nv_cam_linux_pw_is_available(bool use_portal);
int32_t nv_cam_linux_pw_list_devices(bool use_portal, NvCamLinuxDeviceList* out_list);
int32_t nv_cam_linux_pw_list_formats(
    bool use_portal, const NvCamLinuxDeviceInfo* device, NvCamLinuxFormatList* out_list);
uint32_t nv_cam_linux_pw_spa_format_to_portable(uint32_t spa_video_format);
const void* nv_cam_linux_pw_build_format_pod(
    void* spa_pod_builder_ptr, const NvCamLinuxFormatCandidate* format, float target_fps,
    bool with_modifier);

/* V4L2 ioctl & control helpers (`v4l2_controls.c`). */
#if defined(__linux__) && defined(__GLIBC__)
int nv_cam_linux_v4l2_xioctl(int fd, unsigned long req, void* arg);
#else
int nv_cam_linux_v4l2_xioctl(int fd, int req, void* arg);
#endif
void nv_cam_linux_v4l2_probe_device_controls(int fd, NvCamLinuxDeviceInfo* out_dev);
int32_t nv_cam_linux_v4l2_set_zoom(int fd, float zoom);
int32_t nv_cam_linux_v4l2_set_torch(int fd, NvHybridCameraTorchMode mode);
int32_t nv_cam_linux_v4l2_focus_point(int fd, float x, float y);
int32_t nv_cam_linux_v4l2_set_exposure_bias(int fd, float ev);
int32_t nv_cam_linux_v4l2_set_manual_exposure(int fd, float iso, uint64_t duration_ns);
int32_t nv_cam_linux_v4l2_set_white_balance(
    int fd, NvHybridCameraWhiteBalanceMode mode, float temperature_k, float tint);
int32_t nv_cam_linux_v4l2_set_3a_lock(int fd, bool lock_af, bool lock_ae, bool lock_awb);

/* Core event / frame emission helpers. */
uint64_t nv_cam_linux_core_next_frame_seq(NvCameraLinuxCore* core);
void nv_cam_linux_core_emit_frame(
    NvCameraLinuxCore* core, uint32_t session_id, const NvVideoFrame* frame);
void nv_cam_linux_core_emit_session_state(
    NvCameraLinuxCore* core, NvSurfaceToken surface, uint32_t session_id,
    NvHybridCameraSessionState state);
void nv_cam_linux_core_emit_interrupted(
    NvCameraLinuxCore* core, NvSurfaceToken surface, uint32_t session_id,
    NvHybridCameraInterruptionReason reason);
void nv_cam_linux_core_emit_recording_progress(
    NvCameraLinuxCore* core, NvSurfaceToken surface, uint32_t session_id,
    uint64_t duration_ms, uint64_t bytes_written);
void nv_cam_linux_core_emit_error(
    NvCameraLinuxCore* core, NvSurfaceToken surface, uint32_t session_id,
    uint32_t code, const char* message);

/* Portable plane mapper shared by leased V4L2/PipeWire CPU buffers and pool frames. */
bool nv_cam_linux_cpu_frame_map_planes(
    const uint8_t* bytes, size_t len, uint32_t height, uint32_t stride_bytes,
    uint8_t pixel_format, uint8_t plane_count,
    NvMappedPlane* out_planes, uint32_t max_planes, uint32_t* out_plane_count);

/* Populates a zero-copy `NV_FRAME_BACKING_CPU_BUFFER` `NvVideoFrame` backed by an externally
 * leased buffer (V4L2 MMAP, PipeWire MemFd/MemPtr, or pool slot) with 0 mallocs and 0 copies. */
bool nv_cam_linux_leased_cpu_frame_init(
    uint32_t source_id, uint32_t width, uint32_t height, uint8_t pixel_format,
    uint8_t color_space, uint8_t transfer, uint8_t color_range, uint16_t rotation_deg,
    bool mirrored, uint64_t timestamp_ns, uint64_t frame_seq, uint32_t stride_bytes,
    void* lease_ctx, NvFrameRetainFn retain_fn, NvFrameReleaseFn release_fn,
    NvFrameMapCpuFn map_cpu_fn, NvFrameUnmapCpuFn unmap_cpu_fn, NvVideoFrame* out_frame);

/* Reusable refcounted CPU buffer pool (4 inline slots) for YUYV->RGBA conversion & synthetic
 * frame submission: 0 steady-state malloc/calloc per frame. */
NvCamLinuxFramePool* nv_cam_linux_frame_pool_create(void);
void nv_cam_linux_frame_pool_release(NvCamLinuxFramePool* pool);
bool nv_cam_linux_frame_pool_acquire(
    NvCamLinuxFramePool* pool, size_t need_bytes,
    NvCamLinuxPoolSlot** out_slot, uint8_t** out_bytes);
bool nv_cam_linux_frame_pool_commit(
    NvCamLinuxPoolSlot* slot, uint32_t source_id, uint32_t width, uint32_t height,
    uint8_t pixel_format, uint8_t color_space, uint8_t transfer, uint8_t color_range,
    uint16_t rotation_deg, bool mirrored, uint64_t timestamp_ns, uint64_t frame_seq,
    size_t len, uint32_t stride_bytes, NvVideoFrame* out_frame);
void nv_cam_linux_frame_pool_abort(NvCamLinuxPoolSlot* slot);

/* Fast lock-free predicate: true when photo capture, recording, active preview, or headless. */
bool nv_cam_linux_session_wants_snapshot(const NvCamLinuxSession* session);

/* Detaches `session->latest.frame` under `state_lock` so caller releases it OUTSIDE `state_lock`. */
void nv_cam_linux_session_clear_latest_locked(
    NvCamLinuxSession* session, NvVideoFrame* out_prev, bool* out_had_prev);

/* Retains `frame` as `session->latest` with 0 pixel copies and 0 heap allocations, and feeds an
 * active recorder outside `state_lock`. */
void nv_cam_linux_session_update_latest_video_frame(
    NvCamLinuxSession* session, const NvVideoFrame* frame, int64_t pts_ns);

/* Updates `session->latest` for compressed MJPEG packets (no `NvVideoFrame`) and feeds recorder. */
void nv_cam_linux_session_update_latest_mjpeg(
    NvCamLinuxSession* session, uint32_t width, uint32_t height,
    const uint8_t* data, size_t len, int64_t pts_ns);

/* Photo capture & video recording (`capture.c`). */
int32_t nv_cam_linux_session_take_photo(
    NvCameraLinuxCore* core, NvCamLinuxSession* session,
    const NvHybridPhotoCaptureOptionsView* opts, char* out_path, size_t out_path_cap,
    uint32_t* out_w, uint32_t* out_h, uint64_t* out_ts_ns);
int32_t nv_cam_linux_session_take_snapshot(
    NvCameraLinuxCore* core, NvCamLinuxSession* session,
    const NvHybridSnapshotOptionsView* opts, char* out_path, size_t out_path_cap,
    uint32_t* out_w, uint32_t* out_h, uint64_t* out_ts_ns);

NvCamLinuxRecorder* nv_cam_linux_recorder_start(
    NvCameraLinuxCore* core, NvSurfaceToken surface, uint32_t session_id,
    const char* output_path_utf8, uint32_t width, uint32_t height, float fps,
    uint64_t max_duration_ms, uint64_t max_file_size_bytes,
    uint64_t min_start_disk_bytes, uint64_t min_stop_disk_bytes,
    int32_t* out_status, bool* out_disk_full);
void nv_cam_linux_recorder_retain(NvCamLinuxRecorder* rec);
void nv_cam_linux_recorder_release(NvCamLinuxRecorder* rec);
int32_t nv_cam_linux_recorder_append_frame(
    NvCamLinuxRecorder* rec, uint32_t width, uint32_t height, uint8_t pixel_format,
    const uint8_t* data, size_t len, uint32_t stride_bytes, int64_t pts_ns,
    bool is_mjpeg, bool is_yuyv);
int32_t nv_cam_linux_recorder_append_planes(
    NvCamLinuxRecorder* rec, uint32_t width, uint32_t height, uint8_t pixel_format,
    const NvMappedPlane* planes, uint32_t plane_count, int64_t pts_ns);
int32_t nv_cam_linux_recorder_pause(NvCamLinuxRecorder* rec);
int32_t nv_cam_linux_recorder_resume(NvCamLinuxRecorder* rec);
int32_t nv_cam_linux_recorder_stop(
    NvCamLinuxRecorder* rec, char* out_path, size_t out_path_cap,
    uint64_t* out_duration_ms, uint64_t* out_bytes_written,
    uint32_t* out_width, uint32_t* out_height);
int32_t nv_cam_linux_recorder_cancel(NvCamLinuxRecorder* rec);

/* Baseline JPEG encoder (`jpeg.c`). */
bool nv_cam_linux_encode_baseline_jpeg(
    const uint8_t* src, size_t src_len, uint32_t w, uint32_t h, uint32_t stride,
    uint8_t pixel_format, bool is_yuyv, uint8_t quality,
    uint8_t** out_bytes, size_t* out_len);
bool nv_cam_linux_encode_baseline_jpeg_planes(
    const NvMappedPlane* planes, uint32_t plane_count, uint32_t w, uint32_t h,
    uint8_t pixel_format, uint8_t quality, uint8_t** out_bytes, size_t* out_len);

/* Discovery ops (`discovery.c`). */
const NvCamLinuxBackendVtable* nv_cam_linux_select_active_backend(NvCameraLinuxCore* core);
bool nv_cam_linux_select_device_and_format(
    NvCameraLinuxCore* core, const NvCamLinuxBackendVtable* backend,
    const NvHybridCameraSessionConfigDecodeView* cfg,
    NvCamLinuxDeviceInfo* out_dev, NvCamLinuxFormatCandidate* out_fmt);
int32_t nv_cam_linux_op_capabilities(
    void* host_ctx, NvSurfaceToken surface, NvHybridCameraCapabilities* out_ok);
int32_t nv_cam_linux_op_check_permission(
    void* host_ctx, NvSurfaceToken surface, uint8_t include_audio,
    NvHybridCameraPermissionState* out_ok);
int32_t nv_cam_linux_op_request_permission(
    void* host_ctx, NvSurfaceToken surface, uint64_t request_id, uint8_t include_audio,
    NvAsyncBytesDone on_done, void* done_ctx);
int32_t nv_cam_linux_op_list_devices(
    void* host_ctx, NvSurfaceToken surface, NvBytesSink on_ok, void* ok_ctx);
int32_t nv_cam_linux_op_list_formats(
    void* host_ctx, NvSurfaceToken surface, const uint8_t* device_id_ptr, size_t device_id_len,
    NvBytesSink on_ok, void* ok_ctx);

/* Cross-TU retained session lookup & control/capture ops (`controls.c`). */
NvCamLinuxSession* nv_cam_linux_core_find_session(
    NvCameraLinuxCore* core, NvSurfaceToken surface, uint32_t session_id);
bool nv_cam_linux_core_cancel_is_recorded(NvCameraLinuxCore* core, uint64_t request_id);
void nv_cam_linux_session_stop_zoom_ramp(NvCamLinuxSession* s, bool join_thread);

int32_t nv_cam_linux_op_set_zoom(
    void* host_ctx, NvSurfaceToken surface, uint32_t session_id, float zoom);
int32_t nv_cam_linux_op_ramp_zoom(
    void* host_ctx, NvSurfaceToken surface, uint32_t session_id, float zoom, float rate);
int32_t nv_cam_linux_op_cancel_zoom_ramp(
    void* host_ctx, NvSurfaceToken surface, uint32_t session_id);
int32_t nv_cam_linux_op_set_torch(
    void* host_ctx, NvSurfaceToken surface, uint32_t session_id, NvHybridCameraTorchMode mode);
int32_t nv_cam_linux_op_focus_point(
    void* host_ctx, NvSurfaceToken surface, uint32_t session_id, float x, float y);
int32_t nv_cam_linux_op_set_exposure_bias(
    void* host_ctx, NvSurfaceToken surface, uint32_t session_id, float ev);
int32_t nv_cam_linux_op_set_manual_exposure(
    void* host_ctx, NvSurfaceToken surface, uint32_t session_id, float iso, uint64_t duration_ns);
int32_t nv_cam_linux_op_set_white_balance(
    void* host_ctx, NvSurfaceToken surface, uint32_t session_id,
    NvHybridCameraWhiteBalanceMode mode, float temperature_k, float tint);
int32_t nv_cam_linux_op_set_3a_lock(
    void* host_ctx, NvSurfaceToken surface, uint32_t session_id,
    uint8_t lock_af, uint8_t lock_ae, uint8_t lock_awb);
int32_t nv_cam_linux_op_take_photo(
    void* host_ctx, NvSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* opts_ptr, size_t opts_len, NvAsyncBytesDone on_done, void* done_ctx);
int32_t nv_cam_linux_op_take_snapshot(
    void* host_ctx, NvSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* opts_ptr, size_t opts_len, NvAsyncBytesDone on_done, void* done_ctx);
int32_t nv_cam_linux_op_start_recording(
    void* host_ctx, NvSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* opts_ptr, size_t opts_len, NvAsyncBytesDone on_done, void* done_ctx);
int32_t nv_cam_linux_op_pause_recording(
    void* host_ctx, NvSurfaceToken surface, uint32_t session_id);
int32_t nv_cam_linux_op_resume_recording(
    void* host_ctx, NvSurfaceToken surface, uint32_t session_id);
int32_t nv_cam_linux_op_stop_recording(
    void* host_ctx, NvSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    NvAsyncBytesDone on_done, void* done_ctx);

#endif /* NV_CAMERA_LINUX_INTERNAL_H */
