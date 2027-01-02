/* Zero-copy leasing, refcounted `session->latest`, pool-reuse, and allocation-guard tests for
 * the Linux camera core (`packages/modules/camera/linux`). */
#define _POSIX_C_SOURCE 200809L

#include "nv/camera/linux/core.h"
#include "../internal.h"

#include <nv/camera/CameraHybridWire.generated.h>

#include <stdatomic.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

#if defined(__SANITIZE_ADDRESS__)
#define NV_CAM_HAS_ASAN 1
#elif defined(__has_feature)
#if __has_feature(address_sanitizer)
#define NV_CAM_HAS_ASAN 1
#endif
#endif

#ifdef NV_CAM_HAS_ASAN
#if defined(__has_include) && __has_include(<sanitizer/allocator_interface.h>)
#include <sanitizer/allocator_interface.h>
#else
/* GCC's libsanitizer exports the hook symbol in libasan without installing allocator_interface.h. */
extern int __sanitizer_install_malloc_and_free_hooks(
    void (*malloc_hook)(const volatile void*, size_t),
    void (*free_hook)(const volatile void*));
#endif
#endif

#define CHECK(expr)                                                               \
  do {                                                                            \
    if (!(expr)) {                                                                \
      fprintf(stderr, "CHECK failed at %s:%d: %s\n", __FILE__, __LINE__, #expr);  \
      abort();                                                                    \
    }                                                                             \
  } while (0)

static atomic_uint_fast64_t g_alloc_calls = 0u;
static atomic_uint_fast64_t g_alloc_bytes = 0u;
static atomic_bool g_alloc_counting = false;

#ifdef NV_CAM_HAS_ASAN
static void on_asan_malloc(const volatile void* ptr, size_t size) {
  (void)ptr;
  if (atomic_load_explicit(&g_alloc_counting, memory_order_relaxed)) {
    atomic_fetch_add_explicit(&g_alloc_calls, 1u, memory_order_relaxed);
    atomic_fetch_add_explicit(&g_alloc_bytes, (uint64_t)size, memory_order_relaxed);
  }
}

static void on_asan_free(const volatile void* ptr) { (void)ptr; }
#endif

static void alloc_guard_begin(void) {
  atomic_store_explicit(&g_alloc_calls, 0u, memory_order_seq_cst);
  atomic_store_explicit(&g_alloc_bytes, 0u, memory_order_seq_cst);
  atomic_store_explicit(&g_alloc_counting, true, memory_order_seq_cst);
}

static uint64_t alloc_guard_end(uint64_t* out_bytes) {
  atomic_store_explicit(&g_alloc_counting, false, memory_order_seq_cst);
  if (out_bytes != NULL) {
    *out_bytes = atomic_load_explicit(&g_alloc_bytes, memory_order_seq_cst);
  }
  return atomic_load_explicit(&g_alloc_calls, memory_order_seq_cst);
}

/* Simulated inline V4L2/PipeWire ring buffer slot: zero heap allocation per frame. */
typedef struct FakeRingSlot {
  atomic_uint refcount;
  uint32_t retain_calls;
  uint32_t release_calls;
  uint32_t map_calls;
  uint32_t unmap_calls;
  uint8_t* buf;
  size_t len;
  uint32_t width;
  uint32_t height;
  uint32_t stride;
  uint8_t pixel_format;
  uint8_t plane_count;
} FakeRingSlot;

static void fake_slot_retain(void* ctx) {
  FakeRingSlot* s = (FakeRingSlot*)ctx;
  CHECK(s != NULL);
  s->retain_calls += 1u;
  atomic_fetch_add_explicit(&s->refcount, 1u, memory_order_relaxed);
}

static void fake_slot_release(void* ctx) {
  FakeRingSlot* s = (FakeRingSlot*)ctx;
  CHECK(s != NULL);
  s->release_calls += 1u;
  const unsigned prev = atomic_fetch_sub_explicit(&s->refcount, 1u, memory_order_acq_rel);
  CHECK(prev >= 1u);
}

static bool fake_slot_map_cpu(
    void* ctx, NvMappedPlane* out_planes, uint32_t max_planes, uint32_t* out_plane_count) {
  FakeRingSlot* s = (FakeRingSlot*)ctx;
  if (s == NULL || out_planes == NULL || out_plane_count == NULL) return false;
  if (!nv_cam_linux_cpu_frame_map_planes(
          s->buf, s->len, s->height, s->stride, s->pixel_format, s->plane_count,
          out_planes, max_planes, out_plane_count)) {
    return false;
  }
  s->map_calls += 1u;
  return true;
}

static void fake_slot_unmap_cpu(void* ctx) {
  FakeRingSlot* s = (FakeRingSlot*)ctx;
  CHECK(s != NULL);
  s->unmap_calls += 1u;
}

typedef struct FrameSpy {
  uint32_t count;
  const uint8_t* last_plane0;
  const uint8_t* last_plane1;
  uint32_t last_plane_count;
  void* last_lease_ctx;
  bool map_on_cb;
} FrameSpy;

static void spy_on_frame(void* ctx, uint32_t sid, const NvVideoFrame* frame) {
  (void)sid;
  FrameSpy* spy = (FrameSpy*)ctx;
  spy->count += 1u;
  spy->last_lease_ctx = frame->lease_ctx;
  if (spy->map_on_cb && frame->map_cpu_fn != NULL) {
    NvMappedPlane planes[4];
    uint32_t pc = 0u;
    CHECK(frame->map_cpu_fn(frame->lease_ctx, planes, 4u, &pc));
    spy->last_plane_count = pc;
    spy->last_plane0 = pc >= 1u ? planes[0].data : NULL;
    spy->last_plane1 = pc >= 2u ? planes[1].data : NULL;
    if (frame->unmap_cpu_fn != NULL) frame->unmap_cpu_fn(frame->lease_ctx);
  }
  if (frame->release_fn != NULL) frame->release_fn(frame->lease_ctx);
}

typedef struct AsyncRes {
  uint32_t calls;
  int32_t status;
} AsyncRes;

static void on_async(
    void* ctx, uint64_t req_id, int32_t status, const uint8_t* ptr, size_t len) {
  (void)req_id; (void)ptr; (void)len;
  AsyncRes* r = (AsyncRes*)ctx;
  r->calls += 1u;
  r->status = status;
}

static int32_t noop_event(
    void* ctx, NvSurfaceToken target, NvHostServiceId sid, uint32_t eid, uint32_t flags,
    const uint8_t* ptr, size_t len) {
  (void)ctx; (void)target; (void)sid; (void)eid; (void)flags; (void)ptr; (void)len;
  return NV_MOD_OK;
}

static NvCameraLinuxCore* create_test_core(FrameSpy* spy) {
  NvCameraLinuxCore* core = nv_camera_linux_core_create();
  CHECK(core != NULL);
  NvDirectEventSink sink = {NULL, &noop_event};
  nv_camera_linux_core_set_event_sink(core, sink);
  nv_camera_linux_core_set_frame_callback(core, &spy_on_frame, spy);
  return core;
}

static uint32_t open_test_session(NvCameraLinuxCore* core, NvSurfaceToken surf) {
  const uint32_t sid = nv_camera_linux_core_insert_headless_session(core, surf);
  CHECK(sid != 0u);
  NvCamLinuxSession* s = nv_cam_linux_core_find_session(core, surf, sid);
  CHECK(s != NULL);
  s->headless = false; /* Exercise real non-headless `session->latest` caching. */
  nv_cam_linux_session_release(s);
  return sid;
}

static void init_leased_nv12_frame(
    FakeRingSlot* slot, uint32_t sid, uint64_t ts_ns, uint64_t seq, NvVideoFrame* out) {
  atomic_store_explicit(&slot->refcount, 1u, memory_order_release);
  CHECK(nv_cam_linux_leased_cpu_frame_init(
      sid, slot->width, slot->height, slot->pixel_format,
      (uint8_t)NV_FRAME_COLOR_SPACE_REC709, (uint8_t)NV_FRAME_TRANSFER_SRGB,
      (uint8_t)NV_FRAME_COLOR_RANGE_VIDEO, 0u, false, ts_ns, seq, slot->stride, slot,
      &fake_slot_retain, &fake_slot_release, &fake_slot_map_cpu, &fake_slot_unmap_cpu, out));
  slot->plane_count = out->plane_count;
}

static void test_zero_copy_leased_nv12_and_snapshot(void) {
  FrameSpy spy;
  memset(&spy, 0, sizeof(spy));
  spy.map_on_cb = true;

  NvCameraLinuxCore* core = create_test_core(&spy);
  const NvSurfaceToken surf = {77u, 1u};
  const uint32_t sid = open_test_session(core, surf);
  const NvModCameraHostOps* ops = nv_camera_linux_core_get_ops(core);

  const uint32_t w = 64u, h = 48u;
  const size_t nv12_len = (size_t)w * (size_t)h * 3u / 2u;
  uint8_t* raw0 = (uint8_t*)malloc(nv12_len);
  uint8_t* raw1 = (uint8_t*)malloc(nv12_len);
  CHECK(raw0 != NULL && raw1 != NULL);
  memset(raw0, 180, (size_t)w * (size_t)h);
  memset(raw0 + (size_t)w * (size_t)h, 128, (size_t)w * (size_t)h / 2u);
  memset(raw1, 90, (size_t)w * (size_t)h);
  memset(raw1 + (size_t)w * (size_t)h, 140, (size_t)w * (size_t)h / 2u);

  FakeRingSlot slots[2];
  memset(slots, 0, sizeof(slots));
  for (int i = 0; i < 2; ++i) {
    slots[i].buf = (i == 0) ? raw0 : raw1;
    slots[i].len = nv12_len;
    slots[i].width = w;
    slots[i].height = h;
    slots[i].stride = w;
    slots[i].pixel_format = (uint8_t)NV_FRAME_PIXEL_FORMAT_NV12;
  }

  /* Frame 0: retained by `session->latest`, emitted with exact original pointers, 0 allocs. */
  NvVideoFrame f0;
  init_leased_nv12_frame(&slots[0], sid, 1000000000ull, 1ull, &f0);
  alloc_guard_begin();
  CHECK(nv_camera_linux_core_submit_leased_frame(core, sid, &f0) == NV_MOD_OK);
  uint64_t bytes = 0u;
  const uint64_t allocs0 = alloc_guard_end(&bytes);
#ifdef NV_CAM_HAS_ASAN
  CHECK(allocs0 == 0u && bytes == 0u);
#else
  (void)allocs0; (void)bytes;
#endif
  CHECK(spy.count == 1u && spy.last_lease_ctx == &slots[0]);
  CHECK(spy.last_plane_count == 2u);
  CHECK(spy.last_plane0 == raw0 && spy.last_plane1 == raw0 + (size_t)w * (size_t)h);
  CHECK(atomic_load(&slots[0].refcount) == 1u); /* Held by `session->latest` only. */
  CHECK(slots[0].retain_calls == 1u && slots[0].release_calls == 1u);

  /* Snapshot encodes directly from leased 2-plane NV12 `latest.frame` without copying into latest. */
  char snap_path[128];
  (void)snprintf(snap_path, sizeof(snap_path), "/tmp/nv_cam_zc_nv12_%ld.jpg", (long)getpid());
  NvC11WireWriter sw;
  nv_c11_writer_init(&sw);
  NvHybridSnapshotOptionsView sopts;
  memset(&sopts, 0, sizeof(sopts));
  sopts.format = NV_HYBRID_PHOTO_CAPTURE_FORMAT_JPEG;
  sopts.quality = 85u;
  sopts.has_output_path = true;
  sopts.output_path = nv_c11_str_view(snap_path);
  CHECK(nv_hybrid_camera_encode_snapshot_options(&sw, &sopts));
  const uint32_t maps_before_snap = slots[0].map_calls;
  AsyncRes res = {0u, 0};
  CHECK(ops->take_snapshot(ops->host_ctx, surf, 1ull, sid,
                           nv_c11_writer_data(&sw), nv_c11_writer_len(&sw),
                           &on_async, &res) == NV_MOD_OK);
  CHECK(res.calls == 1u && res.status == NV_MOD_OK);
  CHECK(slots[0].map_calls == maps_before_snap + 1u);
  CHECK(slots[0].unmap_calls == slots[0].map_calls);
  CHECK(atomic_load(&slots[0].refcount) == 1u);
  FILE* jf = fopen(snap_path, "rb");
  CHECK(jf != NULL);
  uint8_t hdr[2] = {0u, 0u}, trl[2] = {0u, 0u};
  CHECK(fread(hdr, 1u, 2u, jf) == 2u && hdr[0] == 0xFFu && hdr[1] == 0xD8u);
  CHECK(fseek(jf, -2L, SEEK_END) == 0 && fread(trl, 1u, 2u, jf) == 2u &&
        trl[0] == 0xFFu && trl[1] == 0xD9u);
  fclose(jf);
  (void)unlink(snap_path);
  nv_c11_writer_free(&sw);

  /* Frame 1 replaces `latest`, releasing slot 0 back to refcount == 0. */
  NvVideoFrame f1;
  init_leased_nv12_frame(&slots[1], sid, 1033333333ull, 2ull, &f1);
  alloc_guard_begin();
  CHECK(nv_camera_linux_core_submit_leased_frame(core, sid, &f1) == NV_MOD_OK);
  const uint64_t allocs1 = alloc_guard_end(&bytes);
#ifdef NV_CAM_HAS_ASAN
  CHECK(allocs1 == 0u && bytes == 0u);
#else
  (void)allocs1;
#endif
  CHECK(atomic_load(&slots[0].refcount) == 0u);
  CHECK(atomic_load(&slots[1].refcount) == 1u);
  CHECK(spy.last_plane0 == raw1 && spy.last_plane1 == raw1 + (size_t)w * (size_t)h);

  /* Steady state: 200 alternating leased frames -> 0 allocations, 0 copies, exact refcounts. */
  alloc_guard_begin();
  for (uint32_t i = 0u; i < 200u; ++i) {
    FakeRingSlot* s = &slots[i & 1u];
    CHECK(atomic_load(&s->refcount) == 0u);
    NvVideoFrame f;
    init_leased_nv12_frame(s, sid, 2000000000ull + (uint64_t)i * 16666666ull, 3ull + i, &f);
    CHECK(nv_camera_linux_core_submit_leased_frame(core, sid, &f) == NV_MOD_OK);
  }
  const uint64_t steady_allocs = alloc_guard_end(&bytes);
#ifdef NV_CAM_HAS_ASAN
  CHECK(steady_allocs == 0u && bytes == 0u);
#else
  (void)steady_allocs;
#endif

  /* Pause immediately releases the held latest leased slot (refcount == 0). */
  CHECK(ops->set_active(ops->host_ctx, surf, sid, 0u) == NV_MOD_OK);
  CHECK(atomic_load(&slots[0].refcount) == 0u && atomic_load(&slots[1].refcount) == 0u);

  nv_camera_linux_core_destroy(core);
  free(raw0);
  free(raw1);
}

static void test_pool_steady_state_zero_alloc(void) {
  FrameSpy spy;
  memset(&spy, 0, sizeof(spy));
  spy.map_on_cb = true;

  NvCameraLinuxCore* core = create_test_core(&spy);
  const NvSurfaceToken surf = {88u, 1u};
  const uint32_t sid = open_test_session(core, surf);

  uint8_t rgba[64u * 48u * 4u];
  memset(rgba, 0x5Au, sizeof(rgba));

  /* Warm 2 pool slots (current latest + incoming). */
  CHECK(nv_camera_linux_core_submit_synthetic_frame(
            core, sid, 64u, 48u, (uint8_t)NV_FRAME_PIXEL_FORMAT_RGBA8, rgba, sizeof(rgba),
            64u * 4u, 1000000000LL, false) == NV_MOD_OK);
  const uint8_t* ptr0 = spy.last_plane0;
  CHECK(ptr0 != NULL);
  CHECK(nv_camera_linux_core_submit_synthetic_frame(
            core, sid, 64u, 48u, (uint8_t)NV_FRAME_PIXEL_FORMAT_RGBA8, rgba, sizeof(rgba),
            64u * 4u, 1033333333LL, false) == NV_MOD_OK);
  const uint8_t* ptr1 = spy.last_plane0;
  CHECK(ptr1 != NULL && ptr1 != ptr0);

  /* Steady-state pooled frames allocate 0 bytes and reuse exact pointers {ptr0, ptr1}. */
  alloc_guard_begin();
  for (uint32_t i = 0u; i < 64u; ++i) {
    CHECK(nv_camera_linux_core_submit_synthetic_frame(
              core, sid, 64u, 48u, (uint8_t)NV_FRAME_PIXEL_FORMAT_RGBA8, rgba, sizeof(rgba),
              64u * 4u, 2000000000LL + (int64_t)i * 16666666LL, false) == NV_MOD_OK);
    CHECK(spy.last_plane0 == ptr0 || spy.last_plane0 == ptr1);
  }
  uint64_t bytes = 0u;
  const uint64_t allocs = alloc_guard_end(&bytes);
#ifdef NV_CAM_HAS_ASAN
  CHECK(allocs == 0u && bytes == 0u);
#else
  (void)allocs; (void)bytes;
#endif

  nv_camera_linux_core_destroy(core);
}

static uint64_t mono_ns(void) {
  struct timespec ts;
  clock_gettime(CLOCK_MONOTONIC, &ts);
  return (uint64_t)ts.tv_sec * 1000000000ull + (uint64_t)ts.tv_nsec;
}

static void maybe_run_1080p_benchmark(void) {
  const char* env = getenv("NV_CAM_BENCH");
  if (env == NULL || env[0] == '\0' || env[0] == '0') return;

  const uint32_t w = 1920u, h = 1080u;
  const size_t nv12_len = (size_t)w * (size_t)h * 3u / 2u; /* 3,110,400 bytes = 2.966 MiB */
  const uint32_t iters = 500u;

  uint8_t* src0 = (uint8_t*)malloc(nv12_len);
  uint8_t* src1 = (uint8_t*)malloc(nv12_len);
  uint8_t* latest_buf = (uint8_t*)malloc(nv12_len);
  CHECK(src0 != NULL && src1 != NULL && latest_buf != NULL);
  memset(src0, 0x77, nv12_len);
  memset(src1, 0x88, nv12_len);

  /* Baseline (pre-#3): calloc(CpuFrame) + malloc(nv12_len) + memcpy(frame) + memcpy(latest). */
  volatile uint8_t sink = 0u;
  const uint64_t t0 = mono_ns();
  for (uint32_t i = 0u; i < iters; ++i) {
    const uint8_t* s = (i & 1u) ? src1 : src0;
    uint8_t* box = (uint8_t*)calloc(1u, 128u);
    uint8_t* copy = (uint8_t*)malloc(nv12_len);
    CHECK(box != NULL && copy != NULL);
    memcpy(copy, s, nv12_len);
    memcpy(latest_buf, s, nv12_len);
    sink ^= copy[i & 4095u] ^ latest_buf[i & 4095u];
    free(copy);
    free(box);
  }
  const uint64_t before_ns = mono_ns() - t0;

  /* After (#3): zero-copy leased `NvVideoFrame` + refcounted `session->latest`. */
  FrameSpy spy;
  memset(&spy, 0, sizeof(spy));
  spy.map_on_cb = false;
  NvCameraLinuxCore* core = create_test_core(&spy);
  const uint32_t sid = open_test_session(core, (NvSurfaceToken){99u, 1u});

  FakeRingSlot slots[2];
  memset(slots, 0, sizeof(slots));
  for (int i = 0; i < 2; ++i) {
    slots[i].buf = (i == 0) ? src0 : src1;
    slots[i].len = nv12_len;
    slots[i].width = w;
    slots[i].height = h;
    slots[i].stride = w;
    slots[i].pixel_format = (uint8_t)NV_FRAME_PIXEL_FORMAT_NV12;
  }

  const uint64_t t1 = mono_ns();
  for (uint32_t i = 0u; i < iters; ++i) {
    FakeRingSlot* s = &slots[i & 1u];
    NvVideoFrame f;
    init_leased_nv12_frame(s, sid, (uint64_t)i * 16666666ull, 1ull + i, &f);
    CHECK(nv_camera_linux_core_submit_leased_frame(core, sid, &f) == NV_MOD_OK);
  }
  const uint64_t after_ns = mono_ns() - t1;

  const double before_us = (double)before_ns / (double)iters / 1000.0;
  const double after_ns_per = (double)after_ns / (double)iters;
  const double mib_per_frame = (double)(2u * nv12_len) / (1024.0 * 1024.0);
  printf(
      "BENCH linux_camera_1080p_nv12 (iters=%u, frame=%.2f MiB, sink=%u):\n"
      "  before (calloc+malloc+2x memcpy): %.2f us/frame (%.2f MiB copied/frame = %.1f MiB/s @30fps, %.1f MiB/s @60fps)\n"
      "  after  (leased zero-copy):        %.1f ns/frame (0 B alloc, 0 B copied)\n",
      iters, (double)nv12_len / (1024.0 * 1024.0), (unsigned)sink,
      before_us, mib_per_frame, mib_per_frame * 30.0, mib_per_frame * 60.0,
      after_ns_per);

  nv_camera_linux_core_destroy(core);
  free(latest_buf);
  free(src1);
  free(src0);
}

int main(void) {
#ifdef NV_CAM_HAS_ASAN
  CHECK(__sanitizer_install_malloc_and_free_hooks(&on_asan_malloc, &on_asan_free) == 1);
#endif
  test_zero_copy_leased_nv12_and_snapshot();
  test_pool_steady_state_zero_alloc();
  maybe_run_1080p_benchmark();
  puts("camera_linux_zero_copy_test: ALL PASSED");
  return 0;
}
