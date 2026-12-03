/* Private internal declarations shared across Linux C11 camera core translation units. */
#ifndef NVE_CAMERA_LINUX_INTERNAL_H
#define NVE_CAMERA_LINUX_INTERNAL_H

#include "nve_camera_linux_core.h"
#include "nve_camera_linux_logic.h"

#include <nve/camera/CameraHybridWire.generated.h>
#include <nve/camera/nve_camera_policy.generated.h>

#include <pthread.h>
#include <stdatomic.h>

#ifdef NVE_CAMERA_LINUX_RUST_BUILD
/* Keep every cross-TU internal helper symbol distinct in Cargo builds. */
#define nve_cam_linux_portal_is_sandboxed nve_cam_linux_rs_portal_is_sandboxed
#define nve_cam_linux_portal_check_permission nve_cam_linux_rs_portal_check_permission
#define nve_cam_linux_portal_request_permission_async nve_cam_linux_rs_portal_request_permission_async
#define nve_cam_linux_portal_open_pipewire_fd nve_cam_linux_rs_portal_open_pipewire_fd
#define nve_cam_linux_portal_gate_destroy nve_cam_linux_rs_portal_gate_destroy
#define nve_cam_linux_pw_backend nve_cam_linux_rs_pw_backend
#define nve_cam_linux_pw_init_once nve_cam_linux_rs_pw_init_once
#define nve_cam_linux_pw_connect_core nve_cam_linux_rs_pw_connect_core
#define nve_cam_linux_pw_is_available nve_cam_linux_rs_pw_is_available
#define nve_cam_linux_pw_list_devices nve_cam_linux_rs_pw_list_devices
#define nve_cam_linux_pw_list_formats nve_cam_linux_rs_pw_list_formats
#define nve_cam_linux_pw_spa_format_to_portable nve_cam_linux_rs_pw_spa_format_to_portable
#define nve_cam_linux_pw_build_format_pod nve_cam_linux_rs_pw_build_format_pod
#define nve_cam_linux_v4l2_backend nve_cam_linux_rs_v4l2_backend
#define nve_cam_linux_v4l2_xioctl nve_cam_linux_rs_v4l2_xioctl
#define nve_cam_linux_v4l2_set_zoom nve_cam_linux_rs_v4l2_set_zoom
#define nve_cam_linux_v4l2_set_torch nve_cam_linux_rs_v4l2_set_torch
#define nve_cam_linux_v4l2_focus_point nve_cam_linux_rs_v4l2_focus_point
#define nve_cam_linux_v4l2_set_exposure_bias nve_cam_linux_rs_v4l2_set_exposure_bias
#define nve_cam_linux_v4l2_set_manual_exposure nve_cam_linux_rs_v4l2_set_manual_exposure
#define nve_cam_linux_v4l2_set_white_balance nve_cam_linux_rs_v4l2_set_white_balance
#define nve_cam_linux_v4l2_set_3a_lock nve_cam_linux_rs_v4l2_set_3a_lock
#define nve_cam_linux_v4l2_probe_device_controls nve_cam_linux_rs_v4l2_probe_device_controls
#define nve_cam_linux_core_emit_frame nve_cam_linux_rs_core_emit_frame
#define nve_cam_linux_core_emit_error nve_cam_linux_rs_core_emit_error
#define nve_cam_linux_core_emit_session_state nve_cam_linux_rs_core_emit_session_state
#define nve_cam_linux_core_emit_interrupted nve_cam_linux_rs_core_emit_interrupted
#define nve_cam_linux_core_emit_recording_progress nve_cam_linux_rs_core_emit_recording_progress
#define nve_cam_linux_core_next_frame_seq nve_cam_linux_rs_core_next_frame_seq
#define nve_cam_linux_session_retain nve_cam_linux_rs_session_retain
#define nve_cam_linux_session_release nve_cam_linux_rs_session_release
#define nve_cam_linux_session_wants_snapshot nve_cam_linux_rs_session_wants_snapshot
#define nve_cam_linux_session_update_latest_frame nve_cam_linux_rs_session_update_latest_frame
#define nve_cam_linux_session_take_photo nve_cam_linux_rs_session_take_photo
#define nve_cam_linux_session_take_snapshot nve_cam_linux_rs_session_take_snapshot
#define nve_cam_linux_recorder_start nve_cam_linux_rs_recorder_start
#define nve_cam_linux_recorder_retain nve_cam_linux_rs_recorder_retain
#define nve_cam_linux_recorder_release nve_cam_linux_rs_recorder_release
#define nve_cam_linux_recorder_append_frame nve_cam_linux_rs_recorder_append_frame
#define nve_cam_linux_recorder_pause nve_cam_linux_rs_recorder_pause
#define nve_cam_linux_recorder_resume nve_cam_linux_rs_recorder_resume
#define nve_cam_linux_recorder_stop nve_cam_linux_rs_recorder_stop
#define nve_cam_linux_recorder_cancel nve_cam_linux_rs_recorder_cancel
#define nve_cam_linux_cpu_frame_create nve_cam_linux_rs_cpu_frame_create
#define nve_cam_linux_monotonic_ns nve_cam_linux_rs_monotonic_ns
#define nve_cam_linux_cond_init_monotonic nve_cam_linux_rs_cond_init_monotonic
#define nve_cam_linux_cond_timedwait_ms nve_cam_linux_rs_cond_timedwait_ms
#define nve_cam_linux_encode_baseline_jpeg nve_cam_linux_rs_encode_baseline_jpeg
#define nve_cam_linux_core_find_session nve_cam_linux_rs_core_find_session
#define nve_cam_linux_core_cancel_is_recorded nve_cam_linux_rs_core_cancel_is_recorded
#define nve_cam_linux_session_stop_zoom_ramp nve_cam_linux_rs_session_stop_zoom_ramp
#define nve_cam_linux_op_set_zoom nve_cam_linux_rs_op_set_zoom
#define nve_cam_linux_op_ramp_zoom nve_cam_linux_rs_op_ramp_zoom
#define nve_cam_linux_op_cancel_zoom_ramp nve_cam_linux_rs_op_cancel_zoom_ramp
#define nve_cam_linux_op_set_torch nve_cam_linux_rs_op_set_torch
#define nve_cam_linux_op_focus_point nve_cam_linux_rs_op_focus_point
#define nve_cam_linux_op_set_exposure_bias nve_cam_linux_rs_op_set_exposure_bias
#define nve_cam_linux_op_set_manual_exposure nve_cam_linux_rs_op_set_manual_exposure
#define nve_cam_linux_op_set_white_balance nve_cam_linux_rs_op_set_white_balance
#define nve_cam_linux_op_set_3a_lock nve_cam_linux_rs_op_set_3a_lock
#define nve_cam_linux_op_take_photo nve_cam_linux_rs_op_take_photo
#define nve_cam_linux_op_take_snapshot nve_cam_linux_rs_op_take_snapshot
#define nve_cam_linux_op_start_recording nve_cam_linux_rs_op_start_recording
#define nve_cam_linux_op_pause_recording nve_cam_linux_rs_op_pause_recording
#define nve_cam_linux_op_resume_recording nve_cam_linux_rs_op_resume_recording
#define nve_cam_linux_op_stop_recording nve_cam_linux_rs_op_stop_recording
#define nve_cam_linux_select_active_backend nve_cam_linux_rs_select_active_backend
#define nve_cam_linux_select_device_and_format nve_cam_linux_rs_select_device_and_format
#define nve_cam_linux_op_capabilities nve_cam_linux_rs_op_capabilities
#define nve_cam_linux_op_check_permission nve_cam_linux_rs_op_check_permission
#define nve_cam_linux_op_request_permission nve_cam_linux_rs_op_request_permission
#define nve_cam_linux_op_list_devices nve_cam_linux_rs_op_list_devices
#define nve_cam_linux_op_list_formats nve_cam_linux_rs_op_list_formats
#define nve_cam_linux_core_notify_session_closed nve_cam_linux_rs_core_notify_session_closed
#define nve_cam_linux_session_begin_close nve_cam_linux_rs_session_begin_close
#define nve_cam_linux_op_on_surface_teardown nve_cam_linux_rs_op_on_surface_teardown
#define nve_cam_linux_op_open_session nve_cam_linux_rs_op_open_session
#define nve_cam_linux_op_configure_session nve_cam_linux_rs_op_configure_session
#define nve_cam_linux_op_set_active nve_cam_linux_rs_op_set_active
#define nve_cam_linux_op_close_session nve_cam_linux_rs_op_close_session
#ifndef nve_camera_linux_core_insert_headless_session
#define nve_camera_linux_core_insert_headless_session nve_camera_linux_rs_core_insert_headless_session
#endif
#endif

enum {
  NVE_CAM_LINUX_MAX_DEVICES = 32u,
  NVE_CAM_LINUX_MAX_FORMATS = 128u,
  NVE_CAM_LINUX_MAX_SESSIONS = 16u,
  NVE_CAM_LINUX_MAX_CANCEL_TOMBSTONES = 256u,
  NVE_CAM_LINUX_STR_CAP = 128u,
  NVE_CAM_LINUX_PATH_CAP = 512u,
};

typedef struct NveCamLinuxDeviceInfo {
  char id[NVE_CAM_LINUX_STR_CAP];
  char name[NVE_CAM_LINUX_STR_CAP];
  char dev_path[NVE_CAM_LINUX_STR_CAP];
  uint32_t pw_node_id;
  NveHybridCameraPosition position;
  NveHybridCameraLensKind lens_kind;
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
} NveCamLinuxDeviceInfo;

typedef struct NveCamLinuxFormatList {
  NveCamLinuxFormatCandidate items[NVE_CAM_LINUX_MAX_FORMATS];
  size_t count;
} NveCamLinuxFormatList;

typedef struct NveCamLinuxDeviceList {
  NveCamLinuxDeviceInfo items[NVE_CAM_LINUX_MAX_DEVICES];
  size_t count;
} NveCamLinuxDeviceList;

/* Snapshot of the latest CPU-accessible frame for on-demand still-photo capture. */
typedef struct NveCamLinuxLatestFrame {
  uint8_t* data;
  size_t len;
  size_t cap;
  uint32_t width;
  uint32_t height;
  uint32_t stride_bytes;
  uint8_t pixel_format;
  bool is_mjpeg;
  bool is_yuyv;
  uint64_t timestamp_ns;
  uint64_t generation;
} NveCamLinuxLatestFrame;

typedef struct NveCamLinuxRecorder NveCamLinuxRecorder;
typedef struct NveCamLinuxSession NveCamLinuxSession;
typedef struct NveCamLinuxPortalGate NveCamLinuxPortalGate;

typedef struct NveCamLinuxBackendVtable {
  const char* name;
  bool (*is_available)(bool use_portal);
  int32_t (*list_devices)(bool use_portal, NveCamLinuxDeviceList* out_list);
  int32_t (*list_formats)(
      bool use_portal,
      const NveCamLinuxDeviceInfo* device,
      NveCamLinuxFormatList* out_list);
  int32_t (*open_stream)(
      NveCameraLinuxCore* core,
      NveCamLinuxSession* session,
      bool use_portal,
      const NveCamLinuxDeviceInfo* device,
      const NveCamLinuxFormatCandidate* format,
      float target_fps,
      bool start_active,
      void** out_handle);
  void (*retain_stream)(void* handle);
  void (*release_stream)(void* handle);
  int32_t (*set_active)(void* handle, bool active);
  void (*close_stream)(void* handle);
  int32_t (*set_zoom)(void* handle, float zoom);
  int32_t (*set_torch)(void* handle, NveHybridCameraTorchMode mode);
  int32_t (*focus_point)(void* handle, float x, float y);
  int32_t (*set_exposure_bias)(void* handle, float ev);
  int32_t (*set_manual_exposure)(void* handle, float iso, uint64_t duration_ns);
  int32_t (*set_white_balance)(
      void* handle,
      NveHybridCameraWhiteBalanceMode mode,
      float temperature_k,
      float tint);
  int32_t (*set_3a_lock)(void* handle, bool lock_af, bool lock_ae, bool lock_awb);
} NveCamLinuxBackendVtable;

struct NveCamLinuxSession {
  atomic_uint_fast32_t refs;
  NveCameraLinuxCore* core;
  uint32_t session_id;
  NveSurfaceToken surface;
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
  NveCamLinuxDeviceInfo device;
  const NveCamLinuxBackendVtable* backend;
  void* backend_handle;

  pthread_mutex_t state_lock;
  pthread_cond_t photo_cond;
  bool photo_cond_monotonic;
  NveCamLinuxLatestFrame latest;
  NveCamLinuxRecorder* recorder;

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

struct NveCameraLinuxCore {
  NveModCameraHostOps ops;
  pthread_mutex_t lock;
  NveDirectEventSink sink;
  NveCameraLinuxFrameFn frame_cb;
  void* frame_ctx;
  NveCameraLinuxSessionClosedFn session_closed_cb;
  void* session_closed_ctx;
  atomic_uint_fast64_t frame_seq;
  uint32_t next_session_id;
  uint32_t photo_seq;
  uint64_t min_start_disk_bytes;
  uint64_t min_stop_disk_bytes;
  uint64_t cancel_ring[NVE_CAM_LINUX_MAX_CANCEL_TOMBSTONES];
  uint32_t cancel_head;
  uint32_t cancel_count;
  bool destroyed;
  atomic_bool portal_granted;
  bool caps_valid;
  NveHybridCameraCapabilities cached_caps;
  NveHybridCameraPermissionState cached_permission;
  NveCamLinuxPortalGate* portal_gate;
  NveCamLinuxSession* sessions[NVE_CAM_LINUX_MAX_SESSIONS];
  size_t session_count;
};

/* Monotonic clock & condvar helpers (`nve_camera_linux_ops.c`). */
uint64_t nve_cam_linux_monotonic_ns(void);
void nve_cam_linux_cond_init_monotonic(pthread_cond_t* cond, bool* out_monotonic);
int nve_cam_linux_cond_timedwait_ms(
    pthread_cond_t* cond, pthread_mutex_t* lock, bool is_monotonic, uint32_t delay_ms);

/* Session refcounting & lifecycle (`nve_camera_linux_session.c`). */
void nve_cam_linux_session_retain(NveCamLinuxSession* s);
void nve_cam_linux_session_release(NveCamLinuxSession* s);
void nve_cam_linux_session_begin_close(NveCamLinuxSession* s);
void nve_cam_linux_core_notify_session_closed(NveCameraLinuxCore* core, uint32_t session_id);
void nve_cam_linux_op_on_surface_teardown(void* host_ctx, NveSurfaceToken surface);
int32_t nve_cam_linux_op_open_session(
    void* host_ctx, NveSurfaceToken surface, uint64_t request_id,
    const uint8_t* config_ptr, size_t config_len, NveAsyncBytesDone on_done, void* done_ctx);
int32_t nve_cam_linux_op_configure_session(
    void* host_ctx, NveSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* config_ptr, size_t config_len, NveAsyncBytesDone on_done, void* done_ctx);
int32_t nve_cam_linux_op_set_active(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id, uint8_t active);
int32_t nve_cam_linux_op_close_session(void* host_ctx, NveSurfaceToken surface, uint32_t session_id);

/* XDG Portal (`org.freedesktop.portal.Camera`) helpers (`nve_camera_linux_portal.c`). */
bool nve_cam_linux_portal_is_sandboxed(void);
NveHybridCameraPermissionState nve_cam_linux_portal_check_permission(void);
int nve_cam_linux_portal_open_pipewire_fd(void);
int32_t nve_cam_linux_portal_request_permission_async(
    NveCameraLinuxCore* core, uint64_t request_id, NveAsyncBytesDone on_done, void* done_ctx);
void nve_cam_linux_portal_gate_destroy(NveCamLinuxPortalGate* gate);

/* Backend vtables (PipeWire & V4L2). */
const NveCamLinuxBackendVtable* nve_cam_linux_pw_backend(void);
const NveCamLinuxBackendVtable* nve_cam_linux_v4l2_backend(void);

/* PipeWire discovery helpers (`nve_camera_linux_pipewire_discovery.c`). */
void nve_cam_linux_pw_init_once(void);
void* nve_cam_linux_pw_connect_core(void* pw_ctx_ptr, bool use_portal);
bool nve_cam_linux_pw_is_available(bool use_portal);
int32_t nve_cam_linux_pw_list_devices(bool use_portal, NveCamLinuxDeviceList* out_list);
int32_t nve_cam_linux_pw_list_formats(
    bool use_portal, const NveCamLinuxDeviceInfo* device, NveCamLinuxFormatList* out_list);
uint32_t nve_cam_linux_pw_spa_format_to_portable(uint32_t spa_video_format);
const void* nve_cam_linux_pw_build_format_pod(
    void* spa_pod_builder_ptr, const NveCamLinuxFormatCandidate* format, float target_fps,
    bool with_modifier);

/* V4L2 ioctl & control helpers (`nve_camera_linux_v4l2_controls.c`). */
#if defined(__linux__) && defined(__GLIBC__)
int nve_cam_linux_v4l2_xioctl(int fd, unsigned long req, void* arg);
#else
int nve_cam_linux_v4l2_xioctl(int fd, int req, void* arg);
#endif
void nve_cam_linux_v4l2_probe_device_controls(int fd, NveCamLinuxDeviceInfo* out_dev);
int32_t nve_cam_linux_v4l2_set_zoom(int fd, float zoom);
int32_t nve_cam_linux_v4l2_set_torch(int fd, NveHybridCameraTorchMode mode);
int32_t nve_cam_linux_v4l2_focus_point(int fd, float x, float y);
int32_t nve_cam_linux_v4l2_set_exposure_bias(int fd, float ev);
int32_t nve_cam_linux_v4l2_set_manual_exposure(int fd, float iso, uint64_t duration_ns);
int32_t nve_cam_linux_v4l2_set_white_balance(
    int fd, NveHybridCameraWhiteBalanceMode mode, float temperature_k, float tint);
int32_t nve_cam_linux_v4l2_set_3a_lock(int fd, bool lock_af, bool lock_ae, bool lock_awb);

/* Core event / frame emission helpers. */
uint64_t nve_cam_linux_core_next_frame_seq(NveCameraLinuxCore* core);
void nve_cam_linux_core_emit_frame(
    NveCameraLinuxCore* core, uint32_t session_id, const NveVideoFrame* frame);
void nve_cam_linux_core_emit_session_state(
    NveCameraLinuxCore* core, NveSurfaceToken surface, uint32_t session_id,
    NveHybridCameraSessionState state);
void nve_cam_linux_core_emit_interrupted(
    NveCameraLinuxCore* core, NveSurfaceToken surface, uint32_t session_id,
    NveHybridCameraInterruptionReason reason);
void nve_cam_linux_core_emit_recording_progress(
    NveCameraLinuxCore* core, NveSurfaceToken surface, uint32_t session_id,
    uint64_t duration_ms, uint64_t bytes_written);
void nve_cam_linux_core_emit_error(
    NveCameraLinuxCore* core, NveSurfaceToken surface, uint32_t session_id,
    uint32_t code, const char* message);

/* Copies a CPU frame into an atomic-refcounted `NveVideoFrame` (`NVE_FRAME_BACKING_CPU_BUFFER`). */
bool nve_cam_linux_cpu_frame_create(
    uint32_t source_id, uint32_t width, uint32_t height, uint8_t pixel_format,
    uint8_t color_space, uint8_t transfer, uint8_t color_range, uint16_t rotation_deg,
    bool mirrored, uint64_t timestamp_ns, uint64_t frame_seq,
    const uint8_t* data, size_t data_len, uint32_t stride_bytes, NveVideoFrame* out_frame);

/* Fast lock-free predicate: true only when photo capture, recording, or headless needs CPU copy. */
bool nve_cam_linux_session_wants_snapshot(const NveCamLinuxSession* session);

/* Latest-frame update (feeds photo snapshot and active recorder outside `state_lock`). */
void nve_cam_linux_session_update_latest_frame(
    NveCamLinuxSession* session, uint32_t width, uint32_t height, uint8_t pixel_format,
    const uint8_t* data, size_t len, uint32_t stride_bytes, int64_t pts_ns,
    bool is_mjpeg, bool is_yuyv);

/* Photo capture & video recording (`nve_camera_linux_capture.c`). */
int32_t nve_cam_linux_session_take_photo(
    NveCameraLinuxCore* core, NveCamLinuxSession* session,
    const NveHybridPhotoCaptureOptionsView* opts, char* out_path, size_t out_path_cap,
    uint32_t* out_w, uint32_t* out_h, uint64_t* out_ts_ns);
int32_t nve_cam_linux_session_take_snapshot(
    NveCameraLinuxCore* core, NveCamLinuxSession* session,
    const NveHybridSnapshotOptionsView* opts, char* out_path, size_t out_path_cap,
    uint32_t* out_w, uint32_t* out_h, uint64_t* out_ts_ns);

NveCamLinuxRecorder* nve_cam_linux_recorder_start(
    NveCameraLinuxCore* core, NveSurfaceToken surface, uint32_t session_id,
    const char* output_path_utf8, uint32_t width, uint32_t height, float fps,
    uint64_t max_duration_ms, uint64_t max_file_size_bytes,
    uint64_t min_start_disk_bytes, uint64_t min_stop_disk_bytes,
    int32_t* out_status, bool* out_disk_full);
void nve_cam_linux_recorder_retain(NveCamLinuxRecorder* rec);
void nve_cam_linux_recorder_release(NveCamLinuxRecorder* rec);
int32_t nve_cam_linux_recorder_append_frame(
    NveCamLinuxRecorder* rec, uint32_t width, uint32_t height, uint8_t pixel_format,
    const uint8_t* data, size_t len, uint32_t stride_bytes, int64_t pts_ns,
    bool is_mjpeg, bool is_yuyv);
int32_t nve_cam_linux_recorder_pause(NveCamLinuxRecorder* rec);
int32_t nve_cam_linux_recorder_resume(NveCamLinuxRecorder* rec);
int32_t nve_cam_linux_recorder_stop(
    NveCamLinuxRecorder* rec, char* out_path, size_t out_path_cap,
    uint64_t* out_duration_ms, uint64_t* out_bytes_written,
    uint32_t* out_width, uint32_t* out_height);
int32_t nve_cam_linux_recorder_cancel(NveCamLinuxRecorder* rec);

/* Baseline JPEG encoder (`nve_camera_linux_jpeg.c`). */
bool nve_cam_linux_encode_baseline_jpeg(
    const uint8_t* src, size_t src_len, uint32_t w, uint32_t h, uint32_t stride,
    uint8_t pixel_format, bool is_yuyv, uint8_t quality,
    uint8_t** out_bytes, size_t* out_len);

/* Discovery ops (`nve_camera_linux_discovery.c`). */
const NveCamLinuxBackendVtable* nve_cam_linux_select_active_backend(NveCameraLinuxCore* core);
bool nve_cam_linux_select_device_and_format(
    NveCameraLinuxCore* core, const NveCamLinuxBackendVtable* backend,
    const NveHybridCameraSessionConfigDecodeView* cfg,
    NveCamLinuxDeviceInfo* out_dev, NveCamLinuxFormatCandidate* out_fmt);
int32_t nve_cam_linux_op_capabilities(
    void* host_ctx, NveSurfaceToken surface, NveHybridCameraCapabilities* out_ok);
int32_t nve_cam_linux_op_check_permission(
    void* host_ctx, NveSurfaceToken surface, uint8_t include_audio,
    NveHybridCameraPermissionState* out_ok);
int32_t nve_cam_linux_op_request_permission(
    void* host_ctx, NveSurfaceToken surface, uint64_t request_id, uint8_t include_audio,
    NveAsyncBytesDone on_done, void* done_ctx);
int32_t nve_cam_linux_op_list_devices(
    void* host_ctx, NveSurfaceToken surface, NveBytesSink on_ok, void* ok_ctx);
int32_t nve_cam_linux_op_list_formats(
    void* host_ctx, NveSurfaceToken surface, const uint8_t* device_id_ptr, size_t device_id_len,
    NveBytesSink on_ok, void* ok_ctx);

/* Cross-TU retained session lookup & control/capture ops (`nve_camera_linux_controls.c`). */
NveCamLinuxSession* nve_cam_linux_core_find_session(
    NveCameraLinuxCore* core, NveSurfaceToken surface, uint32_t session_id);
bool nve_cam_linux_core_cancel_is_recorded(NveCameraLinuxCore* core, uint64_t request_id);
void nve_cam_linux_session_stop_zoom_ramp(NveCamLinuxSession* s, bool join_thread);

int32_t nve_cam_linux_op_set_zoom(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id, float zoom);
int32_t nve_cam_linux_op_ramp_zoom(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id, float zoom, float rate);
int32_t nve_cam_linux_op_cancel_zoom_ramp(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id);
int32_t nve_cam_linux_op_set_torch(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id, NveHybridCameraTorchMode mode);
int32_t nve_cam_linux_op_focus_point(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id, float x, float y);
int32_t nve_cam_linux_op_set_exposure_bias(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id, float ev);
int32_t nve_cam_linux_op_set_manual_exposure(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id, float iso, uint64_t duration_ns);
int32_t nve_cam_linux_op_set_white_balance(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id,
    NveHybridCameraWhiteBalanceMode mode, float temperature_k, float tint);
int32_t nve_cam_linux_op_set_3a_lock(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id,
    uint8_t lock_af, uint8_t lock_ae, uint8_t lock_awb);
int32_t nve_cam_linux_op_take_photo(
    void* host_ctx, NveSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* opts_ptr, size_t opts_len, NveAsyncBytesDone on_done, void* done_ctx);
int32_t nve_cam_linux_op_take_snapshot(
    void* host_ctx, NveSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* opts_ptr, size_t opts_len, NveAsyncBytesDone on_done, void* done_ctx);
int32_t nve_cam_linux_op_start_recording(
    void* host_ctx, NveSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* opts_ptr, size_t opts_len, NveAsyncBytesDone on_done, void* done_ctx);
int32_t nve_cam_linux_op_pause_recording(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id);
int32_t nve_cam_linux_op_resume_recording(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id);
int32_t nve_cam_linux_op_stop_recording(
    void* host_ctx, NveSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    NveAsyncBytesDone on_done, void* done_ctx);

#endif /* NVE_CAMERA_LINUX_INTERNAL_H */
