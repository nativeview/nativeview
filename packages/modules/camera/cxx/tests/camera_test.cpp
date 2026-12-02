#include <nve/camera/CameraHybridAbi.generated.h>
#include <nve/camera/CameraHybridSpec.generated.hpp>
#include <nve/camera/nve_camera_tables.generated.h>
#include <nve/generated/nve_abi.generated.h>

#include <atomic>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>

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

}  // namespace

int main() {
  test_video_frame_abi_and_callbacks();
  test_generated_table_and_direct_ffi_constants();
  std::puts("nve_camera_test: ALL PASSED");
  return 0;
}
