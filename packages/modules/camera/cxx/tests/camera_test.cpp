#include <nve/camera/CameraHybridAbi.generated.h>
#include <nve/camera/CameraHybridSpec.generated.hpp>
#include <nve/camera/CameraHybridWire.generated.h>
#include <nve/camera/nve_camera_tables.generated.h>
#include <nve/generated/nve_abi.generated.h>

#include <atomic>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <vector>

#define NVE_CHECK(expr)                                                           \
  do {                                                                            \
    if (!(expr)) {                                                                \
      std::fprintf(stderr, "NVE_CHECK failed at %s:%d: %s\n", __FILE__, __LINE__, \
                   #expr);                                                        \
      std::abort();                                                               \
    }                                                                             \
  } while (false)

namespace {

struct TestLeaseCtx {
  std::atomic<int> refs{1};
  std::atomic<int> maps{0};
  uint8_t y_plane[16]{};
  uint8_t uv_plane[8]{};
};

void test_retain(void* raw) {
  auto* ctx = static_cast<TestLeaseCtx*>(raw);
  ctx->refs.fetch_add(1, std::memory_order_relaxed);
}

void test_release(void* raw) {
  auto* ctx = static_cast<TestLeaseCtx*>(raw);
  ctx->refs.fetch_sub(1, std::memory_order_acq_rel);
}

bool test_map_cpu(void* raw, NveMappedPlane* out_planes, uint32_t max_planes, uint32_t* out_count) {
  auto* ctx = static_cast<TestLeaseCtx*>(raw);
  if (max_planes < 2u || !out_planes || !out_count) return false;
  ctx->maps.fetch_add(1, std::memory_order_relaxed);
  out_planes[0] = NveMappedPlane{ctx->y_plane, sizeof(ctx->y_plane), 4u, 1u, 0u};
  out_planes[1] = NveMappedPlane{ctx->uv_plane, sizeof(ctx->uv_plane), 4u, 2u, 0u};
  *out_count = 2u;
  return true;
}

void test_unmap_cpu(void* raw) {
  auto* ctx = static_cast<TestLeaseCtx*>(raw);
  ctx->maps.fetch_sub(1, std::memory_order_acq_rel);
}

void test_video_frame_abi_and_callbacks() {
  TestLeaseCtx ctx{};
  ctx.y_plane[0] = 0xAAu;
  ctx.uv_plane[0] = 0x55u;

  NveVideoFrame frame{};
  frame.version = NVE_VIDEO_FRAME_VERSION;
  frame.plane_count = 2u;
  frame.pixel_format = NVE_FRAME_PIXEL_FORMAT_NV12;
  frame.color_space = NVE_FRAME_COLOR_SPACE_REC709;
  frame.transfer = NVE_FRAME_TRANSFER_SRGB;
  frame.color_range = NVE_FRAME_COLOR_RANGE_VIDEO;
  frame.flags = NVE_FRAME_FLAG_CPU_MAPPABLE | NVE_FRAME_FLAG_MIRRORED;
  frame.width = 4u;
  frame.height = 4u;
  frame.rotation_deg = 90u;
  frame.source_id = 7u;
  frame.timestamp_ns = 123456789ull;
  frame.frame_seq = 42ull;
  frame.planes[0] = NveFramePlane{0u, 4u, 1u, 0u};
  frame.planes[1] = NveFramePlane{16u, 4u, 2u, 0u};
  frame.backing_kind = NVE_FRAME_BACKING_CPU_BUFFER;
  frame.lease_ctx = &ctx;
  frame.retain_fn = &test_retain;
  frame.release_fn = &test_release;
  frame.map_cpu_fn = &test_map_cpu;
  frame.unmap_cpu_fn = &test_unmap_cpu;

  frame.retain_fn(frame.lease_ctx);
  NVE_CHECK(ctx.refs.load() == 2);

  NveMappedPlane mapped[NVE_VIDEO_FRAME_MAX_PLANES]{};
  uint32_t count = 0u;
  NVE_CHECK(frame.map_cpu_fn(frame.lease_ctx, mapped, NVE_VIDEO_FRAME_MAX_PLANES, &count));
  NVE_CHECK(count == 2u);
  NVE_CHECK(mapped[0].data[0] == 0xAAu && mapped[0].len == 16u);
  NVE_CHECK(mapped[1].data[0] == 0x55u && mapped[1].len == 8u);
  NVE_CHECK(ctx.maps.load() == 1);

  frame.unmap_cpu_fn(frame.lease_ctx);
  NVE_CHECK(ctx.maps.load() == 0);

  frame.release_fn(frame.lease_ctx);
  frame.release_fn(frame.lease_ctx);
  NVE_CHECK(ctx.refs.load() == 0);
}

void test_generated_table_and_direct_ffi_constants() {
  static_assert(NVE_TABLE_CAMERA_PREVIEW_WORDS == 3u, "slim 3-word CameraPreviewTable");
  static_assert(NVE_TABLE_CAMERA_PREVIEW_STR_WORDS == 0u, "zero string words");
  static_assert(NVE_CAMERA_RESIZE_MODE_COVER == 0u);
  static_assert(NVE_CAMERA_RESIZE_MODE_CONTAIN == 1u);
  static_assert(NVE_CAMERA_RESIZE_MODE_FILL == 2u);
  static_assert(NVE_CAMERA_MIRROR_MODE_AUTO == 0u);
  static_assert(NVE_CAMERA_MIRROR_MODE_NEVER == 1u);
  static_assert(NVE_CAMERA_MIRROR_MODE_ALWAYS == 2u);
  static_assert(NVE_CAMERA_ORIENTATION_LOCK_AUTO == 0u);
  static_assert(NVE_CAMERA_ORIENTATION_LOCK_PORTRAIT_UPSIDE_DOWN == 4u);

  static_assert(NVE_MOD_CAMERA_SERVICE_ID == 0x0019u, "Camera service interface_id = 0x0019");
  static_assert(sizeof(NveHybridCameraCapabilities) == 8u, "8-byte POD CameraCapabilities");

  NveHybridCameraCapabilities caps{};
  caps.has_camera = true;
  caps.supports_photo = true;
  caps.supports_video_recording = true;
  caps.max_concurrent_sessions = 2u;
  NVE_CHECK(caps.has_camera && caps.max_concurrent_sessions == 2u);
}

void assert_bytes_eq(const uint8_t* a, size_t alen, std::span<const uint8_t> b) {
  NVE_CHECK(alen == b.size());
  if (alen > 0u) {
    NVE_CHECK(a != nullptr && std::memcmp(a, b.data(), alen) == 0);
  }
}

void test_c11_cpp20_wire_byte_parity() {
  namespace H = nve::hybrid;
  using nve::host::WireReader;
  using nve::host::WireWriter;

  /* 1. CameraSessionConfig */
  H::CameraSessionConfig cpp_cfg{};
  cpp_cfg.deviceId = "back-wide";
  cpp_cfg.position = H::CameraPosition::Back;
  cpp_cfg.lensKind = H::CameraLensKind::UltraWide;
  cpp_cfg.formatId = 17u;
  cpp_cfg.constraints = {
      H::CameraConstraint{H::CameraConstraintKind::Fps, 1920u, 1080u, 60.0f, true,
                          H::CameraStabilizationMode::Cinematic},
  };
  cpp_cfg.enablePhoto = true;
  cpp_cfg.enableVideo = true;
  cpp_cfg.enableAudio = true;
  cpp_cfg.enableFrameProcessor = false;
  cpp_cfg.targetFps = 60.0f;
  cpp_cfg.zoom = 2.25f;
  cpp_cfg.torch = H::CameraTorchMode::On;
  cpp_cfg.stabilization = H::CameraStabilizationMode::Auto;
  cpp_cfg.active = true;
  cpp_cfg.enableHdr = true;
  cpp_cfg.enableMultiCam = true;
  cpp_cfg.photoQualityPrioritization = H::CameraPhotoQualityPrioritization::Quality;
  cpp_cfg.maxPhotoDimensions = H::CameraDimensions{3024u, 2268u};

  WireWriter cw;
  cpp_cfg.encode_wire(cw);
  NVE_CHECK(cw.ok());

  const NveHybridCameraConstraintView c11_c = {
      NVE_HYBRID_CAMERA_CONSTRAINT_KIND_FPS, 1920u, 1080u, 60.0f, true,
      NVE_HYBRID_CAMERA_STABILIZATION_MODE_CINEMATIC};
  NveHybridCameraSessionConfigEncodeView c11_cfg{};
  c11_cfg.device_id = nve_c11_str_view("back-wide");
  c11_cfg.position = NVE_HYBRID_CAMERA_POSITION_BACK;
  c11_cfg.lens_kind = NVE_HYBRID_CAMERA_LENS_KIND_ULTRA_WIDE;
  c11_cfg.has_format_id = true;
  c11_cfg.format_id = 17u;
  c11_cfg.constraints_ptr = &c11_c;
  c11_cfg.constraints_len = 1u;
  c11_cfg.enable_photo = true;
  c11_cfg.enable_video = true;
  c11_cfg.enable_audio = true;
  c11_cfg.enable_frame_processor = false;
  c11_cfg.target_fps = 60.0f;
  c11_cfg.zoom = 2.25f;
  c11_cfg.torch = NVE_HYBRID_CAMERA_TORCH_MODE_ON;
  c11_cfg.stabilization = NVE_HYBRID_CAMERA_STABILIZATION_MODE_AUTO;
  c11_cfg.active = true;
  c11_cfg.enable_hdr = true;
  c11_cfg.enable_multi_cam = true;
  c11_cfg.photo_quality_prioritization = NVE_HYBRID_CAMERA_PHOTO_QUALITY_PRIORITIZATION_QUALITY;
  c11_cfg.has_max_photo_dimensions = true;
  c11_cfg.max_photo_dimensions = NveHybridCameraDimensionsView{3024u, 2268u};

  NveC11WireWriter w;
  nve_c11_writer_init(&w);
  NVE_CHECK(nve_hybrid_camera_encode_camera_session_config(&w, &c11_cfg));
  assert_bytes_eq(nve_c11_writer_data(&w), nve_c11_writer_len(&w), cw.bytes());

  /* Cross-decode C11 bytes in C++20 */
  WireReader cr(std::span<const uint8_t>(nve_c11_writer_data(&w), nve_c11_writer_len(&w)));
  const auto round_cfg = H::CameraSessionConfig::decode_wire(cr);
  NVE_CHECK(cr.require_end() && round_cfg.deviceId == "back-wide" && round_cfg.formatId == 17u);
  NVE_CHECK(round_cfg.constraints.size() == 1u && round_cfg.constraints[0].targetFps == 60.0f);
  NVE_CHECK(round_cfg.photoQualityPrioritization == H::CameraPhotoQualityPrioritization::Quality);
  NVE_CHECK(round_cfg.maxPhotoDimensions.has_value() &&
            round_cfg.maxPhotoDimensions->width == 3024u &&
            round_cfg.maxPhotoDimensions->height == 2268u);

  /* 2. Vec<CameraDeviceInfo> via list_devices_reply */
  std::vector<uint8_t> sink_out;
  auto sink_fn = [](void* ctx, const uint8_t* ptr, size_t len) {
    auto* v = static_cast<std::vector<uint8_t>*>(ctx);
    v->assign(ptr, ptr + len);
  };
  const float c11_zooms[2] = {2.0f, 6.0f};
  const NveHybridCameraDeviceInfoEncodeView c11_dev = {
      nve_c11_str_view("id-1"), nve_c11_str_view("Rear"), NVE_HYBRID_CAMERA_POSITION_BACK,
      NVE_HYBRID_CAMERA_LENS_KIND_TRIPLE, true, true, true, 0.5f, 15.0f, 1.0f, -3.0f, 3.0f, 90u,
      50.0f, 3200.0f, 100000ull, 500000000ull, true, true, true, c11_zooms, 2u};
  NVE_CHECK(nve_mod_camera_list_devices_reply(sink_fn, &sink_out, &c11_dev, 1u) == NVE_MOD_OK);
  cw.clear();
  cw.put_len(1u);
  H::CameraDeviceInfo cpp_dev{"id-1", "Rear", H::CameraPosition::Back, H::CameraLensKind::Triple,
                              true, true, true, 0.5f, 15.0f, 1.0f, -3.0f, 3.0f, 90u,
                              50.0f, 3200.0f, 100000ull, 500000000ull, true, true, true, {2.0f, 6.0f}};
  cpp_dev.encode_wire(cw);
  assert_bytes_eq(sink_out.data(), sink_out.size(), cw.bytes());

  /* 3. Vec<CameraFormatInfo> via list_formats_reply */
  const NveHybridCameraDimensionsView c11_pdims[2] = {{1920u, 1080u}, {4032u, 3024u}};
  const NveHybridCameraStabilizationMode c11_stabs[2] = {
      NVE_HYBRID_CAMERA_STABILIZATION_MODE_OFF, NVE_HYBRID_CAMERA_STABILIZATION_MODE_AUTO};
  const NveHybridCameraFormatInfoEncodeView c11_fmt = {
      9u, 4032u, 3024u, 3840u, 2160u, 15.0f, 60.0f, true, false, true,
      NVE_HYBRID_CAMERA_PIXEL_FORMAT_KIND_P010, c11_stabs, 2u, c11_pdims, 2u};
  NVE_CHECK(nve_mod_camera_list_formats_reply(sink_fn, &sink_out, &c11_fmt, 1u) == NVE_MOD_OK);
  cw.clear();
  cw.put_len(1u);
  H::CameraFormatInfo cpp_fmt{9u, 4032u, 3024u,
                              3840u, 2160u, 15.0f, 60.0f, true, false, true,
                              H::CameraPixelFormatKind::P010,
                              {H::CameraStabilizationMode::Off, H::CameraStabilizationMode::Auto},
                              {H::CameraDimensions{1920u, 1080u}, H::CameraDimensions{4032u, 3024u}}};
  cpp_fmt.encode_wire(cw);
  assert_bytes_eq(sink_out.data(), sink_out.size(), cw.bytes());

  /* 4. PhotoCaptureOptions, CapturedPhoto, RecordingOptions, RecordedVideo */
  nve_c11_writer_reset(&w);
  NveHybridPhotoCaptureOptionsView c11_popts{
      NVE_HYBRID_CAMERA_FLASH_MODE_ON, 85u, true, true, true, nve_c11_str_view("/tmp/p.jpg"),
      NVE_HYBRID_PHOTO_CAPTURE_FORMAT_RAW_PLUS_JPEG, true};
  NVE_CHECK(nve_hybrid_camera_encode_photo_capture_options(&w, &c11_popts));
  cw.clear();
  H::PhotoCaptureOptions{H::CameraFlashMode::On, 85u, true, true, std::string("/tmp/p.jpg"),
                         H::PhotoCaptureFormat::RawPlusJpeg, true}.encode_wire(cw);
  assert_bytes_eq(nve_c11_writer_data(&w), nve_c11_writer_len(&w), cw.bytes());

  nve_c11_writer_reset(&w);
  NveHybridCapturedPhotoView c11_photo{
      nve_c11_str_view("/tmp/p.jpg"), 100u, 200u, 90u, false, 777ull,
      true, nve_c11_str_view("/tmp/p.dng"), 400.0f, 10000000ull, 1.8f, 24.0f};
  NVE_CHECK(nve_hybrid_camera_encode_captured_photo(&w, &c11_photo));
  cw.clear();
  H::CapturedPhoto{"/tmp/p.jpg", 100u, 200u, 90u, false, 777ull,
                   std::string("/tmp/p.dng"), 400.0f, 10000000ull, 1.8f, 24.0f}.encode_wire(cw);
  assert_bytes_eq(nve_c11_writer_data(&w), nve_c11_writer_len(&w), cw.bytes());

  nve_c11_writer_reset(&w);
  NveHybridRecordingOptionsView c11_ropts{nve_c11_str_view("/tmp/r.mp4"), false, 5000ull, 1000000ull, 8000000u};
  NVE_CHECK(nve_hybrid_camera_encode_recording_options(&w, &c11_ropts));
  cw.clear();
  H::RecordingOptions{"/tmp/r.mp4", false, 5000ull, 1000000ull, 8000000u}.encode_wire(cw);
  assert_bytes_eq(nve_c11_writer_data(&w), nve_c11_writer_len(&w), cw.bytes());

  nve_c11_writer_reset(&w);
  NveHybridRecordedVideoView c11_vid{nve_c11_str_view("/tmp/r.mp4"), 4321ull, 987654ull, 1280u, 720u, true};
  NVE_CHECK(nve_hybrid_camera_encode_recorded_video(&w, &c11_vid));
  cw.clear();
  H::RecordedVideo{"/tmp/r.mp4", 4321ull, 987654ull, 1280u, 720u, true}.encode_wire(cw);
  assert_bytes_eq(nve_c11_writer_data(&w), nve_c11_writer_len(&w), cw.bytes());

  /* 5. All 7 Camera events: C11 push_* vs C++20 CameraHostRegistration::push* */
  std::vector<uint8_t> c11_ev, cpp_ev;
  auto ev_sink_fn = [](void* ctx, NveSurfaceToken, NveHostServiceId, uint32_t, uint32_t,
                       const uint8_t* ptr, size_t len) -> int32_t {
    auto* v = static_cast<std::vector<uint8_t>*>(ctx);
    v->assign(ptr, ptr + len);
    return NVE_MOD_OK;
  };
  NveDirectEventSink s_c11{&c11_ev, ev_sink_fn};
  NveDirectEventSink s_cpp{&cpp_ev, ev_sink_fn};
  NveSurfaceToken tok{1u, 1u};

  NVE_CHECK(nve_mod_camera_push_device_list_changed(s_c11, tok) == NVE_MOD_OK);
  NVE_CHECK(H::CameraHostRegistration::pushDeviceListChanged(s_cpp, tok) == NVE_MOD_OK);
  assert_bytes_eq(c11_ev.data(), c11_ev.size(), cpp_ev);

  NVE_CHECK(nve_mod_camera_push_session_state_changed(s_c11, tok, 3u, NVE_HYBRID_CAMERA_SESSION_STATE_READY) == NVE_MOD_OK);
  NVE_CHECK(H::CameraHostRegistration::pushSessionStateChanged(s_cpp, tok, 3u, H::CameraSessionState::Ready) == NVE_MOD_OK);
  assert_bytes_eq(c11_ev.data(), c11_ev.size(), cpp_ev);

  NVE_CHECK(nve_mod_camera_push_interrupted(s_c11, tok, 3u, NVE_HYBRID_CAMERA_INTERRUPTION_REASON_BACKGROUNDED) == NVE_MOD_OK);
  NVE_CHECK(H::CameraHostRegistration::pushInterrupted(s_cpp, tok, 3u, H::CameraInterruptionReason::Backgrounded) == NVE_MOD_OK);
  assert_bytes_eq(c11_ev.data(), c11_ev.size(), cpp_ev);

  NVE_CHECK(nve_mod_camera_push_thermal_state_changed(s_c11, tok, NVE_HYBRID_CAMERA_THERMAL_STATE_CRITICAL) == NVE_MOD_OK);
  NVE_CHECK(H::CameraHostRegistration::pushThermalStateChanged(s_cpp, tok, H::CameraThermalState::Critical) == NVE_MOD_OK);
  assert_bytes_eq(c11_ev.data(), c11_ev.size(), cpp_ev);

  NVE_CHECK(nve_mod_camera_push_recording_progress(s_c11, tok, 3u, 5555ull, 999999ull) == NVE_MOD_OK);
  NVE_CHECK(H::CameraHostRegistration::pushRecordingProgress(s_cpp, tok, 3u, 5555ull, 999999ull) == NVE_MOD_OK);
  assert_bytes_eq(c11_ev.data(), c11_ev.size(), cpp_ev);

  NVE_CHECK(nve_mod_camera_push_error(s_c11, tok, 3u, 12u, nve_c11_str_view("capture failed")) == NVE_MOD_OK);
  NVE_CHECK(H::CameraHostRegistration::pushError(s_cpp, tok, 3u, 12u, "capture failed") == NVE_MOD_OK);
  assert_bytes_eq(c11_ev.data(), c11_ev.size(), cpp_ev);

  const NveHybridCameraReactionKind c11_rx[2] = {
      NVE_HYBRID_CAMERA_REACTION_KIND_HEART, NVE_HYBRID_CAMERA_REACTION_KIND_CONFETTI};
  NveHybridCameraVideoEffectsStateEncodeView c11_vfx{};
  c11_vfx.center_stage_supported = true;
  c11_vfx.portrait_supported = true;
  c11_vfx.portrait_enabled = true;
  c11_vfx.portrait_aperture = 2.8f;
  c11_vfx.portrait_aperture_min = 2.0f;
  c11_vfx.portrait_aperture_max = 4.0f;
  c11_vfx.studio_light_intensity = 0.75f;
  c11_vfx.background_replacement_url = nve_c11_str_view("file:///tmp/bg.png");
  c11_vfx.reactions_enabled = true;
  c11_vfx.can_perform_reactions = true;
  c11_vfx.can_control_effects_in_app = true;
  c11_vfx.supports_system_effects_ui = true;
  c11_vfx.available_reactions_ptr = c11_rx;
  c11_vfx.available_reactions_len = 2u;
  H::CameraVideoEffectsState cpp_vfx{};
  cpp_vfx.centerStageSupported = true;
  cpp_vfx.portraitSupported = true;
  cpp_vfx.portraitEnabled = true;
  cpp_vfx.portraitAperture = 2.8f;
  cpp_vfx.portraitApertureMin = 2.0f;
  cpp_vfx.portraitApertureMax = 4.0f;
  cpp_vfx.studioLightIntensity = 0.75f;
  cpp_vfx.backgroundReplacementUrl = "file:///tmp/bg.png";
  cpp_vfx.reactionsEnabled = true;
  cpp_vfx.canPerformReactions = true;
  cpp_vfx.canControlEffectsInApp = true;
  cpp_vfx.supportsSystemEffectsUi = true;
  cpp_vfx.availableReactions = {H::CameraReactionKind::Heart, H::CameraReactionKind::Confetti};
  NVE_CHECK(nve_mod_camera_push_video_effects_changed(s_c11, tok, 3u, &c11_vfx) == NVE_MOD_OK);
  NVE_CHECK(H::CameraHostRegistration::pushVideoEffectsChanged(s_cpp, tok, 3u, cpp_vfx) == NVE_MOD_OK);
  assert_bytes_eq(c11_ev.data(), c11_ev.size(), cpp_ev);

  nve_c11_writer_free(&w);
}

class SpyCameraHost final : public nve::hybrid::HybridCameraHost {
 public:
  std::vector<NveSurfaceToken> torn_down;

  nve::hybrid::CameraCapabilities capabilities(NveSurfaceToken) override { return {}; }
  nve::hybrid::CameraPermissionState checkPermission(NveSurfaceToken, bool) override {
    return nve::hybrid::CameraPermissionState::NotDetermined;
  }
  void requestPermission(NveSurfaceToken, uint64_t, bool,
                         std::function<void(int32_t, nve::hybrid::CameraPermissionState)>) override {}
  std::vector<nve::hybrid::CameraDeviceInfo> listDevices(NveSurfaceToken) override { return {}; }
  std::vector<nve::hybrid::CameraFormatInfo> listFormats(NveSurfaceToken,
                                                         std::string_view) override {
    return {};
  }
  void openSession(NveSurfaceToken, uint64_t, const nve::hybrid::CameraSessionConfig&,
                   std::function<void(int32_t, uint32_t)>) override {}
  void configureSession(NveSurfaceToken, uint64_t, uint32_t,
                        const nve::hybrid::CameraSessionConfig&,
                        std::function<void(int32_t)>) override {}
  void setActive(NveSurfaceToken, uint32_t, bool) override {}
  void closeSession(NveSurfaceToken, uint32_t) override {}
  void setZoom(NveSurfaceToken, uint32_t, float) override {}
  void setTorch(NveSurfaceToken, uint32_t, nve::hybrid::CameraTorchMode) override {}
  void focusPoint(NveSurfaceToken, uint32_t, float, float) override {}
  void setExposureBias(NveSurfaceToken, uint32_t, float) override {}
  void rampZoom(NveSurfaceToken, uint32_t, float, float) override {}
  void cancelZoomRamp(NveSurfaceToken, uint32_t) override {}
  void setManualExposure(NveSurfaceToken, uint32_t, float, uint64_t) override {}
  void setWhiteBalance(NveSurfaceToken, uint32_t, nve::hybrid::CameraWhiteBalanceMode, float, float) override {}
  void set3aLock(NveSurfaceToken, uint32_t, bool, bool, bool) override {}
  void takePhoto(NveSurfaceToken, uint64_t, uint32_t, const nve::hybrid::PhotoCaptureOptions&,
                 std::function<void(int32_t, nve::hybrid::CapturedPhoto)>) override {}
  void takeSnapshot(NveSurfaceToken, uint64_t, uint32_t, const nve::hybrid::SnapshotOptions&,
                    std::function<void(int32_t, nve::hybrid::CapturedPhoto)>) override {}
  void startRecording(NveSurfaceToken, uint64_t, uint32_t, const nve::hybrid::RecordingOptions&,
                      std::function<void(int32_t)>) override {}
  void pauseRecording(NveSurfaceToken, uint32_t) override {}
  void resumeRecording(NveSurfaceToken, uint32_t) override {}
  void stopRecording(NveSurfaceToken, uint64_t, uint32_t,
                     std::function<void(int32_t, nve::hybrid::RecordedVideo)>) override {}
  nve::hybrid::CameraVideoEffectsState getVideoEffects(NveSurfaceToken, uint32_t) override {
    return {};
  }
  void setVideoEffectEnabled(NveSurfaceToken, uint32_t, nve::hybrid::CameraVideoEffectKind,
                             bool) override {}
  void setVideoEffectIntensity(NveSurfaceToken, uint32_t, nve::hybrid::CameraVideoEffectKind,
                               float) override {}
  void setBackgroundReplacementUrl(NveSurfaceToken, uint32_t, std::string_view) override {}
  void performReaction(NveSurfaceToken, uint32_t, nve::hybrid::CameraReactionKind) override {}
  void showSystemVideoEffectsUi(NveSurfaceToken) override {}

  void onSurfaceTeardown(NveSurfaceToken surface) noexcept override {
    torn_down.push_back(surface);
  }
};

void test_cpp_host_registration_surface_teardown_roundtrip() {
  SpyCameraHost host;
  nve::hybrid::CameraHostRegistration reg(host);
  const NveModCameraHostOps* ops = reg.ops();
  NVE_CHECK(ops != nullptr);
  NVE_CHECK(ops->reserved == NVE_DIRECT_OPS_FLAG_SURFACE_SCOPED);
  NVE_CHECK(ops->host_ctx == &host);
  NVE_CHECK(ops->on_surface_teardown != nullptr);

  // Invoking the C-ABI slot directly reaches `HybridCameraHost::onSurfaceTeardown`.
  const NveSurfaceToken tok{42u, 7u};
  ops->on_surface_teardown(ops->host_ctx, tok);
  NVE_CHECK(host.torn_down.size() == 1u);
  NVE_CHECK(host.torn_down[0].surface_id == 42u);
  NVE_CHECK(host.torn_down[0].reload_gen == 7u);

  // Non-canonical null surface token is canonicalized to {0, 0}.
  ops->on_surface_teardown(ops->host_ctx, NveSurfaceToken{0u, 99u});
  NVE_CHECK(host.torn_down.size() == 2u);
  NVE_CHECK(host.torn_down[1].surface_id == 0u);
  NVE_CHECK(host.torn_down[1].reload_gen == 0u);

  // Null host_ctx is ignored safely.
  ops->on_surface_teardown(nullptr, tok);
  NVE_CHECK(host.torn_down.size() == 2u);
}

}  // namespace

int main() {
  test_video_frame_abi_and_callbacks();
  test_generated_table_and_direct_ffi_constants();
  test_c11_cpp20_wire_byte_parity();
  test_cpp_host_registration_surface_teardown_roundtrip();
  std::puts("nve_camera_test: ALL PASSED");
  return 0;
}
