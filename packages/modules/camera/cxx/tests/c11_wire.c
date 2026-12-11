#include <nv/camera/CameraHybridWire.generated.h>

#include <math.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define CHECK(expr)                                                               \
  do {                                                                            \
    if (!(expr)) {                                                                \
      fprintf(stderr, "CHECK failed at %s:%d: %s\n", __FILE__, __LINE__, #expr);  \
      abort();                                                                    \
    }                                                                             \
  } while (0)

typedef struct CapturedBuf {
  uint8_t* data;
  size_t len;
  int32_t status;
  uint64_t req_id;
  uint32_t event_id;
  uint32_t flags;
  uint32_t calls;
} CapturedBuf;

static void reset_buf(CapturedBuf* b) {
  free(b->data);
  memset(b, 0, sizeof(*b));
}

static void sink_capture(void* ctx, const uint8_t* ptr, size_t len) {
  CapturedBuf* b = (CapturedBuf*)ctx;
  b->calls += 1u;
  free(b->data);
  b->data = NULL;
  b->len = len;
  if (len > 0u) {
    CHECK(ptr != NULL);
    b->data = (uint8_t*)malloc(len);
    CHECK(b->data != NULL);
    memcpy(b->data, ptr, len);
  }
}

static void async_capture(void* ctx, uint64_t req_id, int32_t status, const uint8_t* ptr, size_t len) {
  CapturedBuf* b = (CapturedBuf*)ctx;
  b->calls += 1u;
  b->req_id = req_id;
  b->status = status;
  free(b->data);
  b->data = NULL;
  b->len = len;
  if (len > 0u) {
    CHECK(ptr != NULL);
    b->data = (uint8_t*)malloc(len);
    CHECK(b->data != NULL);
    memcpy(b->data, ptr, len);
  }
}

static int32_t event_capture(
    void* ctx,
    NvSurfaceToken target,
    NvHostServiceId service_id,
    uint32_t event_id,
    uint32_t flags,
    const uint8_t* ptr,
    size_t len) {
  (void)target;
  CHECK(service_id == NV_MOD_CAMERA_SERVICE_ID);
  CapturedBuf* b = (CapturedBuf*)ctx;
  b->calls += 1u;
  b->event_id = event_id;
  b->flags = flags;
  free(b->data);
  b->data = NULL;
  b->len = len;
  if (len > 0u) {
    CHECK(ptr != NULL);
    b->data = (uint8_t*)malloc(len);
    CHECK(b->data != NULL);
    memcpy(b->data, ptr, len);
  }
  return NV_MOD_OK;
}

static bool str_eq(NvC11StrView s, const char* expected) {
  const size_t n = strlen(expected);
  return s.len == n && (n == 0u || (s.ptr != NULL && memcmp(s.ptr, expected, n) == 0));
}

static void test_structs_roundtrip(void) {
  NvC11WireWriter w;
  nv_c11_writer_init(&w);

  /* CameraCapabilities POD alias */
  NvHybridCameraCapabilities caps = {true, true, true, false, true, true, false, 3u};
  CHECK(nv_hybrid_camera_encode_camera_capabilities(&w, &caps));
  CHECK(!w.heap);
  NvHybridCameraCapabilitiesView caps_out;
  CHECK(nv_hybrid_camera_decode_camera_capabilities_exact(
      nv_c11_writer_data(&w), nv_c11_writer_len(&w), &caps_out));
  CHECK(caps_out.has_camera && caps_out.supports_hdr && !caps_out.supports_raw);
  CHECK(caps_out.max_concurrent_sessions == 3u);

  /* CameraSessionConfig with constraints + Some(format_id) */
  nv_c11_writer_reset(&w);
  const NvHybridCameraConstraintView constraints[2] = {
      {NV_HYBRID_CAMERA_CONSTRAINT_KIND_VIDEO_RESOLUTION, 1920u, 1080u, 60.0f, true,
       NV_HYBRID_CAMERA_STABILIZATION_MODE_CINEMATIC},
      {NV_HYBRID_CAMERA_CONSTRAINT_KIND_LOW_LIGHT_BOOST, 0u, 0u, 30.0f, false,
       NV_HYBRID_CAMERA_STABILIZATION_MODE_OFF},
  };
  NvHybridCameraSessionConfigEncodeView cfg = {0};
  cfg.device_id = nv_c11_str_view("cam-back-wide-\xC3\xA9");
  cfg.position = NV_HYBRID_CAMERA_POSITION_BACK;
  cfg.lens_kind = NV_HYBRID_CAMERA_LENS_KIND_WIDE;
  cfg.has_format_id = true;
  cfg.format_id = 42u;
  cfg.constraints_ptr = constraints;
  cfg.constraints_len = 2u;
  cfg.enable_photo = true;
  cfg.enable_video = true;
  cfg.enable_audio = false;
  cfg.enable_frame_processor = true;
  cfg.target_fps = 60.0f;
  cfg.zoom = 1.5f;
  cfg.torch = NV_HYBRID_CAMERA_TORCH_MODE_AUTO;
  cfg.stabilization = NV_HYBRID_CAMERA_STABILIZATION_MODE_STANDARD;
  cfg.active = true;
  cfg.enable_hdr = true;
  cfg.enable_multi_cam = true;
  cfg.photo_quality_prioritization = NV_HYBRID_CAMERA_PHOTO_QUALITY_PRIORITIZATION_SPEED;
  cfg.has_max_photo_dimensions = true;
  cfg.max_photo_dimensions = (NvHybridCameraDimensionsView){3024u, 2268u};
  const NvHybridBarcodeFormat bfmts[2] = {
      NV_HYBRID_BARCODE_FORMAT_QR, NV_HYBRID_BARCODE_FORMAT_PDF417};
  cfg.barcode_scan = (NvHybridBarcodeScanConfigEncodeView){true, bfmts, 2u, 250u};
  CHECK(nv_hybrid_camera_encode_camera_session_config(&w, &cfg));
  CHECK(!w.heap);

  NvHybridCameraSessionConfigDecodeView cfg_out;
  CHECK(nv_hybrid_camera_decode_camera_session_config_exact(
      nv_c11_writer_data(&w), nv_c11_writer_len(&w), &cfg_out));
  CHECK(str_eq(cfg_out.device_id, "cam-back-wide-\xC3\xA9"));
  CHECK(cfg_out.has_format_id && cfg_out.format_id == 42u);
  CHECK(cfg_out.enable_photo && cfg_out.enable_video && !cfg_out.enable_audio);
  CHECK(cfg_out.enable_frame_processor && cfg_out.active);
  CHECK(cfg_out.enable_hdr && cfg_out.enable_multi_cam);
  CHECK(cfg_out.target_fps == 60.0f && cfg_out.zoom == 1.5f);
  CHECK(cfg_out.torch == NV_HYBRID_CAMERA_TORCH_MODE_AUTO);
  CHECK(cfg_out.stabilization == NV_HYBRID_CAMERA_STABILIZATION_MODE_STANDARD);
  CHECK(cfg_out.photo_quality_prioritization == NV_HYBRID_CAMERA_PHOTO_QUALITY_PRIORITIZATION_SPEED);
  CHECK(cfg_out.has_max_photo_dimensions && cfg_out.max_photo_dimensions.width == 3024u &&
        cfg_out.max_photo_dimensions.height == 2268u);
  CHECK(cfg_out.barcode_scan.enabled && cfg_out.barcode_scan.throttle_ms == 250u);
  NvC11WireReader bfr;
  uint32_t bf_count = 0u;
  CHECK(nv_hybrid_camera_barcode_scan_config_formats_iter_init(&cfg_out.barcode_scan, &bfr, &bf_count));
  CHECK(bf_count == 2u);
  NvHybridBarcodeFormat bf0 = 0u, bf1 = 0u;
  CHECK(nv_hybrid_camera_barcode_scan_config_formats_iter_next(&bfr, &bf0) &&
        bf0 == NV_HYBRID_BARCODE_FORMAT_QR);
  CHECK(nv_hybrid_camera_barcode_scan_config_formats_iter_next(&bfr, &bf1) &&
        bf1 == NV_HYBRID_BARCODE_FORMAT_PDF417);
  CHECK(nv_c11_reader_finish(&bfr));

  NvC11WireReader cr;
  uint32_t c_count = 0u;
  CHECK(nv_hybrid_camera_camera_session_config_constraints_iter_init(&cfg_out, &cr, &c_count));
  CHECK(c_count == 2u);
  NvHybridCameraConstraintView c0, c1;
  CHECK(nv_hybrid_camera_camera_session_config_constraints_iter_next(&cr, &c0));
  CHECK(nv_hybrid_camera_decode_camera_constraint(&cr, &c1));
  CHECK(nv_c11_reader_finish(&cr));
  CHECK(c0.kind == NV_HYBRID_CAMERA_CONSTRAINT_KIND_VIDEO_RESOLUTION && c0.target_width == 1920u);
  CHECK(c1.kind == NV_HYBRID_CAMERA_CONSTRAINT_KIND_LOW_LIGHT_BOOST && !c1.target_bool);

  /* BarcodeDetected wire round-trip */
  nv_c11_writer_reset(&w);
  NvHybridBarcodeDetectedView bd = {
      7u, NV_HYBRID_BARCODE_FORMAT_QR, nv_c11_str_view("https://nativeview.org/docs/modules/camera"),
      0.1f, 0.2f, 0.5f, 0.4f};
  CHECK(nv_hybrid_camera_encode_barcode_detected(&w, &bd));
  NvHybridBarcodeDetectedView bd_out;
  CHECK(nv_hybrid_camera_decode_barcode_detected_exact(
      nv_c11_writer_data(&w), nv_c11_writer_len(&w), &bd_out));
  CHECK(bd_out.session_id == 7u && bd_out.format == NV_HYBRID_BARCODE_FORMAT_QR &&
        str_eq(bd_out.value, "https://nativeview.org/docs/modules/camera") &&
        bd_out.x == 0.1f && bd_out.y == 0.2f && bd_out.width == 0.5f && bd_out.height == 0.4f);

  /* PhotoCaptureOptions with None output_path and Some output_path */
  nv_c11_writer_reset(&w);
  NvHybridPhotoCaptureOptionsView popts = {
      NV_HYBRID_CAMERA_FLASH_MODE_AUTO, 92u, true, false, false, {NULL, 0u},
      NV_HYBRID_PHOTO_CAPTURE_FORMAT_HEIF, true};
  CHECK(nv_hybrid_camera_encode_photo_capture_options(&w, &popts));
  NvHybridPhotoCaptureOptionsView popts_out;
  CHECK(nv_hybrid_camera_decode_photo_capture_options_exact(
      nv_c11_writer_data(&w), nv_c11_writer_len(&w), &popts_out));
  CHECK(!popts_out.has_output_path && popts_out.quality == 92u && popts_out.enable_hdr);
  CHECK(popts_out.format == NV_HYBRID_PHOTO_CAPTURE_FORMAT_HEIF && popts_out.preserve_exif);

  nv_c11_writer_reset(&w);
  popts.has_output_path = true;
  popts.output_path = nv_c11_str_view("/tmp/shot.jpg");
  popts.format = NV_HYBRID_PHOTO_CAPTURE_FORMAT_RAW_PLUS_JPEG;
  popts.preserve_exif = false;
  CHECK(nv_hybrid_camera_encode_photo_capture_options(&w, &popts));
  CHECK(nv_hybrid_camera_decode_photo_capture_options_exact(
      nv_c11_writer_data(&w), nv_c11_writer_len(&w), &popts_out));
  CHECK(popts_out.has_output_path && str_eq(popts_out.output_path, "/tmp/shot.jpg"));
  CHECK(popts_out.format == NV_HYBRID_PHOTO_CAPTURE_FORMAT_RAW_PLUS_JPEG && !popts_out.preserve_exif);

  /* New POD enums: CameraWhiteBalanceMode & PhotoCaptureFormat */
  CHECK(nv_hybrid_camera_is_valid_camera_white_balance_mode(NV_HYBRID_CAMERA_WHITE_BALANCE_MODE_AUTO));
  CHECK(nv_hybrid_camera_is_valid_camera_white_balance_mode(NV_HYBRID_CAMERA_WHITE_BALANCE_MODE_MANUAL));
  CHECK(nv_hybrid_camera_is_valid_camera_white_balance_mode(NV_HYBRID_CAMERA_WHITE_BALANCE_MODE_LOCKED));
  CHECK(!nv_hybrid_camera_is_valid_camera_white_balance_mode(3u));
  CHECK(nv_hybrid_camera_is_valid_photo_capture_format(NV_HYBRID_PHOTO_CAPTURE_FORMAT_APPLE_PRO_RAW));
  CHECK(!nv_hybrid_camera_is_valid_photo_capture_format(5u));
  CHECK(nv_hybrid_camera_is_valid_camera_photo_quality_prioritization(NV_HYBRID_CAMERA_PHOTO_QUALITY_PRIORITIZATION_BALANCED));
  CHECK(nv_hybrid_camera_is_valid_camera_photo_quality_prioritization(NV_HYBRID_CAMERA_PHOTO_QUALITY_PRIORITIZATION_QUALITY));
  CHECK(!nv_hybrid_camera_is_valid_camera_photo_quality_prioritization(3u));

  /* RecordingOptions */
  nv_c11_writer_reset(&w);
  NvHybridRecordingOptionsView ropts = {
      nv_c11_str_view("/tmp/clip.mp4"), true, 60000ull, 50000000ull, 12000000u};
  CHECK(nv_hybrid_camera_encode_recording_options(&w, &ropts));
  NvHybridRecordingOptionsView ropts_out;
  CHECK(nv_hybrid_camera_decode_recording_options_exact(
      nv_c11_writer_data(&w), nv_c11_writer_len(&w), &ropts_out));
  CHECK(str_eq(ropts_out.output_path, "/tmp/clip.mp4") && ropts_out.video_bitrate_bps == 12000000u);

  nv_c11_writer_free(&w);
}

static void test_host_helpers_and_events(void) {
  CapturedBuf cap = {0};

  /* list_devices_reply */
  const float switch_zooms[2] = {2.0f, 6.0f};
  const NvHybridCameraDeviceInfoEncodeView devs[2] = {
      {nv_c11_str_view("dev-0"), nv_c11_str_view("Wide"), NV_HYBRID_CAMERA_POSITION_BACK,
       NV_HYBRID_CAMERA_LENS_KIND_WIDE, true, true, false, 1.0f, 10.0f, 1.0f, -2.0f, 2.0f, 90u,
       50.0f, 3200.0f, 100000ull, 500000000ull, true, true, true, switch_zooms, 2u},
      {nv_c11_str_view("dev-1"), nv_c11_str_view("TrueDepth"), NV_HYBRID_CAMERA_POSITION_FRONT,
       NV_HYBRID_CAMERA_LENS_KIND_TRUE_DEPTH, false, false, true, 0.5f, 4.0f, 1.0f, -1.5f, 1.5f, 270u,
       100.0f, 1600.0f, 500000ull, 250000000ull, false, false, false, NULL, 0u},
  };
  CHECK(nv_mod_camera_list_devices_reply(&sink_capture, &cap, devs, 2u) == NV_MOD_OK);
  CHECK(cap.calls == 1u && cap.len > 0u);
  NvC11WireReader r;
  uint32_t cnt = 0u;
  CHECK(nv_c11_reader_init(&r, cap.data, cap.len));
  CHECK(nv_c11_reader_read_len(&r, NV_C11_WIRE_MAX_ITEMS, 1u, &cnt) && cnt == 2u);
  NvHybridCameraDeviceInfoDecodeView d0, d1;
  CHECK(nv_hybrid_camera_decode_camera_device_info(&r, &d0));
  CHECK(nv_hybrid_camera_decode_camera_device_info(&r, &d1));
  CHECK(nv_c11_reader_finish(&r));
  CHECK(str_eq(d0.id, "dev-0") && d0.sensor_orientation_deg == 90u && d0.supports_manual_3a &&
        d0.supports_raw && d0.min_iso == 50.0f);
  CHECK(str_eq(d1.name, "TrueDepth") && d1.is_multi_cam && !d1.supports_wb_gains && !d1.supports_raw);
  NvC11WireReader zr;
  uint32_t zc = 0u;
  CHECK(nv_hybrid_camera_camera_device_info_virtual_switch_over_zoom_factors_iter_init(&d0, &zr, &zc) && zc == 2u);
  float z0 = 0.0f, z1 = 0.0f;
  CHECK(nv_hybrid_camera_camera_device_info_virtual_switch_over_zoom_factors_iter_next(&zr, &z0) && z0 == 2.0f);
  CHECK(nv_hybrid_camera_camera_device_info_virtual_switch_over_zoom_factors_iter_next(&zr, &z1) && z1 == 6.0f);
  CHECK(nv_c11_reader_finish(&zr));

  /* list_formats_reply */
  const NvHybridCameraDimensionsView photo_dims[2] = {{1920u, 1080u}, {4032u, 3024u}};
  const NvHybridCameraStabilizationMode stabs[2] = {
      NV_HYBRID_CAMERA_STABILIZATION_MODE_STANDARD,
      NV_HYBRID_CAMERA_STABILIZATION_MODE_CINEMATIC,
  };
  const NvHybridCameraFormatInfoEncodeView fmts[1] = {
      {7u, 4032u, 3024u, 3840u, 2160u, 24.0f, 60.0f, true, true, false,
       NV_HYBRID_CAMERA_PIXEL_FORMAT_KIND_NV12, stabs, 2u, photo_dims, 2u},
  };
  CHECK(nv_mod_camera_list_formats_reply(&sink_capture, &cap, fmts, 1u) == NV_MOD_OK);
  CHECK(nv_c11_reader_init(&r, cap.data, cap.len));
  CHECK(nv_c11_reader_read_len(&r, NV_C11_WIRE_MAX_ITEMS, 1u, &cnt) && cnt == 1u);
  NvHybridCameraFormatInfoDecodeView f0;
  CHECK(nv_hybrid_camera_decode_camera_format_info(&r, &f0));
  CHECK(nv_c11_reader_finish(&r));
  CHECK(f0.format_id == 7u && f0.pixel_format == NV_HYBRID_CAMERA_PIXEL_FORMAT_KIND_NV12);
  NvC11WireReader pdr;
  uint32_t pdc = 0u;
  CHECK(nv_hybrid_camera_camera_format_info_supported_photo_dimensions_iter_init(&f0, &pdr, &pdc) && pdc == 2u);
  NvHybridCameraDimensionsView pd0 = {0}, pd1 = {0};
  CHECK(nv_hybrid_camera_camera_format_info_supported_photo_dimensions_iter_next(&pdr, &pd0) && pd0.width == 1920u);
  CHECK(nv_hybrid_camera_camera_format_info_supported_photo_dimensions_iter_next(&pdr, &pd1) && pd1.width == 4032u);
  CHECK(nv_c11_reader_finish(&pdr));
  NvC11WireReader sr;
  uint32_t sc = 0u;
  CHECK(nv_hybrid_camera_camera_format_info_supported_stabilization_iter_init(&f0, &sr, &sc));
  CHECK(sc == 2u);
  NvHybridCameraStabilizationMode s0 = 0u, s1 = 0u;
  CHECK(nv_hybrid_camera_camera_format_info_supported_stabilization_iter_next(&sr, &s0));
  CHECK(nv_hybrid_camera_camera_format_info_supported_stabilization_iter_next(&sr, &s1));
  CHECK(nv_c11_reader_finish(&sr));
  CHECK(s0 == NV_HYBRID_CAMERA_STABILIZATION_MODE_STANDARD);
  CHECK(s1 == NV_HYBRID_CAMERA_STABILIZATION_MODE_CINEMATIC);

  /* Async completions */
  nv_mod_camera_open_session_complete_ok(&async_capture, &cap, 101ull, 55u);
  CHECK(cap.status == NV_MOD_OK && cap.req_id == 101ull && cap.len == 4u);
  uint32_t sid = 0u;
  CHECK(nv_c11_reader_init(&r, cap.data, cap.len) && nv_c11_reader_read_u32(&r, &sid) && sid == 55u);

  NvHybridCapturedPhotoView photo = {
      nv_c11_str_view("/tmp/a.jpg"), 4032u, 3024u, 90u, true, 999ull,
      true, nv_c11_str_view("/tmp/a.dng"), 200.0f, 8333333ull, 1.8f, 26.0f};
  nv_mod_camera_take_photo_complete_ok(&async_capture, &cap, 102ull, &photo);
  CHECK(cap.status == NV_MOD_OK && cap.req_id == 102ull);
  NvHybridCapturedPhotoView photo_out;
  CHECK(nv_hybrid_camera_decode_captured_photo_exact(cap.data, cap.len, &photo_out));
  CHECK(str_eq(photo_out.file_path, "/tmp/a.jpg") && photo_out.timestamp_ns == 999ull);
  CHECK(photo_out.has_raw_file_path && str_eq(photo_out.raw_file_path, "/tmp/a.dng"));
  CHECK(photo_out.iso == 200.0f && photo_out.exposure_duration_ns == 8333333ull);
  CHECK(photo_out.aperture_f_number == 1.8f && photo_out.focal_length_mm == 26.0f);

  NvHybridRecordedVideoView vid = {nv_c11_str_view("/tmp/v.mp4"), 3500ull, 4096000ull, 1920u, 1080u, true};
  nv_mod_camera_stop_recording_complete_ok(&async_capture, &cap, 103ull, &vid);
  CHECK(cap.status == NV_MOD_OK && cap.req_id == 103ull);
  NvHybridRecordedVideoView vid_out;
  CHECK(nv_hybrid_camera_decode_recorded_video_exact(cap.data, cap.len, &vid_out));
  CHECK(str_eq(vid_out.file_path, "/tmp/v.mp4") && vid_out.bytes_written == 4096000ull);

  /* All 6 events */
  NvDirectEventSink sink = {&cap, &event_capture};
  NvSurfaceToken tok = {1u, 2u};
  CHECK(nv_mod_camera_push_device_list_changed(sink, tok) == NV_MOD_OK && cap.len == 0u);
  CHECK(nv_mod_camera_push_session_state_changed(sink, tok, 7u, NV_HYBRID_CAMERA_SESSION_STATE_ACTIVE) == NV_MOD_OK && cap.len == 5u);
  CHECK(nv_mod_camera_push_interrupted(sink, tok, 7u, NV_HYBRID_CAMERA_INTERRUPTION_REASON_SYSTEM_PRESSURE) == NV_MOD_OK && cap.len == 5u);
  CHECK(nv_mod_camera_push_thermal_state_changed(sink, tok, NV_HYBRID_CAMERA_THERMAL_STATE_SERIOUS) == NV_MOD_OK && cap.len == 1u);
  CHECK(nv_mod_camera_push_recording_progress(sink, tok, 7u, 1234ull, 56789ull) == NV_MOD_OK && cap.len == 20u);
  CHECK(nv_mod_camera_push_error(sink, tok, 7u, 404u, nv_c11_str_view("sensor lost")) == NV_MOD_OK);
  CHECK(cap.len == 4u + 4u + 4u + 11u);

  /* Streaming writer reply & async completion + init_host_ops */
  NvC11WireWriter sw;
  nv_c11_writer_init(&sw);
  CHECK(nv_c11_writer_write_len_max(&sw, 2u, NV_C11_WIRE_MAX_ITEMS));
  CHECK(nv_hybrid_camera_encode_camera_format_info(&sw, &fmts[0]));
  CHECK(nv_hybrid_camera_encode_camera_format_info(&sw, &fmts[0]));
  CHECK(nv_mod_camera_list_formats_reply_writer(&sink_capture, &cap, &sw) == NV_MOD_OK);
  CHECK(nv_c11_reader_init(&r, cap.data, cap.len));
  CHECK(nv_c11_reader_read_len(&r, NV_C11_WIRE_MAX_ITEMS, 1u, &cnt) && cnt == 2u);
  CHECK(nv_hybrid_camera_decode_camera_format_info(&r, &f0));
  CHECK(nv_hybrid_camera_decode_camera_format_info(&r, &f0));
  CHECK(nv_c11_reader_finish(&r));
  sw.failed = true;
  CHECK(nv_c11_writer_data(&sw) == NULL && nv_c11_writer_len(&sw) == 0u);
  CHECK(nv_mod_camera_list_formats_reply_writer(&sink_capture, &cap, &sw) == NV_MOD_CODEC);
  nv_c11_writer_reset(&sw);
  CHECK(nv_hybrid_camera_encode_captured_photo(&sw, &photo));
  nv_mod_camera_take_photo_complete_ok_writer(&async_capture, &cap, 104ull, &sw);
  CHECK(cap.status == NV_MOD_OK && cap.req_id == 104ull);
  CHECK(nv_hybrid_camera_decode_captured_photo_exact(cap.data, cap.len, &photo_out));
  CHECK(str_eq(photo_out.file_path, "/tmp/a.jpg"));
  sw.failed = true;
  nv_mod_camera_take_photo_complete_ok_writer(&async_capture, &cap, 105ull, &sw);
  CHECK(cap.status == NV_MOD_CODEC && cap.req_id == 105ull && cap.len == 0u);
  nv_c11_writer_free(&sw);

  NvModCameraHostOps ops;
  memset(&ops, 0xA5, sizeof(ops));
  nv_mod_camera_init_host_ops(&ops, &cap);
  CHECK(ops.abi_version == NV_DIRECT_ABI_VERSION);
  CHECK(ops.struct_size == (uint32_t)sizeof(ops));
  CHECK(ops.interface_id == NV_MOD_CAMERA_SERVICE_ID);
  CHECK(ops.reserved == NV_DIRECT_OPS_FLAG_SURFACE_SCOPED);
  CHECK(ops.schema_hash == NV_MOD_CAMERA_SCHEMA_HASH);
  CHECK(ops.host_ctx == &cap);
  CHECK(ops.on_surface_teardown == NULL);
  CHECK(ops.list_devices == NULL && ops.open_session == NULL);

  reset_buf(&cap);
}

static void test_utf8_float_mod_status_and_16mib_boundaries(void) {
  /* Full RFC 3629 UTF-8 boundary cases */
  static const uint8_t ok_ascii[] = {0x00u, 0x7Fu};
  static const uint8_t ok_2b_lo[] = {0xC2u, 0x80u};
  static const uint8_t ok_2b_hi[] = {0xDFu, 0xBFu};
  static const uint8_t ok_3b_lo[] = {0xE0u, 0xA0u, 0x80u};
  static const uint8_t ok_3b_pre_sur[] = {0xEDu, 0x9Fu, 0xBFu};
  static const uint8_t ok_3b_post_sur[] = {0xEEu, 0x80u, 0x80u};
  static const uint8_t ok_3b_hi[] = {0xEFu, 0xBFu, 0xBFu};
  static const uint8_t ok_4b_lo[] = {0xF0u, 0x90u, 0x80u, 0x80u};
  static const uint8_t ok_4b_hi[] = {0xF4u, 0x8Fu, 0xBFu, 0xBFu};
  CHECK(nv_c11_utf8_valid(NULL, 0u));
  CHECK(!nv_c11_utf8_valid(NULL, 1u));
  CHECK(nv_c11_utf8_valid(ok_ascii, sizeof(ok_ascii)));
  CHECK(nv_c11_utf8_valid(ok_2b_lo, sizeof(ok_2b_lo)));
  CHECK(nv_c11_utf8_valid(ok_2b_hi, sizeof(ok_2b_hi)));
  CHECK(nv_c11_utf8_valid(ok_3b_lo, sizeof(ok_3b_lo)));
  CHECK(nv_c11_utf8_valid(ok_3b_pre_sur, sizeof(ok_3b_pre_sur)));
  CHECK(nv_c11_utf8_valid(ok_3b_post_sur, sizeof(ok_3b_post_sur)));
  CHECK(nv_c11_utf8_valid(ok_3b_hi, sizeof(ok_3b_hi)));
  CHECK(nv_c11_utf8_valid(ok_4b_lo, sizeof(ok_4b_lo)));
  CHECK(nv_c11_utf8_valid(ok_4b_hi, sizeof(ok_4b_hi)));

  static const uint8_t bad_overlong_2[] = {0xC0u, 0xAFu};
  static const uint8_t bad_overlong_2b[] = {0xC1u, 0xBFu};
  static const uint8_t bad_overlong_3[] = {0xE0u, 0x80u, 0xAFu};
  static const uint8_t bad_overlong_3b[] = {0xE0u, 0x9Fu, 0xBFu};
  static const uint8_t bad_overlong_4[] = {0xF0u, 0x80u, 0x80u, 0xAFu};
  static const uint8_t bad_overlong_4b[] = {0xF0u, 0x8Fu, 0xBFu, 0xBFu};
  static const uint8_t bad_sur_lo[] = {0xEDu, 0xA0u, 0x80u};
  static const uint8_t bad_sur_hi[] = {0xEDu, 0xBFu, 0xBFu};
  static const uint8_t bad_above_max[] = {0xF4u, 0x90u, 0x80u, 0x80u};
  static const uint8_t bad_f5[] = {0xF5u, 0x80u, 0x80u, 0x80u};
  static const uint8_t bad_trunc_2[] = {0xC2u};
  static const uint8_t bad_trunc_3[] = {0xE2u, 0x82u};
  static const uint8_t bad_trunc_4[] = {0xF0u, 0x9Fu, 0x93u};
  static const uint8_t bad_cont_only[] = {0x80u};
  static const uint8_t bad_cont_bf[] = {0xBFu};
  static const uint8_t bad_mid_cont[] = {0xE2u, 0x82u, 0x28u};
  CHECK(!nv_c11_utf8_valid(bad_overlong_2, sizeof(bad_overlong_2)));
  CHECK(!nv_c11_utf8_valid(bad_overlong_2b, sizeof(bad_overlong_2b)));
  CHECK(!nv_c11_utf8_valid(bad_overlong_3, sizeof(bad_overlong_3)));
  CHECK(!nv_c11_utf8_valid(bad_overlong_3b, sizeof(bad_overlong_3b)));
  CHECK(!nv_c11_utf8_valid(bad_overlong_4, sizeof(bad_overlong_4)));
  CHECK(!nv_c11_utf8_valid(bad_overlong_4b, sizeof(bad_overlong_4b)));
  CHECK(!nv_c11_utf8_valid(bad_sur_lo, sizeof(bad_sur_lo)));
  CHECK(!nv_c11_utf8_valid(bad_sur_hi, sizeof(bad_sur_hi)));
  CHECK(!nv_c11_utf8_valid(bad_above_max, sizeof(bad_above_max)));
  CHECK(!nv_c11_utf8_valid(bad_f5, sizeof(bad_f5)));
  CHECK(!nv_c11_utf8_valid(bad_trunc_2, sizeof(bad_trunc_2)));
  CHECK(!nv_c11_utf8_valid(bad_trunc_3, sizeof(bad_trunc_3)));
  CHECK(!nv_c11_utf8_valid(bad_trunc_4, sizeof(bad_trunc_4)));
  CHECK(!nv_c11_utf8_valid(bad_cont_only, sizeof(bad_cont_only)));
  CHECK(!nv_c11_utf8_valid(bad_cont_bf, sizeof(bad_cont_bf)));
  CHECK(!nv_c11_utf8_valid(bad_mid_cont, sizeof(bad_mid_cont)));

  /* Embedded NUL round-trip in UTF-8 string */
  NvC11WireWriter w;
  nv_c11_writer_init(&w);
  const char nul_str[5] = {'a', '\0', 'b', '\0', 'c'};
  CHECK(nv_c11_writer_write_str(&w, nv_c11_str_view_len(nul_str, sizeof(nul_str))));
  NvC11WireReader r;
  NvC11StrView s_out;
  CHECK(nv_c11_reader_init(&r, nv_c11_writer_data(&w), nv_c11_writer_len(&w)));
  CHECK(nv_c11_reader_read_str(&r, &s_out) && nv_c11_reader_finish(&r));
  CHECK(s_out.len == sizeof(nul_str) && memcmp(s_out.ptr, nul_str, sizeof(nul_str)) == 0);

  /* f32 decode normalization & f64 encode + decode normalization (-0.0, NaN, +-Inf) */
  nv_c11_writer_reset(&w);
  CHECK(nv_c11_writer_write_u32(&w, UINT32_C(0x80000000))); /* -0.0f raw */
  CHECK(nv_c11_writer_write_u32(&w, UINT32_C(0xFFC12345))); /* signaling/negative NaN raw */
  CHECK(nv_c11_writer_write_u32(&w, UINT32_C(0x7F800000))); /* +Inf raw */
  CHECK(nv_c11_writer_write_u32(&w, UINT32_C(0xFF800000))); /* -Inf raw */
  CHECK(nv_c11_reader_init(&r, nv_c11_writer_data(&w), nv_c11_writer_len(&w)));
  float f0 = 1.0f, f1 = 0.0f, f2 = 0.0f, f3 = 0.0f;
  CHECK(nv_c11_reader_read_f32(&r, &f0) && nv_c11_reader_read_f32(&r, &f1));
  CHECK(nv_c11_reader_read_f32(&r, &f2) && nv_c11_reader_read_f32(&r, &f3));
  CHECK(nv_c11_reader_finish(&r));
  uint32_t fb0 = 0u, fb1 = 0u, fb2 = 0u, fb3 = 0u;
  memcpy(&fb0, &f0, 4u); memcpy(&fb1, &f1, 4u); memcpy(&fb2, &f2, 4u); memcpy(&fb3, &f3, 4u);
  CHECK(fb0 == UINT32_C(0x00000000));
  CHECK(fb1 == NV_C11_CANONICAL_F32_NAN_BITS);
  CHECK(fb2 == UINT32_C(0x7F800000) && fb3 == UINT32_C(0xFF800000));

  nv_c11_writer_reset(&w);
  double neg_zero_d = -0.0;
  uint64_t custom_nan_d_bits = UINT64_C(0xFFF123456789ABCD);
  double custom_nan_d = 0.0;
  memcpy(&custom_nan_d, &custom_nan_d_bits, sizeof(custom_nan_d));
  double pos_inf_d = INFINITY;
  double neg_inf_d = -INFINITY;
  CHECK(nv_c11_writer_write_f64(&w, neg_zero_d));
  CHECK(nv_c11_writer_write_f64(&w, custom_nan_d));
  CHECK(nv_c11_writer_write_f64(&w, pos_inf_d));
  CHECK(nv_c11_writer_write_f64(&w, neg_inf_d));
  CHECK(nv_c11_reader_init(&r, nv_c11_writer_data(&w), nv_c11_writer_len(&w)));
  uint64_t raw_d0 = 0u, raw_d1 = 0u, raw_d2 = 0u, raw_d3 = 0u;
  CHECK(nv_c11_reader_read_u64(&r, &raw_d0) && nv_c11_reader_read_u64(&r, &raw_d1));
  CHECK(nv_c11_reader_read_u64(&r, &raw_d2) && nv_c11_reader_read_u64(&r, &raw_d3));
  CHECK(raw_d0 == UINT64_C(0));
  CHECK(raw_d1 == NV_C11_CANONICAL_F64_NAN_BITS);
  CHECK(raw_d2 == UINT64_C(0x7FF0000000000000) && raw_d3 == UINT64_C(0xFFF0000000000000));
  /* Also verify f64 decode normalization from raw non-canonical wire bits */
  nv_c11_writer_reset(&w);
  CHECK(nv_c11_writer_write_u64(&w, UINT64_C(0x8000000000000000)));
  CHECK(nv_c11_writer_write_u64(&w, custom_nan_d_bits));
  CHECK(nv_c11_reader_init(&r, nv_c11_writer_data(&w), nv_c11_writer_len(&w)));
  double d0 = 1.0, d1 = 0.0;
  CHECK(nv_c11_reader_read_f64(&r, &d0) && nv_c11_reader_read_f64(&r, &d1));
  memcpy(&raw_d0, &d0, 8u); memcpy(&raw_d1, &d1, 8u);
  CHECK(raw_d0 == UINT64_C(0) && raw_d1 == NV_C11_CANONICAL_F64_NAN_BITS);

  /* ModStatus encode & decode range validation */
  nv_c11_writer_reset(&w);
  CHECK(nv_c11_encode_mod_status(&w, NV_MOD_CODEC));
  CHECK(nv_c11_encode_mod_status(&w, NV_MOD_OK));
  CHECK(nv_c11_encode_mod_status(&w, NV_MOD_OK_NONE));
  CHECK(nv_c11_reader_init(&r, nv_c11_writer_data(&w), nv_c11_writer_len(&w)));
  int32_t ms0 = 0, ms1 = 0, ms2 = 0;
  CHECK(nv_c11_decode_mod_status(&r, &ms0) && ms0 == NV_MOD_CODEC);
  CHECK(nv_c11_decode_mod_status(&r, &ms1) && ms1 == NV_MOD_OK);
  CHECK(nv_c11_decode_mod_status(&r, &ms2) && ms2 == NV_MOD_OK_NONE);
  CHECK(nv_c11_reader_finish(&r));
  nv_c11_writer_reset(&w);
  CHECK(!nv_c11_encode_mod_status(&w, 999) && w.failed);
  nv_c11_writer_reset(&w);
  CHECK(!nv_c11_encode_mod_status(&w, -999) && w.failed);
  nv_c11_writer_reset(&w);
  CHECK(nv_c11_writer_write_i32(&w, 999));
  CHECK(nv_c11_reader_init(&r, nv_c11_writer_data(&w), nv_c11_writer_len(&w)));
  CHECK(!nv_c11_decode_mod_status(&r, &ms0));

  /* Balanced r->depth on Option and Vec decode failures */
  const uint8_t bad_opt_utf8[9] = {0u, 80u, 0u, 0u, 1u, 1u, 0u, 0u, 0u}; /* truncated 1-byte str */
  NvHybridPhotoCaptureOptionsView opt_err_out;
  CHECK(nv_c11_reader_init(&r, bad_opt_utf8, sizeof(bad_opt_utf8)));
  CHECK(!nv_hybrid_camera_decode_photo_capture_options(&r, &opt_err_out));
  CHECK(r.depth == 0u);

  nv_c11_writer_reset(&w);
  const NvHybridCameraStabilizationMode one_stab[1] = {NV_HYBRID_CAMERA_STABILIZATION_MODE_STANDARD};
  const NvHybridCameraFormatInfoEncodeView ok_fmt = {
      1u, 640u, 480u, 640u, 480u, 30.0f, 30.0f, false, false, false,
      NV_HYBRID_CAMERA_PIXEL_FORMAT_KIND_NV12, one_stab, 1u, NULL, 0u};
  CHECK(nv_hybrid_camera_encode_camera_format_info(&w, &ok_fmt));
  uint8_t* bad_vec_buf = (uint8_t*)malloc(nv_c11_writer_len(&w));
  CHECK(bad_vec_buf != NULL);
  memcpy(bad_vec_buf, nv_c11_writer_data(&w), nv_c11_writer_len(&w));
  bad_vec_buf[nv_c11_writer_len(&w) - 5u] = 99u; /* invalid stabilization enum before trailing empty Vec len */
  NvHybridCameraFormatInfoDecodeView fmt_err_out;
  CHECK(nv_c11_reader_init(&r, bad_vec_buf, nv_c11_writer_len(&w)));
  CHECK(!nv_hybrid_camera_decode_camera_format_info(&r, &fmt_err_out));
  CHECK(r.depth == 0u);
  free(bad_vec_buf);

  /* Exact 16 MiB single field round-trip (16 MiB + 4 bytes), 16 MiB + 1 rejected, and > 16 MiB multi-field */
  const size_t max_field = NV_C11_WIRE_MAX_FIELD_BYTES;
  uint8_t* big_field = (uint8_t*)malloc(max_field + 1u);
  CHECK(big_field != NULL);
  memset(big_field, 0x42, max_field + 1u);

  nv_c11_writer_reset(&w);
  CHECK(nv_c11_writer_write_bytes(&w, nv_c11_bytes_view(big_field, max_field)));
  CHECK(nv_c11_writer_len(&w) == max_field + 4u);
  CHECK(nv_c11_reader_init(&r, nv_c11_writer_data(&w), nv_c11_writer_len(&w)));
  NvC11BytesView bv_out;
  CHECK(nv_c11_reader_read_bytes(&r, &bv_out) && nv_c11_reader_finish(&r));
  CHECK(bv_out.len == max_field && bv_out.ptr[0] == 0x42u && bv_out.ptr[max_field - 1u] == 0x42u);

  /* 16 MiB + 1 rejected on encode and decode */
  nv_c11_writer_reset(&w);
  CHECK(!nv_c11_writer_write_bytes(&w, nv_c11_bytes_view(big_field, max_field + 1u)));
  CHECK(w.failed && nv_c11_writer_data(&w) == NULL && nv_c11_writer_len(&w) == 0u);
  nv_c11_writer_reset(&w);
  CHECK(nv_c11_writer_write_u32(&w, (uint32_t)(max_field + 1u)));
  CHECK(nv_c11_writer_write_raw(&w, big_field, max_field + 1u));
  CHECK(nv_c11_reader_init(&r, nv_c11_writer_data(&w), nv_c11_writer_len(&w)));
  CHECK(!nv_c11_reader_read_bytes(&r, &bv_out));

  /* Multi-field message > 16 MiB (two 10 MiB fields = 20 MiB + 8) succeeds */
  const size_t ten_mib = 10u * 1024u * 1024u;
  nv_c11_writer_reset(&w);
  CHECK(nv_c11_writer_write_bytes(&w, nv_c11_bytes_view(big_field, ten_mib)));
  CHECK(nv_c11_writer_write_bytes(&w, nv_c11_bytes_view(big_field, ten_mib)));
  CHECK(nv_c11_writer_len(&w) == 2u * (ten_mib + 4u));
  CHECK(nv_c11_reader_init(&r, nv_c11_writer_data(&w), nv_c11_writer_len(&w)));
  NvC11BytesView bv0, bv1;
  CHECK(nv_c11_reader_read_bytes(&r, &bv0) && bv0.len == ten_mib);
  CHECK(nv_c11_reader_read_bytes(&r, &bv1) && bv1.len == ten_mib);
  CHECK(nv_c11_reader_finish(&r));

  free(big_field);
  nv_c11_writer_free(&w);
}

static void test_adversarial_and_heap_spill(void) {
  /* 1. Every truncated prefix + trailing byte */
  NvC11WireWriter w;
  nv_c11_writer_init(&w);
  NvHybridCapturedPhotoView photo = {
      nv_c11_str_view("/tmp/photo.heic"), 4000u, 3000u, 180u, true, 123456ull,
      false, {NULL, 0u}, 100.0f, 10000000ull, 2.0f, 24.0f};
  CHECK(nv_hybrid_camera_encode_captured_photo(&w, &photo));
  const size_t full_len = nv_c11_writer_len(&w);
  NvHybridCapturedPhotoView out;
  for (size_t cut = 0u; cut < full_len; ++cut) {
    CHECK(!nv_hybrid_camera_decode_captured_photo_exact(nv_c11_writer_data(&w), cut, &out));
  }
  uint8_t* trailing = (uint8_t*)malloc(full_len + 1u);
  CHECK(trailing != NULL);
  memcpy(trailing, nv_c11_writer_data(&w), full_len);
  trailing[full_len] = 0u;
  CHECK(!nv_hybrid_camera_decode_captured_photo_exact(trailing, full_len + 1u, &out));

  /* 2. Invalid bool byte (2) in is_mirrored: after file_path (4+15), w(4), h(4), orient(2) = offset 29 */
  const size_t is_mirrored_off = 4u + photo.file_path.len + 4u + 4u + 2u;
  trailing[is_mirrored_off] = 2u;
  CHECK(!nv_hybrid_camera_decode_captured_photo_exact(trailing, full_len, &out));

  /* 3. Invalid UTF-8 in file_path */
  memcpy(trailing, nv_c11_writer_data(&w), full_len);
  trailing[4] = 0xFFu;
  CHECK(!nv_hybrid_camera_decode_captured_photo_exact(trailing, full_len, &out));
  trailing[4] = 0xEDu;
  trailing[5] = 0xA0u;
  trailing[6] = 0x80u;
  CHECK(!nv_hybrid_camera_decode_captured_photo_exact(trailing, full_len, &out));
  free(trailing);

  /* 4. Invalid UTF-8 rejected on encode */
  const uint8_t bad_utf8[3] = {0xC0u, 0xAFu, 'a'};
  nv_c11_writer_reset(&w);
  NvHybridCapturedPhotoView bad_photo = photo;
  bad_photo.file_path.ptr = bad_utf8;
  bad_photo.file_path.len = sizeof(bad_utf8);
  CHECK(!nv_hybrid_camera_encode_captured_photo(&w, &bad_photo));

  /* 5. Invalid enum discriminant (99) rejected on decode AND encode */
  nv_c11_writer_reset(&w);
  NvHybridPhotoCaptureOptionsView popts = {
      99u, 80u, false, false, false, {NULL, 0u}, NV_HYBRID_PHOTO_CAPTURE_FORMAT_JPEG, true};
  CHECK(!nv_hybrid_camera_encode_photo_capture_options(&w, &popts));
  const uint8_t bad_enum_buf[7] = {99u, 80u, 0u, 0u, 0u, 0u, 1u};
  NvHybridPhotoCaptureOptionsView popts_out;
  CHECK(!nv_hybrid_camera_decode_photo_capture_options_exact(bad_enum_buf, sizeof(bad_enum_buf), &popts_out));

  /* 6. Invalid Option tag (2) rejected */
  const uint8_t bad_opt_buf[7] = {0u, 80u, 0u, 0u, 2u, 0u, 1u};
  CHECK(!nv_hybrid_camera_decode_photo_capture_options_exact(bad_opt_buf, sizeof(bad_opt_buf), &popts_out));

  /* 7. Huge length overflow (0xFFFFFFFF) in string and nested Vec */
  const uint8_t huge_str[8] = {0xFFu, 0xFFu, 0xFFu, 0xFFu, 0u, 0u, 0u, 0u};
  CHECK(!nv_hybrid_camera_decode_captured_photo_exact(huge_str, sizeof(huge_str), &out));

  /* Nested Vec bounds: CameraFormatInfo with supported_photo_dimensions count = 0xFFFFFFFF */
  nv_c11_writer_reset(&w);
  const NvHybridCameraFormatInfoEncodeView fmt = {
      1u, 640u, 480u, 640u, 480u, 30.0f, 30.0f, false, false, false,
      NV_HYBRID_CAMERA_PIXEL_FORMAT_KIND_BGRA8, NULL, 0u, NULL, 0u};
  CHECK(nv_hybrid_camera_encode_camera_format_info(&w, &fmt));
  uint8_t* corrupt_fmt = (uint8_t*)malloc(nv_c11_writer_len(&w));
  CHECK(corrupt_fmt != NULL);
  memcpy(corrupt_fmt, nv_c11_writer_data(&w), nv_c11_writer_len(&w));
  const size_t flen = nv_c11_writer_len(&w);
  corrupt_fmt[flen - 4u] = 0xFFu;
  corrupt_fmt[flen - 3u] = 0xFFu;
  corrupt_fmt[flen - 2u] = 0xFFu;
  corrupt_fmt[flen - 1u] = 0xFFu;
  NvHybridCameraFormatInfoDecodeView fmt_out;
  CHECK(!nv_hybrid_camera_decode_camera_format_info_exact(corrupt_fmt, flen, &fmt_out));
  /* Also test count=1 with 0 trailing bytes */
  corrupt_fmt[flen - 4u] = 1u;
  corrupt_fmt[flen - 3u] = 0u;
  corrupt_fmt[flen - 2u] = 0u;
  corrupt_fmt[flen - 1u] = 0u;
  CHECK(!nv_hybrid_camera_decode_camera_format_info_exact(corrupt_fmt, flen, &fmt_out));
  free(corrupt_fmt);

  /* 8. Depth limit > 64 rejected */
  NvC11WireReader dr;
  CHECK(nv_c11_reader_init(&dr, NULL, 0u));
  for (uint32_t d = 0u; d < NV_C11_WIRE_MAX_DEPTH; ++d) {
    CHECK(nv_c11_reader_enter_depth(&dr));
  }
  CHECK(!nv_c11_reader_enter_depth(&dr));
  for (uint32_t d = 0u; d < NV_C11_WIRE_MAX_DEPTH; ++d) {
    nv_c11_reader_leave_depth(&dr);
  }
  CHECK(dr.depth == 0u);

  /* 9. Float canonicalization (-0.0 -> +0.0, arbitrary NaN -> canonical quiet NaN) */
  nv_c11_writer_reset(&w);
  float neg_zero = -0.0f;
  uint32_t custom_nan_bits = UINT32_C(0xFFC12345);
  float custom_nan = 0.0f;
  memcpy(&custom_nan, &custom_nan_bits, sizeof(custom_nan));
  CHECK(nv_c11_writer_write_f32(&w, neg_zero));
  CHECK(nv_c11_writer_write_f32(&w, custom_nan));
  CHECK(nv_c11_writer_len(&w) == 8u);
  const uint8_t* fb = nv_c11_writer_data(&w);
  CHECK(fb[0] == 0u && fb[1] == 0u && fb[2] == 0u && fb[3] == 0u);
  CHECK(fb[4] == 0x00u && fb[5] == 0x00u && fb[6] == 0xC0u && fb[7] == 0x7Fu);

  /* 10. > 512 B heap spill + clean round-trip + nv_c11_writer_free (zero ASan/LSan leaks) */
  nv_c11_writer_reset(&w);
  char big_path[2048];
  memset(big_path, 'x', sizeof(big_path));
  NvHybridRecordedVideoView big_vid = {
      {(const uint8_t*)big_path, sizeof(big_path)}, 9999ull, 888888ull, 3840u, 2160u, true};
  CHECK(nv_hybrid_camera_encode_recorded_video(&w, &big_vid));
  CHECK(w.heap && nv_c11_writer_len(&w) > NV_C11_WIRE_INLINE_CAP);
  NvHybridRecordedVideoView big_out;
  CHECK(nv_hybrid_camera_decode_recorded_video_exact(
      nv_c11_writer_data(&w), nv_c11_writer_len(&w), &big_out));
  CHECK(big_out.file_path.len == sizeof(big_path));
  CHECK(memcmp(big_out.file_path.ptr, big_path, sizeof(big_path)) == 0);
  CHECK(big_out.duration_ms == 9999ull && big_out.bytes_written == 888888ull && big_out.has_audio);
  nv_c11_writer_free(&w);
  CHECK(!w.heap && w.len == 0u);
}

int main(void) {
  test_structs_roundtrip();
  test_host_helpers_and_events();
  test_utf8_float_mod_status_and_16mib_boundaries();
  test_adversarial_and_heap_spill();
  puts("nv_camera_c11_wire_test: ALL PASSED");
  return 0;
}
