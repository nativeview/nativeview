#include <nv/camera/CameraHybridAbi.generated.h>
#include <nv/camera/CameraHybridSpec.generated.hpp>
#include <nv/camera/CameraHybridWire.generated.h>
#include <nv/camera/nv_camera_tables.generated.h>
#include <nv/generated/nv_abi.generated.h>

#include <atomic>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <vector>

#define NV_CHECK(expr)                                                           \
  do {                                                                            \
    if (!(expr)) {                                                                \
      std::fprintf(stderr, "NV_CHECK failed at %s:%d: %s\n", __FILE__, __LINE__, \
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

bool test_map_cpu(void* raw, NvMappedPlane* out_planes, uint32_t max_planes, uint32_t* out_count) {
  auto* ctx = static_cast<TestLeaseCtx*>(raw);
  if (max_planes < 2u || !out_planes || !out_count) return false;
  ctx->maps.fetch_add(1, std::memory_order_relaxed);
  out_planes[0] = NvMappedPlane{ctx->y_plane, sizeof(ctx->y_plane), 4u, 1u, 0u};
  out_planes[1] = NvMappedPlane{ctx->uv_plane, sizeof(ctx->uv_plane), 4u, 2u, 0u};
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

  NvVideoFrame frame{};
  frame.version = NV_VIDEO_FRAME_VERSION;
  frame.plane_count = 2u;
  frame.pixel_format = NV_FRAME_PIXEL_FORMAT_NV12;
  frame.color_space = NV_FRAME_COLOR_SPACE_REC709;
  frame.transfer = NV_FRAME_TRANSFER_SRGB;
  frame.color_range = NV_FRAME_COLOR_RANGE_VIDEO;
  frame.flags = NV_FRAME_FLAG_CPU_MAPPABLE | NV_FRAME_FLAG_MIRRORED;
  frame.width = 4u;
  frame.height = 4u;
  frame.rotation_deg = 90u;
  frame.source_id = 7u;
  frame.timestamp_ns = 123456789ull;
  frame.frame_seq = 42ull;
  frame.planes[0] = NvFramePlane{0u, 4u, 1u, 0u};
  frame.planes[1] = NvFramePlane{16u, 4u, 2u, 0u};
  frame.backing_kind = NV_FRAME_BACKING_CPU_BUFFER;
  frame.lease_ctx = &ctx;
  frame.retain_fn = &test_retain;
  frame.release_fn = &test_release;
  frame.map_cpu_fn = &test_map_cpu;
  frame.unmap_cpu_fn = &test_unmap_cpu;

  frame.retain_fn(frame.lease_ctx);
  NV_CHECK(ctx.refs.load() == 2);

  NvMappedPlane mapped[NV_VIDEO_FRAME_MAX_PLANES]{};
  uint32_t count = 0u;
  NV_CHECK(frame.map_cpu_fn(frame.lease_ctx, mapped, NV_VIDEO_FRAME_MAX_PLANES, &count));
  NV_CHECK(count == 2u);
  NV_CHECK(mapped[0].data[0] == 0xAAu && mapped[0].len == 16u);
  NV_CHECK(mapped[1].data[0] == 0x55u && mapped[1].len == 8u);
  NV_CHECK(ctx.maps.load() == 1);

  frame.unmap_cpu_fn(frame.lease_ctx);
  NV_CHECK(ctx.maps.load() == 0);

  frame.release_fn(frame.lease_ctx);
  frame.release_fn(frame.lease_ctx);
  NV_CHECK(ctx.refs.load() == 0);
}

void test_generated_table_and_direct_ffi_constants() {
  static_assert(NV_TABLE_CAMERA_PREVIEW_WORDS == 9u, "9-word CameraPreviewTable with framing");
  static_assert(NV_TABLE_CAMERA_PREVIEW_STR_WORDS == 0u, "zero string words");
  static_assert(NV_CAMERA_RESIZE_MODE_COVER == 0u);
  static_assert(NV_CAMERA_RESIZE_MODE_CONTAIN == 1u);
  static_assert(NV_CAMERA_RESIZE_MODE_FILL == 2u);
  static_assert(NV_CAMERA_RESIZE_MODE_NONE == 3u);
  static_assert(NV_CAMERA_RESIZE_MODE_SCALE_DOWN == 4u);
  static_assert(NV_CAMERA_MIRROR_MODE_AUTO == 0u);
  static_assert(NV_CAMERA_MIRROR_MODE_NEVER == 1u);
  static_assert(NV_CAMERA_MIRROR_MODE_ALWAYS == 2u);
  static_assert(NV_CAMERA_ORIENTATION_LOCK_AUTO == 0u);
  static_assert(NV_CAMERA_ORIENTATION_LOCK_PORTRAIT_UPSIDE_DOWN == 4u);

  static_assert(NV_MOD_CAMERA_SERVICE_ID >= 0x10000000u, "Camera service ID is in automatic hybrid range");
  static_assert(sizeof(NvHybridCameraCapabilities) == 8u, "8-byte POD CameraCapabilities");

  NvHybridCameraCapabilities caps{};
  caps.has_camera = true;
  caps.supports_photo = true;
  caps.supports_video_recording = true;
  caps.max_concurrent_sessions = 2u;
  NV_CHECK(caps.has_camera && caps.max_concurrent_sessions == 2u);
}

void assert_bytes_eq(const uint8_t* a, size_t alen, std::span<const uint8_t> b) {
  NV_CHECK(alen == b.size());
  if (alen > 0u) {
    NV_CHECK(a != nullptr && std::memcmp(a, b.data(), alen) == 0);
  }
}

void test_c11_cpp20_wire_byte_parity() {
  namespace H = nv::hybrid;
  using nv::host::WireReader;
  using nv::host::WireWriter;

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
  cpp_cfg.barcodeScan = H::BarcodeScanConfig{
      true, {H::BarcodeFormat::Qr, H::BarcodeFormat::Code128}, 250u};

  WireWriter cw;
  cpp_cfg.encode_wire(cw);
  NV_CHECK(cw.ok());

  const NvHybridCameraConstraintView c11_c = {
      NV_HYBRID_CAMERA_CONSTRAINT_KIND_FPS, 1920u, 1080u, 60.0f, true,
      NV_HYBRID_CAMERA_STABILIZATION_MODE_CINEMATIC};
  const NvHybridBarcodeFormat c11_bfmts[2] = {
      NV_HYBRID_BARCODE_FORMAT_QR, NV_HYBRID_BARCODE_FORMAT_CODE128};
  NvHybridCameraSessionConfigEncodeView c11_cfg{};
  c11_cfg.device_id = nv_c11_str_view("back-wide");
  c11_cfg.position = NV_HYBRID_CAMERA_POSITION_BACK;
  c11_cfg.lens_kind = NV_HYBRID_CAMERA_LENS_KIND_ULTRA_WIDE;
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
  c11_cfg.torch = NV_HYBRID_CAMERA_TORCH_MODE_ON;
  c11_cfg.stabilization = NV_HYBRID_CAMERA_STABILIZATION_MODE_AUTO;
  c11_cfg.active = true;
  c11_cfg.enable_hdr = true;
  c11_cfg.enable_multi_cam = true;
  c11_cfg.photo_quality_prioritization = NV_HYBRID_CAMERA_PHOTO_QUALITY_PRIORITIZATION_QUALITY;
  c11_cfg.has_max_photo_dimensions = true;
  c11_cfg.max_photo_dimensions = NvHybridCameraDimensionsView{3024u, 2268u};
  c11_cfg.barcode_scan = NvHybridBarcodeScanConfigEncodeView{true, c11_bfmts, 2u, 250u};

  NvC11WireWriter w;
  nv_c11_writer_init(&w);
  NV_CHECK(nv_hybrid_camera_encode_camera_session_config(&w, &c11_cfg));
  assert_bytes_eq(nv_c11_writer_data(&w), nv_c11_writer_len(&w), cw.bytes());

  /* Cross-decode C11 bytes in C++20 */
  WireReader cr(std::span<const uint8_t>(nv_c11_writer_data(&w), nv_c11_writer_len(&w)));
  const auto round_cfg = H::CameraSessionConfig::decode_wire(cr);
  NV_CHECK(cr.require_end() && round_cfg.deviceId == "back-wide" && round_cfg.formatId == 17u);
  NV_CHECK(round_cfg.constraints.size() == 1u && round_cfg.constraints[0].targetFps == 60.0f);
  NV_CHECK(round_cfg.photoQualityPrioritization == H::CameraPhotoQualityPrioritization::Quality);
  NV_CHECK(round_cfg.maxPhotoDimensions.has_value() &&
            round_cfg.maxPhotoDimensions->width == 3024u &&
            round_cfg.maxPhotoDimensions->height == 2268u);
  NV_CHECK(round_cfg.barcodeScan.enabled && round_cfg.barcodeScan.formats.size() == 2u &&
            round_cfg.barcodeScan.formats[0] == H::BarcodeFormat::Qr &&
            round_cfg.barcodeScan.formats[1] == H::BarcodeFormat::Code128 &&
            round_cfg.barcodeScan.throttleMs == 250u);

  /* 2. Vec<CameraDeviceInfo> via list_devices_reply */
  std::vector<uint8_t> sink_out;
  auto sink_fn = [](void* ctx, const uint8_t* ptr, size_t len) {
    auto* v = static_cast<std::vector<uint8_t>*>(ctx);
    v->assign(ptr, ptr + len);
  };
  const float c11_zooms[2] = {2.0f, 6.0f};
  const NvHybridCameraDeviceInfoEncodeView c11_dev = {
      nv_c11_str_view("id-1"), nv_c11_str_view("Rear"), NV_HYBRID_CAMERA_POSITION_BACK,
      NV_HYBRID_CAMERA_LENS_KIND_TRIPLE, true, true, true, 0.5f, 15.0f, 1.0f, -3.0f, 3.0f, 90u,
      50.0f, 3200.0f, 100000ull, 500000000ull, true, true, true, c11_zooms, 2u};
  NV_CHECK(nv_mod_camera_list_devices_reply(sink_fn, &sink_out, &c11_dev, 1u) == NV_MOD_OK);
  cw.clear();
  cw.put_len(1u);
  H::CameraDeviceInfo cpp_dev{"id-1", "Rear", H::CameraPosition::Back, H::CameraLensKind::Triple,
                              true, true, true, 0.5f, 15.0f, 1.0f, -3.0f, 3.0f, 90u,
                              50.0f, 3200.0f, 100000ull, 500000000ull, true, true, true, {2.0f, 6.0f}};
  cpp_dev.encode_wire(cw);
  assert_bytes_eq(sink_out.data(), sink_out.size(), cw.bytes());

  /* 3. Vec<CameraFormatInfo> via list_formats_reply */
  const NvHybridCameraDimensionsView c11_pdims[2] = {{1920u, 1080u}, {4032u, 3024u}};
  const NvHybridCameraStabilizationMode c11_stabs[2] = {
      NV_HYBRID_CAMERA_STABILIZATION_MODE_OFF, NV_HYBRID_CAMERA_STABILIZATION_MODE_AUTO};
  const NvHybridCameraFormatInfoEncodeView c11_fmt = {
      9u, 4032u, 3024u, 3840u, 2160u, 15.0f, 60.0f, true, false, true,
      NV_HYBRID_CAMERA_PIXEL_FORMAT_KIND_P010, c11_stabs, 2u, c11_pdims, 2u};
  NV_CHECK(nv_mod_camera_list_formats_reply(sink_fn, &sink_out, &c11_fmt, 1u) == NV_MOD_OK);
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
  nv_c11_writer_reset(&w);
  NvHybridPhotoCaptureOptionsView c11_popts{
      NV_HYBRID_CAMERA_FLASH_MODE_ON, 85u, true, true, true, nv_c11_str_view("/tmp/p.jpg"),
      NV_HYBRID_PHOTO_CAPTURE_FORMAT_RAW_PLUS_JPEG, true};
  NV_CHECK(nv_hybrid_camera_encode_photo_capture_options(&w, &c11_popts));
  cw.clear();
  H::PhotoCaptureOptions{H::CameraFlashMode::On, 85u, true, true, std::string("/tmp/p.jpg"),
                         H::PhotoCaptureFormat::RawPlusJpeg, true}.encode_wire(cw);
  assert_bytes_eq(nv_c11_writer_data(&w), nv_c11_writer_len(&w), cw.bytes());

  nv_c11_writer_reset(&w);
  NvHybridCapturedPhotoView c11_photo{
      nv_c11_str_view("/tmp/p.jpg"), 100u, 200u, 90u, false, 777ull,
      true, nv_c11_str_view("/tmp/p.dng"), 400.0f, 10000000ull, 1.8f, 24.0f};
  NV_CHECK(nv_hybrid_camera_encode_captured_photo(&w, &c11_photo));
  cw.clear();
  H::CapturedPhoto{"/tmp/p.jpg", 100u, 200u, 90u, false, 777ull,
                   std::string("/tmp/p.dng"), 400.0f, 10000000ull, 1.8f, 24.0f}.encode_wire(cw);
  assert_bytes_eq(nv_c11_writer_data(&w), nv_c11_writer_len(&w), cw.bytes());

  nv_c11_writer_reset(&w);
  NvHybridRecordingOptionsView c11_ropts{nv_c11_str_view("/tmp/r.mp4"), false, 5000ull, 1000000ull, 8000000u};
  NV_CHECK(nv_hybrid_camera_encode_recording_options(&w, &c11_ropts));
  cw.clear();
  H::RecordingOptions{"/tmp/r.mp4", false, 5000ull, 1000000ull, 8000000u}.encode_wire(cw);
  assert_bytes_eq(nv_c11_writer_data(&w), nv_c11_writer_len(&w), cw.bytes());

  nv_c11_writer_reset(&w);
  NvHybridRecordedVideoView c11_vid{nv_c11_str_view("/tmp/r.mp4"), 4321ull, 987654ull, 1280u, 720u, true};
  NV_CHECK(nv_hybrid_camera_encode_recorded_video(&w, &c11_vid));
  cw.clear();
  H::RecordedVideo{"/tmp/r.mp4", 4321ull, 987654ull, 1280u, 720u, true}.encode_wire(cw);
  assert_bytes_eq(nv_c11_writer_data(&w), nv_c11_writer_len(&w), cw.bytes());

  /* 5. All 7 Camera events: C11 push_* vs C++20 CameraHostRegistration::push* */
  std::vector<uint8_t> c11_ev, cpp_ev;
  auto ev_sink_fn = [](void* ctx, NvSurfaceToken, NvHostServiceId, uint32_t, uint32_t,
                       const uint8_t* ptr, size_t len) -> int32_t {
    auto* v = static_cast<std::vector<uint8_t>*>(ctx);
    v->assign(ptr, ptr + len);
    return NV_MOD_OK;
  };
  NvDirectEventSink s_c11{&c11_ev, ev_sink_fn};
  NvDirectEventSink s_cpp{&cpp_ev, ev_sink_fn};
  NvSurfaceToken tok{1u, 1u};

  NV_CHECK(nv_mod_camera_push_device_list_changed(s_c11, tok) == NV_MOD_OK);
  NV_CHECK(H::CameraHostRegistration::pushDeviceListChanged(s_cpp, tok) == NV_MOD_OK);
  assert_bytes_eq(c11_ev.data(), c11_ev.size(), cpp_ev);

  NV_CHECK(nv_mod_camera_push_session_state_changed(s_c11, tok, 3u, NV_HYBRID_CAMERA_SESSION_STATE_READY) == NV_MOD_OK);
  NV_CHECK(H::CameraHostRegistration::pushSessionStateChanged(s_cpp, tok, 3u, H::CameraSessionState::Ready) == NV_MOD_OK);
  assert_bytes_eq(c11_ev.data(), c11_ev.size(), cpp_ev);

  NV_CHECK(nv_mod_camera_push_interrupted(s_c11, tok, 3u, NV_HYBRID_CAMERA_INTERRUPTION_REASON_BACKGROUNDED) == NV_MOD_OK);
  NV_CHECK(H::CameraHostRegistration::pushInterrupted(s_cpp, tok, 3u, H::CameraInterruptionReason::Backgrounded) == NV_MOD_OK);
  assert_bytes_eq(c11_ev.data(), c11_ev.size(), cpp_ev);

  NV_CHECK(nv_mod_camera_push_thermal_state_changed(s_c11, tok, NV_HYBRID_CAMERA_THERMAL_STATE_CRITICAL) == NV_MOD_OK);
  NV_CHECK(H::CameraHostRegistration::pushThermalStateChanged(s_cpp, tok, H::CameraThermalState::Critical) == NV_MOD_OK);
  assert_bytes_eq(c11_ev.data(), c11_ev.size(), cpp_ev);

  NV_CHECK(nv_mod_camera_push_recording_progress(s_c11, tok, 3u, 5555ull, 999999ull) == NV_MOD_OK);
  NV_CHECK(H::CameraHostRegistration::pushRecordingProgress(s_cpp, tok, 3u, 5555ull, 999999ull) == NV_MOD_OK);
  assert_bytes_eq(c11_ev.data(), c11_ev.size(), cpp_ev);

  NV_CHECK(nv_mod_camera_push_error(s_c11, tok, 3u, 12u, nv_c11_str_view("capture failed")) == NV_MOD_OK);
  NV_CHECK(H::CameraHostRegistration::pushError(s_cpp, tok, 3u, 12u, "capture failed") == NV_MOD_OK);
  assert_bytes_eq(c11_ev.data(), c11_ev.size(), cpp_ev);

  const NvHybridCameraReactionKind c11_rx[2] = {
      NV_HYBRID_CAMERA_REACTION_KIND_HEART, NV_HYBRID_CAMERA_REACTION_KIND_CONFETTI};
  NvHybridCameraVideoEffectsStateEncodeView c11_vfx{};
  c11_vfx.center_stage_supported = true;
  c11_vfx.portrait_supported = true;
  c11_vfx.portrait_enabled = true;
  c11_vfx.portrait_aperture = 2.8f;
  c11_vfx.portrait_aperture_min = 2.0f;
  c11_vfx.portrait_aperture_max = 4.0f;
  c11_vfx.studio_light_intensity = 0.75f;
  c11_vfx.background_replacement_url = nv_c11_str_view("file:///tmp/bg.png");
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
  NV_CHECK(nv_mod_camera_push_video_effects_changed(s_c11, tok, 3u, &c11_vfx) == NV_MOD_OK);
  NV_CHECK(H::CameraHostRegistration::pushVideoEffectsChanged(s_cpp, tok, 3u, cpp_vfx) == NV_MOD_OK);
  assert_bytes_eq(c11_ev.data(), c11_ev.size(), cpp_ev);

  nv_c11_writer_free(&w);
}

class SpyCameraHost final : public nv::hybrid::CameraProvider {
 public:
  std::vector<NvSurfaceToken> torn_down;

  nv::hybrid::CameraCapabilities capabilities(NvSurfaceToken) override { return {}; }
  nv::hybrid::CameraPermissionState checkPermission(NvSurfaceToken, bool) override {
    return nv::hybrid::CameraPermissionState::NotDetermined;
  }
  void requestPermission(NvSurfaceToken, uint64_t, bool,
                         std::function<void(int32_t, nv::hybrid::CameraPermissionState)>) override {}
  std::vector<nv::hybrid::CameraDeviceInfo> listDevices(NvSurfaceToken) override { return {}; }
  std::vector<nv::hybrid::CameraFormatInfo> listFormats(NvSurfaceToken,
                                                         std::string_view) override {
    return {};
  }
  void openSession(NvSurfaceToken, uint64_t, const nv::hybrid::CameraSessionConfig&,
                   std::function<void(int32_t, uint32_t)>) override {}
  void configureSession(NvSurfaceToken, uint64_t, uint32_t,
                        const nv::hybrid::CameraSessionConfig&,
                        std::function<void(int32_t)>) override {}
  void setActive(NvSurfaceToken, uint32_t, bool) override {}
  void closeSession(NvSurfaceToken, uint32_t) override {}
  void setZoom(NvSurfaceToken, uint32_t, float) override {}
  void setTorch(NvSurfaceToken, uint32_t, nv::hybrid::CameraTorchMode) override {}
  void focusPoint(NvSurfaceToken, uint32_t, float, float) override {}
  void setExposureBias(NvSurfaceToken, uint32_t, float) override {}
  void rampZoom(NvSurfaceToken, uint32_t, float, float) override {}
  void cancelZoomRamp(NvSurfaceToken, uint32_t) override {}
  void setManualExposure(NvSurfaceToken, uint32_t, float, uint64_t) override {}
  void setWhiteBalance(NvSurfaceToken, uint32_t, nv::hybrid::CameraWhiteBalanceMode, float, float) override {}
  void set3aLock(NvSurfaceToken, uint32_t, bool, bool, bool) override {}
  void takePhoto(NvSurfaceToken, uint64_t, uint32_t, const nv::hybrid::PhotoCaptureOptions&,
                 std::function<void(int32_t, nv::hybrid::CapturedPhoto)>) override {}
  void takeSnapshot(NvSurfaceToken, uint64_t, uint32_t, const nv::hybrid::SnapshotOptions&,
                    std::function<void(int32_t, nv::hybrid::CapturedPhoto)>) override {}
  void startRecording(NvSurfaceToken, uint64_t, uint32_t, const nv::hybrid::RecordingOptions&,
                      std::function<void(int32_t)>) override {}
  void pauseRecording(NvSurfaceToken, uint32_t) override {}
  void resumeRecording(NvSurfaceToken, uint32_t) override {}
  void stopRecording(NvSurfaceToken, uint64_t, uint32_t,
                     std::function<void(int32_t, nv::hybrid::RecordedVideo)>) override {}
  nv::hybrid::CameraVideoEffectsState getVideoEffects(NvSurfaceToken, uint32_t) override {
    return {};
  }
  void setVideoEffectEnabled(NvSurfaceToken, uint32_t, nv::hybrid::CameraVideoEffectKind,
                             bool) override {}
  void setVideoEffectIntensity(NvSurfaceToken, uint32_t, nv::hybrid::CameraVideoEffectKind,
                               float) override {}
  void setBackgroundReplacementUrl(NvSurfaceToken, uint32_t, std::string_view) override {}
  void performReaction(NvSurfaceToken, uint32_t, nv::hybrid::CameraReactionKind) override {}
  void showSystemVideoEffectsUi(NvSurfaceToken) override {}

  void onSurfaceTeardown(NvSurfaceToken surface) noexcept override {
    torn_down.push_back(surface);
  }
};

void test_cpp_host_registration_surface_teardown_roundtrip() {
  SpyCameraHost host;
  nv::hybrid::CameraHostRegistration reg(host);
  const NvModCameraHostOps* ops = reg.ops();
  NV_CHECK(ops != nullptr);
  NV_CHECK(ops->reserved == NV_DIRECT_OPS_FLAG_SURFACE_SCOPED);
  NV_CHECK(ops->host_ctx == &host);
  NV_CHECK(ops->on_surface_teardown != nullptr);

  // Invoking the C-ABI slot directly reaches `CameraProvider::onSurfaceTeardown`.
  const NvSurfaceToken tok{42u, 7u};
  ops->on_surface_teardown(ops->host_ctx, tok);
  NV_CHECK(host.torn_down.size() == 1u);
  NV_CHECK(host.torn_down[0].surface_id == 42u);
  NV_CHECK(host.torn_down[0].reload_gen == 7u);

  // Non-canonical null surface token is canonicalized to {0, 0}.
  ops->on_surface_teardown(ops->host_ctx, NvSurfaceToken{0u, 99u});
  NV_CHECK(host.torn_down.size() == 2u);
  NV_CHECK(host.torn_down[1].surface_id == 0u);
  NV_CHECK(host.torn_down[1].reload_gen == 0u);

  // Null host_ctx is ignored safely.
  ops->on_surface_teardown(nullptr, tok);
  NV_CHECK(host.torn_down.size() == 2u);
}

}  // namespace

int main() {
  test_video_frame_abi_and_callbacks();
  test_generated_table_and_direct_ffi_constants();
  test_c11_cpp20_wire_byte_parity();
  test_cpp_host_registration_surface_teardown_roundtrip();
  std::puts("nv_camera_test: ALL PASSED");
  return 0;
}
