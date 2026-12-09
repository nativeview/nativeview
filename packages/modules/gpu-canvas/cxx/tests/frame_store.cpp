// Unit & concurrency stress tests for `nv::gpu_canvas::FrameStore` and `GpuSurfaceDirectHost`.
#include <nv/gpu_canvas/frame_store.hpp>
#include <nv/gpu_canvas/host.hpp>

#include <atomic>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <limits>
#include <thread>
#include <vector>

#if defined(__APPLE__)
#include <CoreFoundation/CoreFoundation.h>
#include <IOSurface/IOSurfaceRef.h>
#elif defined(_WIN32)
#ifndef NOMINMAX
#define NOMINMAX 1
#endif
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN 1
#endif
#include <windows.h>
#elif defined(__linux__) && !defined(__ANDROID__)
#include <fcntl.h>
#include <unistd.h>
#endif

namespace {

int g_failures = 0;

#define CHECK(cond)                                                              \
  do {                                                                           \
    if (!(cond)) {                                                               \
      std::fprintf(stderr, "FAIL %s:%d: %s\n", __FILE__, __LINE__, #cond);       \
      ++g_failures;                                                              \
    }                                                                            \
  } while (false)

using nv::gpu_canvas::CpuPixelView;
using nv::gpu_canvas::FrameKind;
using nv::gpu_canvas::FrameStore;
using nv::gpu_canvas::GpuSurfaceDirectHost;
using nv::gpu_canvas::kMaxSurfaceDimension;
using nv::hybrid::CpuFrameDescriptor;
using nv::hybrid::GpuFrameDescriptor;
using nv::hybrid::GpuSurfaceBackingKind;
using nv::hybrid::GpuSurfaceHostRegistration;
using nv::hybrid::GpuSurfacePixelFormat;

void test_invalid_cpu_inputs_rejected() {
  FrameStore store;
  const NvSurfaceToken owner{1u, 1u};
  std::vector<uint8_t> buf(64u, 0xABu);

  // Zero surface_id
  CpuFrameDescriptor d{};
  d.surfaceId = 0u;
  d.width = 4u;
  d.height = 4u;
  d.strideBytes = 16u;
  d.pixelFormat = GpuSurfacePixelFormat::Rgba8;
  CHECK(store.publish_cpu_frame(owner, d, buf) == NV_MOD_INVALID_ARG);

  // Zero width / height
  d.surfaceId = 1u;
  d.width = 0u;
  CHECK(store.publish_cpu_frame(owner, d, buf) == NV_MOD_INVALID_ARG);
  d.width = 4u;
  d.height = 0u;
  CHECK(store.publish_cpu_frame(owner, d, buf) == NV_MOD_INVALID_ARG);

  // Exceeding max dimension
  d.width = kMaxSurfaceDimension + 1u;
  d.height = 1u;
  d.strideBytes = d.width * 4u;
  CHECK(store.publish_cpu_frame(owner, d, buf) == NV_MOD_INVALID_ARG);

  // Stride too small (< width * 4)
  d.width = 4u;
  d.height = 4u;
  d.strideBytes = 12u;
  CHECK(store.publish_cpu_frame(owner, d, buf) == NV_MOD_INVALID_ARG);

  // Overflowing stride * height
  d.width = 4u;
  d.height = 16384u;
  d.strideBytes = std::numeric_limits<uint32_t>::max();
  CHECK(store.publish_cpu_frame(owner, d, buf) == NV_MOD_INVALID_ARG);

  // Truncated pixel span
  d.width = 4u;
  d.height = 4u;
  d.strideBytes = 16u;
  CHECK(store.publish_cpu_frame(owner, d, std::span<const uint8_t>(buf.data(), 63u)) ==
        NV_MOD_INVALID_ARG);
  CHECK(store.publish_cpu_frame(owner, d, std::span<const uint8_t>{}) == NV_MOD_INVALID_ARG);

  CHECK(store.surface_count() == 0u);
  CHECK(store.latest(1u) == nullptr);
}

void test_cpu_publish_strided_and_observers() {
  FrameStore store;
  std::atomic<int> obs_calls{0};
  std::atomic<uint32_t> last_sid{0u};
  const uint64_t obs_id = store.add_observer([&](uint32_t sid) {
    obs_calls.fetch_add(1, std::memory_order_relaxed);
    last_sid.store(sid, std::memory_order_relaxed);
    // Re-entrant read inside observer must never deadlock.
    (void)store.latest(sid);
  });
  CHECK(obs_id != 0u);

  const NvSurfaceToken owner{7u, 2u};
  // 2x2 RGBA8 with stride 12 (4 bytes padding on row 0; caller provides exact minimum 12 + 8 = 20).
  std::vector<uint8_t> strided(20u, 0u);
  // Row 0: pixel (0,0) = red, (1,0) = green
  strided[0] = 255u; strided[1] = 0u;   strided[2] = 0u; strided[3] = 255u;
  strided[4] = 0u;   strided[5] = 255u; strided[6] = 0u; strided[7] = 255u;
  // Row 1 starts at offset 12: pixel (0,1) = blue, (1,1) = white
  strided[12] = 0u;   strided[13] = 0u;   strided[14] = 255u; strided[15] = 255u;
  strided[16] = 255u; strided[17] = 255u; strided[18] = 255u; strided[19] = 255u;

  CpuFrameDescriptor desc{};
  desc.surfaceId = 42u;
  desc.width = 2u;
  desc.height = 2u;
  desc.strideBytes = 12u;
  desc.pixelFormat = GpuSurfacePixelFormat::Rgba8;
  desc.frameSeq = 11u;

  CHECK(store.publish_cpu_frame(owner, desc, strided) == NV_MOD_OK);
  // Mutate producer buffer immediately after publish to prove copy isolation.
  std::fill(strided.begin(), strided.end(), 0u);

  CHECK(obs_calls.load() == 1);
  CHECK(last_sid.load() == 42u);

  const auto frame = store.latest(42u);
  CHECK(frame != nullptr);
  CHECK(frame->kind() == FrameKind::Cpu);
  CHECK(frame->width() == 2u && frame->height() == 2u);
  CHECK(frame->stride_bytes() == 8u);  // compacted cleanly
  CHECK(frame->frame_seq() == 11u);
  const CpuPixelView view = frame->map_cpu_readonly();
  CHECK(view.valid());
  CHECK(view.data()[0] == 255u && view.data()[1] == 0u && view.data()[2] == 0u);
  CHECK(view.data()[4] == 0u && view.data()[5] == 255u && view.data()[6] == 0u);
  CHECK(view.data()[8] == 0u && view.data()[9] == 0u && view.data()[10] == 255u);
  CHECK(view.data()[12] == 255u && view.data()[13] == 255u && view.data()[14] == 255u);

  store.remove_surface(42u);
  CHECK(store.latest(42u) == nullptr);
  CHECK(obs_calls.load() == 2);

  store.remove_observer(obs_id);
  store.remove_surface(42u);
  CHECK(obs_calls.load() == 2);
}

void test_surface_teardown_isolation() {
  FrameStore store;
  std::vector<uint8_t> px(16u, 0xCCu);
  CpuFrameDescriptor d{};
  d.width = 2u;
  d.height = 2u;
  d.strideBytes = 8u;
  d.pixelFormat = GpuSurfacePixelFormat::Rgba8;

  // Surface token A (surface_id=10, gen=1) publishes sid 100 and 101.
  d.surfaceId = 100u; d.frameSeq = 1u;
  CHECK(store.publish_cpu_frame(NvSurfaceToken{10u, 1u}, d, px) == NV_MOD_OK);
  d.surfaceId = 101u; d.frameSeq = 2u;
  CHECK(store.publish_cpu_frame(NvSurfaceToken{10u, 1u}, d, px) == NV_MOD_OK);
  // Surface token A next gen (surface_id=10, gen=2) publishes sid 102.
  d.surfaceId = 102u; d.frameSeq = 3u;
  CHECK(store.publish_cpu_frame(NvSurfaceToken{10u, 2u}, d, px) == NV_MOD_OK);
  // Surface token B (surface_id=20, gen=1) publishes sid 200.
  d.surfaceId = 200u; d.frameSeq = 4u;
  CHECK(store.publish_cpu_frame(NvSurfaceToken{20u, 1u}, d, px) == NV_MOD_OK);

  // Teardown of (10, gen=1) drops 100 and 101 only; leaves (10, gen=2) and (20, gen=1).
  store.on_surface_teardown(NvSurfaceToken{10u, 1u});
  CHECK(store.latest(100u) == nullptr);
  CHECK(store.latest(101u) == nullptr);
  CHECK(store.latest(102u) != nullptr);
  CHECK(store.latest(200u) != nullptr);

  // Teardown of (10, gen=0) drops all remaining generations for surface 10.
  store.on_surface_teardown(NvSurfaceToken{10u, 0u});
  CHECK(store.latest(102u) == nullptr);
  CHECK(store.latest(200u) != nullptr);
}

void test_os_gpu_handle_lifecycle() {
  FrameStore store;
  const NvSurfaceToken owner{3u, 1u};

  // Unsupported backing kind must return NV_MOD_UNSUPPORTED so Rust falls back cleanly.
  GpuFrameDescriptor bad{};
  bad.surfaceId = 9u;
  bad.width = 4u;
  bad.height = 4u;
  bad.strideBytes = 16u;
  bad.pixelFormat = GpuSurfacePixelFormat::Bgra8;
  bad.backingKind = GpuSurfaceBackingKind::CpuBuffer;
  CHECK(store.publish_gpu_frame(owner, bad) == NV_MOD_UNSUPPORTED);

#if defined(__APPLE__)
  // Allocate real IOSurface, publish via aux_handle (IOSurfaceID) AND raw_handle fallback, verify
  // CFGetRetainCount increments and producer CFRelease (dlclose simulation) leaves valid pixels!
  const int32_t w = 4, h = 4, bpe = 4, bpr = 16;
  const uint32_t fmt = 'BGRA';
  CFNumberRef cf_w = CFNumberCreate(kCFAllocatorDefault, kCFNumberSInt32Type, &w);
  CFNumberRef cf_h = CFNumberCreate(kCFAllocatorDefault, kCFNumberSInt32Type, &h);
  CFNumberRef cf_bpe = CFNumberCreate(kCFAllocatorDefault, kCFNumberSInt32Type, &bpe);
  CFNumberRef cf_bpr = CFNumberCreate(kCFAllocatorDefault, kCFNumberSInt32Type, &bpr);
  CFNumberRef cf_fmt = CFNumberCreate(kCFAllocatorDefault, kCFNumberSInt32Type, &fmt);
  const void* keys[] = {kIOSurfaceWidth, kIOSurfaceHeight, kIOSurfaceBytesPerElement,
                        kIOSurfaceBytesPerRow, kIOSurfacePixelFormat};
  const void* vals[] = {cf_w, cf_h, cf_bpe, cf_bpr, cf_fmt};
  CFDictionaryRef dict = CFDictionaryCreate(kCFAllocatorDefault, keys, vals, 5,
                                            &kCFTypeDictionaryKeyCallBacks,
                                            &kCFTypeDictionaryValueCallBacks);
  CFRelease(cf_w); CFRelease(cf_h); CFRelease(cf_bpe); CFRelease(cf_bpr); CFRelease(cf_fmt);
  IOSurfaceRef surf = IOSurfaceCreate(dict);
  CFRelease(dict);
  CHECK(surf != nullptr);

  if (surf != nullptr) {
    CHECK(IOSurfaceLock(surf, 0, nullptr) == KERN_SUCCESS);
    auto* base = static_cast<uint8_t*>(IOSurfaceGetBaseAddress(surf));
    const size_t stride = IOSurfaceGetBytesPerRow(surf);
    // Write distinctive BGRA pixel at (0,0): B=10, G=180, R=240, A=255.
    base[0] = 10u; base[1] = 180u; base[2] = 240u; base[3] = 255u;
    CHECK(IOSurfaceUnlock(surf, 0, nullptr) == KERN_SUCCESS);

    const CFIndex rc_before = CFGetRetainCount(surf);

    // 1) Publish via raw_handle with aux_handle = 0 (CFRetain path).
    GpuFrameDescriptor raw_desc{};
    raw_desc.surfaceId = 50u;
    raw_desc.width = 4u;
    raw_desc.height = 4u;
    raw_desc.strideBytes = static_cast<uint32_t>(stride);
    raw_desc.backingKind = GpuSurfaceBackingKind::Iosurface;
    raw_desc.pixelFormat = GpuSurfacePixelFormat::Bgra8;
    raw_desc.frameSeq = 1u;
    raw_desc.rawHandle = static_cast<uint64_t>(reinterpret_cast<uintptr_t>(surf));
    raw_desc.auxHandle = 0u;
    CHECK(store.publish_gpu_frame(owner, raw_desc) == NV_MOD_OK);
    CHECK(CFGetRetainCount(surf) == rc_before + 1);
    store.remove_surface(50u);
    CHECK(CFGetRetainCount(surf) == rc_before);

    // 2) Publish via aux_handle = IOSurfaceGetID (IOSurfaceLookup path) + dlclose release.
    GpuFrameDescriptor id_desc = raw_desc;
    id_desc.surfaceId = 51u;
    id_desc.rawHandle = 0u;
    id_desc.auxHandle = static_cast<uint64_t>(IOSurfaceGetID(surf));
    id_desc.frameSeq = 2u;
    CHECK(store.publish_gpu_frame(owner, id_desc) == NV_MOD_OK);
    // Producer drops its reference completely (dlclose simulation).
    CFRelease(surf);

    const auto retained = store.latest(51u);
    CHECK(retained != nullptr);
    CHECK(retained->kind() == FrameKind::IoSurface);
    CHECK(retained->iosurface_handle() != nullptr);
    {
      const CpuPixelView mapped = retained->map_cpu_readonly();
      CHECK(mapped.valid());
      CHECK(mapped.width() == 4u && mapped.height() == 4u);
      CHECK(mapped.data()[0] == 10u && mapped.data()[1] == 180u &&
            mapped.data()[2] == 240u && mapped.data()[3] == 255u);
    }
    store.remove_surface(51u);
    CHECK(store.latest(51u) == nullptr);
  }
#elif defined(_WIN32)
  HANDLE ev = ::CreateEventW(nullptr, TRUE, FALSE, nullptr);
  CHECK(ev != nullptr);
  if (ev != nullptr) {
    GpuFrameDescriptor d{};
    d.surfaceId = 60u;
    d.width = 4u;
    d.height = 4u;
    d.strideBytes = 16u;
    d.backingKind = GpuSurfaceBackingKind::D3d11SharedHandle;
    d.pixelFormat = GpuSurfacePixelFormat::Bgra8;
    d.frameSeq = 1u;
    d.rawHandle = static_cast<uint64_t>(reinterpret_cast<uintptr_t>(ev));
    CHECK(store.publish_gpu_frame(owner, d) == NV_MOD_OK);
    // Close producer handle immediately (dlclose simulation).
    ::CloseHandle(ev);
    const auto retained = store.latest(60u);
    CHECK(retained != nullptr && retained->win_shared_handle() != nullptr);
    DWORD flags = 0u;
    CHECK(::GetHandleInformation(retained->win_shared_handle(), &flags) != 0);
    store.remove_surface(60u);
  }
#elif defined(__linux__) && !defined(__ANDROID__)
  int fds[2] = {-1, -1};
  CHECK(::pipe(fds) == 0);
  if (fds[0] >= 0) {
    GpuFrameDescriptor d{};
    d.surfaceId = 70u;
    d.width = 4u;
    d.height = 4u;
    d.strideBytes = 16u;
    d.backingKind = GpuSurfaceBackingKind::DmaBuf;
    d.pixelFormat = GpuSurfacePixelFormat::Bgra8;
    d.frameSeq = 1u;
    d.rawHandle = static_cast<uint64_t>(fds[0]);
    CHECK(store.publish_gpu_frame(owner, d) == NV_MOD_OK);
    // Close producer fds immediately (dlclose simulation).
    ::close(fds[0]);
    ::close(fds[1]);
    const auto retained = store.latest(70u);
    CHECK(retained != nullptr && retained->dmabuf_fd() >= 0);
    const int fd_flags = ::fcntl(retained->dmabuf_fd(), F_GETFD);
    CHECK(fd_flags >= 0 && (fd_flags & FD_CLOEXEC) != 0);
    store.remove_surface(70u);
  }
#endif
}

void test_direct_ffi_host_thunks() {
  GpuSurfaceDirectHost host;
  GpuSurfaceHostRegistration reg(host);
  const NvModGpuSurfaceHostOps* ops = reg.ops();
  CHECK(ops != nullptr);
  CHECK(ops->interface_id == NV_MOD_GPU_SURFACE_SERVICE_ID);

  NvHybridGpuSurfaceCapabilities caps{};
  CHECK(ops->capabilities(ops->host_ctx, NvSurfaceToken{1u, 1u}, &caps) == NV_MOD_OK);
  CHECK(caps.supported);
  CHECK(caps.supports_cpu_fallback);

  std::vector<uint8_t> px(16u, 0x55u);
  NvHybridCpuFrameDescriptor cdesc{};
  cdesc.surface_id = 5u;
  cdesc.width = 2u;
  cdesc.height = 2u;
  cdesc.stride_bytes = 8u;
  cdesc.pixel_format = NV_HYBRID_GPU_SURFACE_PIXEL_FORMAT_RGBA8;
  cdesc.frame_seq = 9u;
  CHECK(ops->publish_cpu_frame(ops->host_ctx, NvSurfaceToken{1u, 1u}, cdesc, px.data(),
                               px.size()) == NV_MOD_OK);
  CHECK(host.frame_store()->latest(5u) != nullptr);

  // Invalid surface_id == 0 on remove_surface returns NV_MOD_INVALID_ARG.
  CHECK(ops->remove_surface(ops->host_ctx, NvSurfaceToken{1u, 1u}, 0u) == NV_MOD_INVALID_ARG);
  CHECK(ops->remove_surface(ops->host_ctx, NvSurfaceToken{1u, 1u}, 5u) == NV_MOD_OK);
  CHECK(host.frame_store()->latest(5u) == nullptr);

  // Publish again then invoke teardown thunk.
  CHECK(ops->publish_cpu_frame(ops->host_ctx, NvSurfaceToken{9u, 3u}, cdesc, px.data(),
                               px.size()) == NV_MOD_OK);
  ops->on_surface_teardown(ops->host_ctx, NvSurfaceToken{9u, 3u});
  CHECK(host.frame_store()->latest(5u) == nullptr);
}

void test_concurrent_publish_read_stress() {
  FrameStore store;
  std::atomic<bool> stop{false};
  std::atomic<uint64_t> reads{0u};

  const uint64_t obs = store.add_observer([&](uint32_t sid) {
    if (auto f = store.latest(sid)) {
      (void)f->frame_seq();
    }
  });

  std::vector<std::thread> threads;
  for (uint32_t t = 0u; t < 3u; ++t) {
    threads.emplace_back([&, t]() {
      std::vector<uint8_t> px(64u, static_cast<uint8_t>(t + 1u));
      for (uint64_t seq = 1u; seq <= 250u; ++seq) {
        CpuFrameDescriptor d{};
        d.surfaceId = 1u + (static_cast<uint32_t>(seq) % 4u);
        d.width = 4u;
        d.height = 4u;
        d.strideBytes = 16u;
        d.pixelFormat = GpuSurfacePixelFormat::Rgba8;
        d.frameSeq = seq;
        px[0] = static_cast<uint8_t>(seq & 0xFFu);
        (void)store.publish_cpu_frame(NvSurfaceToken{1u + t, 1u}, d, px);
        if ((seq % 37u) == 0u) {
          store.remove_surface(d.surfaceId);
        }
      }
    });
  }

  std::thread reader([&]() {
    while (!stop.load(std::memory_order_relaxed)) {
      for (uint32_t sid = 1u; sid <= 4u; ++sid) {
        if (auto f = store.latest(sid)) {
          const CpuPixelView v = f->map_cpu_readonly();
          if (v.valid()) {
            volatile uint8_t b = v.data()[0];
            (void)b;
            reads.fetch_add(1u, std::memory_order_relaxed);
          }
        }
      }
    }
  });

  for (auto& th : threads) th.join();
  stop.store(true, std::memory_order_relaxed);
  reader.join();
  store.remove_observer(obs);
  store.clear();
  CHECK(store.surface_count() == 0u);
  CHECK(reads.load() > 0u);
}

}  // namespace

int main() {
  test_invalid_cpu_inputs_rejected();
  test_cpu_publish_strided_and_observers();
  test_surface_teardown_isolation();
  test_os_gpu_handle_lifecycle();
  test_direct_ffi_host_thunks();
  test_concurrent_publish_read_stress();
  if (g_failures > 0) {
    std::fprintf(stderr, "gpu_canvas_frame_store_test: %d failure(s)\n", g_failures);
    return 1;
  }
  std::printf("gpu_canvas_frame_store_test: OK\n");
  return 0;
}
