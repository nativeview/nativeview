#include <nve/camera/CameraHybridWire.generated.h>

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
    NveSurfaceToken target,
    NveHostServiceId service_id,
    uint32_t event_id,
    uint32_t flags,
    const uint8_t* ptr,
    size_t len) {
  (void)target;
  CHECK(service_id == NVE_MOD_CAMERA_SERVICE_ID);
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
  return NVE_MOD_OK;
}

static bool str_eq(NveC11StrView s, const char* expected) {
  const size_t n = strlen(expected);
  return s.len == n && (n == 0u || (s.ptr != NULL && memcmp(s.ptr, expected, n) == 0));
}

static void test_structs_roundtrip(void) {
  NveC11WireWriter w;
  nve_c11_writer_init(&w);

  /* CameraCapabilities POD alias */
  NveHybridCameraCapabilities caps = {true, true, true, false, true, true, false, 3u};
  CHECK(nve_hybrid_camera_encode_camera_capabilities(&w, &caps));
  CHECK(!w.heap);
  NveHybridCameraCapabilitiesView caps_out;
  CHECK(nve_hybrid_camera_decode_camera_capabilities_exact(
      nve_c11_writer_data(&w), nve_c11_writer_len(&w), &caps_out));
  CHECK(caps_out.has_camera && caps_out.supports_hdr && !caps_out.supports_raw);
  CHECK(caps_out.max_concurrent_sessions == 3u);

  /* CameraSessionConfig with constraints + Some(format_id) */
  nve_c11_writer_reset(&w);
  const NveHybridCameraConstraintView constraints[2] = {
      {NVE_HYBRID_CAMERA_CONSTRAINT_KIND_VIDEO_RESOLUTION, 1920u, 1080u, 60.0f, true,
       NVE_HYBRID_CAMERA_STABILIZATION_MODE_CINEMATIC},
      {NVE_HYBRID_CAMERA_CONSTRAINT_KIND_LOW_LIGHT_BOOST, 0u, 0u, 30.0f, false,
       NVE_HYBRID_CAMERA_STABILIZATION_MODE_OFF},
  };
  NveHybridCameraSessionConfigEncodeView cfg = {0};
  cfg.device_id = nve_c11_str_view("cam-back-wide-\xC3\xA9");
  cfg.position = NVE_HYBRID_CAMERA_POSITION_BACK;
  cfg.lens_kind = NVE_HYBRID_CAMERA_LENS_KIND_WIDE;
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
  cfg.torch = NVE_HYBRID_CAMERA_TORCH_MODE_AUTO;
  cfg.stabilization = NVE_HYBRID_CAMERA_STABILIZATION_MODE_STANDARD;
  cfg.active = true;
  CHECK(nve_hybrid_camera_encode_camera_session_config(&w, &cfg));
  CHECK(!w.heap);

  NveHybridCameraSessionConfigDecodeView cfg_out;
  CHECK(nve_hybrid_camera_decode_camera_session_config_exact(
      nve_c11_writer_data(&w), nve_c11_writer_len(&w), &cfg_out));
  CHECK(str_eq(cfg_out.device_id, "cam-back-wide-\xC3\xA9"));
  CHECK(cfg_out.has_format_id && cfg_out.format_id == 42u);
  CHECK(cfg_out.enable_photo && cfg_out.enable_video && !cfg_out.enable_audio);
  CHECK(cfg_out.enable_frame_processor && cfg_out.active);
  CHECK(cfg_out.target_fps == 60.0f && cfg_out.zoom == 1.5f);
  CHECK(cfg_out.torch == NVE_HYBRID_CAMERA_TORCH_MODE_AUTO);
  CHECK(cfg_out.stabilization == NVE_HYBRID_CAMERA_STABILIZATION_MODE_STANDARD);

  NveC11WireReader cr;
  uint32_t c_count = 0u;
  CHECK(nve_hybrid_camera_camera_session_config_constraints_iter_init(&cfg_out, &cr, &c_count));
  CHECK(c_count == 2u);
  NveHybridCameraConstraintView c0, c1;
  CHECK(nve_hybrid_camera_camera_session_config_constraints_iter_next(&cr, &c0));
  CHECK(nve_hybrid_camera_decode_camera_constraint(&cr, &c1));
  CHECK(nve_c11_reader_finish(&cr));
  CHECK(c0.kind == NVE_HYBRID_CAMERA_CONSTRAINT_KIND_VIDEO_RESOLUTION && c0.target_width == 1920u);
  CHECK(c1.kind == NVE_HYBRID_CAMERA_CONSTRAINT_KIND_LOW_LIGHT_BOOST && !c1.target_bool);

  /* PhotoCaptureOptions with None output_path and Some output_path */
  nve_c11_writer_reset(&w);
  NveHybridPhotoCaptureOptionsView popts = {
      NVE_HYBRID_CAMERA_FLASH_MODE_AUTO, 92u, true, false, false, {NULL, 0u}};
  CHECK(nve_hybrid_camera_encode_photo_capture_options(&w, &popts));
  NveHybridPhotoCaptureOptionsView popts_out;
  CHECK(nve_hybrid_camera_decode_photo_capture_options_exact(
      nve_c11_writer_data(&w), nve_c11_writer_len(&w), &popts_out));
  CHECK(!popts_out.has_output_path && popts_out.quality == 92u && popts_out.enable_hdr);

  nve_c11_writer_reset(&w);
  popts.has_output_path = true;
  popts.output_path = nve_c11_str_view("/tmp/shot.jpg");
  CHECK(nve_hybrid_camera_encode_photo_capture_options(&w, &popts));
  CHECK(nve_hybrid_camera_decode_photo_capture_options_exact(
      nve_c11_writer_data(&w), nve_c11_writer_len(&w), &popts_out));
  CHECK(popts_out.has_output_path && str_eq(popts_out.output_path, "/tmp/shot.jpg"));

  /* RecordingOptions */
  nve_c11_writer_reset(&w);
  NveHybridRecordingOptionsView ropts = {
      nve_c11_str_view("/tmp/clip.mp4"), true, 60000ull, 50000000ull, 12000000u};
  CHECK(nve_hybrid_camera_encode_recording_options(&w, &ropts));
  NveHybridRecordingOptionsView ropts_out;
  CHECK(nve_hybrid_camera_decode_recording_options_exact(
      nve_c11_writer_data(&w), nve_c11_writer_len(&w), &ropts_out));
  CHECK(str_eq(ropts_out.output_path, "/tmp/clip.mp4") && ropts_out.video_bitrate_bps == 12000000u);

  nve_c11_writer_free(&w);
}

static void test_host_helpers_and_events(void) {
  CapturedBuf cap = {0};

  /* list_devices_reply */
  const NveHybridCameraDeviceInfoView devs[2] = {
      {nve_c11_str_view("dev-0"), nve_c11_str_view("Wide"), NVE_HYBRID_CAMERA_POSITION_BACK,
       NVE_HYBRID_CAMERA_LENS_KIND_WIDE, true, true, false, 1.0f, 10.0f, 1.0f, -2.0f, 2.0f, 90u},
      {nve_c11_str_view("dev-1"), nve_c11_str_view("TrueDepth"), NVE_HYBRID_CAMERA_POSITION_FRONT,
       NVE_HYBRID_CAMERA_LENS_KIND_TRUE_DEPTH, false, false, true, 0.5f, 4.0f, 1.0f, -1.5f, 1.5f, 270u},
  };
  CHECK(nve_mod_camera_list_devices_reply(&sink_capture, &cap, devs, 2u) == NVE_MOD_OK);
  CHECK(cap.calls == 1u && cap.len > 0u);
  NveC11WireReader r;
  uint32_t cnt = 0u;
  CHECK(nve_c11_reader_init(&r, cap.data, cap.len));
  CHECK(nve_c11_reader_read_len(&r, NVE_C11_WIRE_MAX_ITEMS, 1u, &cnt) && cnt == 2u);
  NveHybridCameraDeviceInfoView d0, d1;
  CHECK(nve_hybrid_camera_decode_camera_device_info(&r, &d0));
  CHECK(nve_hybrid_camera_decode_camera_device_info(&r, &d1));
  CHECK(nve_c11_reader_finish(&r));
  CHECK(str_eq(d0.id, "dev-0") && d0.sensor_orientation_deg == 90u);
  CHECK(str_eq(d1.name, "TrueDepth") && d1.is_multi_cam);

  /* list_formats_reply */
  const NveHybridCameraStabilizationMode stabs[2] = {
      NVE_HYBRID_CAMERA_STABILIZATION_MODE_STANDARD,
      NVE_HYBRID_CAMERA_STABILIZATION_MODE_CINEMATIC,
  };
  const NveHybridCameraFormatInfoEncodeView fmts[1] = {
      {7u, 4032u, 3024u, 3840u, 2160u, 24.0f, 60.0f, true, true, false,
       NVE_HYBRID_CAMERA_PIXEL_FORMAT_KIND_NV12, stabs, 2u},
  };
  CHECK(nve_mod_camera_list_formats_reply(&sink_capture, &cap, fmts, 1u) == NVE_MOD_OK);
  CHECK(nve_c11_reader_init(&r, cap.data, cap.len));
  CHECK(nve_c11_reader_read_len(&r, NVE_C11_WIRE_MAX_ITEMS, 1u, &cnt) && cnt == 1u);
  NveHybridCameraFormatInfoDecodeView f0;
  CHECK(nve_hybrid_camera_decode_camera_format_info(&r, &f0));
  CHECK(nve_c11_reader_finish(&r));
  CHECK(f0.format_id == 7u && f0.pixel_format == NVE_HYBRID_CAMERA_PIXEL_FORMAT_KIND_NV12);
  NveC11WireReader sr;
  uint32_t sc = 0u;
  CHECK(nve_hybrid_camera_camera_format_info_supported_stabilization_iter_init(&f0, &sr, &sc));
  CHECK(sc == 2u);
  NveHybridCameraStabilizationMode s0 = 0u, s1 = 0u;
  CHECK(nve_hybrid_camera_camera_format_info_supported_stabilization_iter_next(&sr, &s0));
  CHECK(nve_hybrid_camera_camera_format_info_supported_stabilization_iter_next(&sr, &s1));
  CHECK(nve_c11_reader_finish(&sr));
  CHECK(s0 == NVE_HYBRID_CAMERA_STABILIZATION_MODE_STANDARD);
  CHECK(s1 == NVE_HYBRID_CAMERA_STABILIZATION_MODE_CINEMATIC);

  /* Async completions */
  nve_mod_camera_open_session_complete_ok(&async_capture, &cap, 101ull, 55u);
  CHECK(cap.status == NVE_MOD_OK && cap.req_id == 101ull && cap.len == 4u);
  uint32_t sid = 0u;
  CHECK(nve_c11_reader_init(&r, cap.data, cap.len) && nve_c11_reader_read_u32(&r, &sid) && sid == 55u);

  NveHybridCapturedPhotoView photo = {nve_c11_str_view("/tmp/a.jpg"), 4032u, 3024u, 90u, true, 999ull};
  nve_mod_camera_take_photo_complete_ok(&async_capture, &cap, 102ull, &photo);
  CHECK(cap.status == NVE_MOD_OK && cap.req_id == 102ull);
  NveHybridCapturedPhotoView photo_out;
  CHECK(nve_hybrid_camera_decode_captured_photo_exact(cap.data, cap.len, &photo_out));
  CHECK(str_eq(photo_out.file_path, "/tmp/a.jpg") && photo_out.timestamp_ns == 999ull);

  NveHybridRecordedVideoView vid = {nve_c11_str_view("/tmp/v.mp4"), 3500ull, 4096000ull, 1920u, 1080u, true};
  nve_mod_camera_stop_recording_complete_ok(&async_capture, &cap, 103ull, &vid);
  CHECK(cap.status == NVE_MOD_OK && cap.req_id == 103ull);
  NveHybridRecordedVideoView vid_out;
  CHECK(nve_hybrid_camera_decode_recorded_video_exact(cap.data, cap.len, &vid_out));
  CHECK(str_eq(vid_out.file_path, "/tmp/v.mp4") && vid_out.bytes_written == 4096000ull);

  /* All 6 events */
  NveDirectEventSink sink = {&cap, &event_capture};
  NveSurfaceToken tok = {1u, 2u};
  CHECK(nve_mod_camera_push_device_list_changed(sink, tok) == NVE_MOD_OK && cap.len == 0u);
  CHECK(nve_mod_camera_push_session_state_changed(sink, tok, 7u, NVE_HYBRID_CAMERA_SESSION_STATE_ACTIVE) == NVE_MOD_OK && cap.len == 5u);
  CHECK(nve_mod_camera_push_interrupted(sink, tok, 7u, NVE_HYBRID_CAMERA_INTERRUPTION_REASON_SYSTEM_PRESSURE) == NVE_MOD_OK && cap.len == 5u);
  CHECK(nve_mod_camera_push_thermal_state_changed(sink, tok, NVE_HYBRID_CAMERA_THERMAL_STATE_SERIOUS) == NVE_MOD_OK && cap.len == 1u);
  CHECK(nve_mod_camera_push_recording_progress(sink, tok, 7u, 1234ull, 56789ull) == NVE_MOD_OK && cap.len == 20u);
  CHECK(nve_mod_camera_push_error(sink, tok, 7u, 404u, nve_c11_str_view("sensor lost")) == NVE_MOD_OK);
  CHECK(cap.len == 4u + 4u + 4u + 11u);

  reset_buf(&cap);
}

static void test_adversarial_and_heap_spill(void) {
  /* 1. Every truncated prefix + trailing byte */
  NveC11WireWriter w;
  nve_c11_writer_init(&w);
  NveHybridCapturedPhotoView photo = {nve_c11_str_view("/tmp/photo.heic"), 4000u, 3000u, 180u, true, 123456ull};
  CHECK(nve_hybrid_camera_encode_captured_photo(&w, &photo));
  const size_t full_len = nve_c11_writer_len(&w);
  NveHybridCapturedPhotoView out;
  for (size_t cut = 0u; cut < full_len; ++cut) {
    CHECK(!nve_hybrid_camera_decode_captured_photo_exact(nve_c11_writer_data(&w), cut, &out));
  }
  uint8_t* trailing = (uint8_t*)malloc(full_len + 1u);
  CHECK(trailing != NULL);
  memcpy(trailing, nve_c11_writer_data(&w), full_len);
  trailing[full_len] = 0u;
  CHECK(!nve_hybrid_camera_decode_captured_photo_exact(trailing, full_len + 1u, &out));

  /* 2. Invalid bool byte (2) in is_mirrored */
  trailing[full_len - 9u] = 2u;
  CHECK(!nve_hybrid_camera_decode_captured_photo_exact(trailing, full_len, &out));

  /* 3. Invalid UTF-8 in file_path */
  memcpy(trailing, nve_c11_writer_data(&w), full_len);
  trailing[4] = 0xFFu;
  CHECK(!nve_hybrid_camera_decode_captured_photo_exact(trailing, full_len, &out));
  trailing[4] = 0xEDu;
  trailing[5] = 0xA0u;
  trailing[6] = 0x80u;
  CHECK(!nve_hybrid_camera_decode_captured_photo_exact(trailing, full_len, &out));
  free(trailing);

  /* 4. Invalid UTF-8 rejected on encode */
  const uint8_t bad_utf8[3] = {0xC0u, 0xAFu, 'a'};
  nve_c11_writer_reset(&w);
  NveHybridCapturedPhotoView bad_photo = photo;
  bad_photo.file_path.ptr = bad_utf8;
  bad_photo.file_path.len = sizeof(bad_utf8);
  CHECK(!nve_hybrid_camera_encode_captured_photo(&w, &bad_photo));

  /* 5. Invalid enum discriminant (99) rejected on decode AND encode */
  nve_c11_writer_reset(&w);
  NveHybridPhotoCaptureOptionsView popts = {99u, 80u, false, false, false, {NULL, 0u}};
  CHECK(!nve_hybrid_camera_encode_photo_capture_options(&w, &popts));
  const uint8_t bad_enum_buf[5] = {99u, 80u, 0u, 0u, 0u};
  NveHybridPhotoCaptureOptionsView popts_out;
  CHECK(!nve_hybrid_camera_decode_photo_capture_options_exact(bad_enum_buf, sizeof(bad_enum_buf), &popts_out));

  /* 6. Invalid Option tag (2) rejected */
  const uint8_t bad_opt_buf[5] = {0u, 80u, 0u, 0u, 2u};
  CHECK(!nve_hybrid_camera_decode_photo_capture_options_exact(bad_opt_buf, sizeof(bad_opt_buf), &popts_out));

  /* 7. Huge length overflow (0xFFFFFFFF) in string and nested Vec */
  const uint8_t huge_str[8] = {0xFFu, 0xFFu, 0xFFu, 0xFFu, 0u, 0u, 0u, 0u};
  CHECK(!nve_hybrid_camera_decode_captured_photo_exact(huge_str, sizeof(huge_str), &out));

  /* Nested Vec bounds: CameraFormatInfo with supported_stabilization count = 0xFFFFFFFF */
  nve_c11_writer_reset(&w);
  const NveHybridCameraFormatInfoEncodeView fmt = {
      1u, 640u, 480u, 640u, 480u, 30.0f, 30.0f, false, false, false,
      NVE_HYBRID_CAMERA_PIXEL_FORMAT_KIND_BGRA8, NULL, 0u};
  CHECK(nve_hybrid_camera_encode_camera_format_info(&w, &fmt));
  uint8_t* corrupt_fmt = (uint8_t*)malloc(nve_c11_writer_len(&w));
  CHECK(corrupt_fmt != NULL);
  memcpy(corrupt_fmt, nve_c11_writer_data(&w), nve_c11_writer_len(&w));
  const size_t flen = nve_c11_writer_len(&w);
  corrupt_fmt[flen - 4u] = 0xFFu;
  corrupt_fmt[flen - 3u] = 0xFFu;
  corrupt_fmt[flen - 2u] = 0xFFu;
  corrupt_fmt[flen - 1u] = 0xFFu;
  NveHybridCameraFormatInfoDecodeView fmt_out;
  CHECK(!nve_hybrid_camera_decode_camera_format_info_exact(corrupt_fmt, flen, &fmt_out));
  /* Also test count=1 with 0 trailing bytes */
  corrupt_fmt[flen - 4u] = 1u;
  corrupt_fmt[flen - 3u] = 0u;
  corrupt_fmt[flen - 2u] = 0u;
  corrupt_fmt[flen - 1u] = 0u;
  CHECK(!nve_hybrid_camera_decode_camera_format_info_exact(corrupt_fmt, flen, &fmt_out));
  free(corrupt_fmt);

  /* 8. Depth limit > 64 rejected */
  NveC11WireReader dr;
  CHECK(nve_c11_reader_init(&dr, NULL, 0u));
  for (uint32_t d = 0u; d < NVE_C11_WIRE_MAX_DEPTH; ++d) {
    CHECK(nve_c11_reader_enter_depth(&dr));
  }
  CHECK(!nve_c11_reader_enter_depth(&dr));
  for (uint32_t d = 0u; d < NVE_C11_WIRE_MAX_DEPTH; ++d) {
    nve_c11_reader_leave_depth(&dr);
  }
  CHECK(dr.depth == 0u);

  /* 9. Float canonicalization (-0.0 -> +0.0, arbitrary NaN -> canonical quiet NaN) */
  nve_c11_writer_reset(&w);
  float neg_zero = -0.0f;
  uint32_t custom_nan_bits = UINT32_C(0xFFC12345);
  float custom_nan = 0.0f;
  memcpy(&custom_nan, &custom_nan_bits, sizeof(custom_nan));
  CHECK(nve_c11_writer_write_f32(&w, neg_zero));
  CHECK(nve_c11_writer_write_f32(&w, custom_nan));
  CHECK(nve_c11_writer_len(&w) == 8u);
  const uint8_t* fb = nve_c11_writer_data(&w);
  CHECK(fb[0] == 0u && fb[1] == 0u && fb[2] == 0u && fb[3] == 0u);
  CHECK(fb[4] == 0x00u && fb[5] == 0x00u && fb[6] == 0xC0u && fb[7] == 0x7Fu);

  /* 10. > 512 B heap spill + clean round-trip + nve_c11_writer_free (zero ASan/LSan leaks) */
  nve_c11_writer_reset(&w);
  char big_path[2048];
  memset(big_path, 'x', sizeof(big_path));
  NveHybridRecordedVideoView big_vid = {
      {(const uint8_t*)big_path, sizeof(big_path)}, 9999ull, 888888ull, 3840u, 2160u, true};
  CHECK(nve_hybrid_camera_encode_recorded_video(&w, &big_vid));
  CHECK(w.heap && nve_c11_writer_len(&w) > NVE_C11_WIRE_INLINE_CAP);
  NveHybridRecordedVideoView big_out;
  CHECK(nve_hybrid_camera_decode_recorded_video_exact(
      nve_c11_writer_data(&w), nve_c11_writer_len(&w), &big_out));
  CHECK(big_out.file_path.len == sizeof(big_path));
  CHECK(memcmp(big_out.file_path.ptr, big_path, sizeof(big_path)) == 0);
  CHECK(big_out.duration_ms == 9999ull && big_out.bytes_written == 888888ull && big_out.has_audio);
  nve_c11_writer_free(&w);
  CHECK(!w.heap && w.len == 0u);
}

int main(void) {
  test_structs_roundtrip();
  test_host_helpers_and_events();
  test_adversarial_and_heap_spill();
  puts("nve_camera_c11_wire_test: ALL PASSED");
  return 0;
}
