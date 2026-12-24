// Unit & concurrency stress tests for `nv::gpu_canvas::FrameStore` and `GpuSurfaceDirectHost`.
#include <nv/gpu_canvas/frame_store.hpp>
#include <nv/gpu_canvas/host.hpp>

#include "iosurface_fixture.hpp"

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
using nv::gpu_canvas::FrameStoreOptions;
using nv::gpu_canvas::GpuBackingMask;
using nv::gpu_canvas::GpuSurfaceDirectHost;
using nv::gpu_canvas::GpuSurfaceDirectRegistration;
using nv::gpu_canvas::kMaxSurfaceDimension;
using nv::gpu_canvas::wire_to_direct_gpu_surface_safe;
using nv::hybrid::CpuFrameDescriptor;
using nv::hybrid::GpuFrameDescriptor;
using nv::hybrid::GpuSurfaceBackingKind;
using nv::hybrid::GpuSurfaceCapabilities;
using nv::hybrid::GpuSurfacePixelFormat;

void test_invalid_cpu_inputs_rejected() {
  FrameStore store;
  const NvSurfaceToken owner{1u, 1u};
  std::vector<uint8_t> buf(64u, 0xABu);

  CpuFrameDescriptor d{};
  d.surfaceId = 0u;
  d.width = 4u;
  d.height = 4u;
  d.strideBytes = 16u;
  d.pixelFormat = GpuSurfacePixelFormat::Rgba8;
  CHECK(store.publish_cpu_frame(owner, d, buf) == NV_MOD_INVALID_ARG);

  d.surfaceId = 1u;
  d.width = 0u;
  CHECK(store.publish_cpu_frame(owner, d, buf) == NV_MOD_INVALID_ARG);
  d.width = 4u;
  d.height = 0u;
  CHECK(store.publish_cpu_frame(owner, d, buf) == NV_MOD_INVALID_ARG);

  d.width = kMaxSurfaceDimension + 1u;
  d.height = 1u;
  d.strideBytes = d.width * 4u;
  CHECK(store.publish_cpu_frame(owner, d, buf) == NV_MOD_INVALID_ARG);

  d.width = 4u;
  d.height = 4u;
  d.strideBytes = 12u;
  CHECK(store.publish_cpu_frame(owner, d, buf) == NV_MOD_INVALID_ARG);

  d.width = 4u;
  d.height = 16384u;
  d.strideBytes = std::numeric_limits<uint32_t>::max();
  CHECK(store.publish_cpu_frame(owner, d, buf) == NV_MOD_INVALID_ARG);

  d.width = 4u;
  d.height = 4u;
  d.strideBytes = 16u;
  CHECK(store.publish_cpu_frame(owner, d, std::span<const uint8_t>(buf.data(), 63u)) ==
        NV_MOD_INVALID_ARG);
  CHECK(store.publish_cpu_frame(owner, d, std::span<const uint8_t>{}) == NV_MOD_INVALID_ARG);

  CHECK(store.surface_count() == 0u);
  CHECK(store.latest(1u) == nullptr);
}

void test_cpu_publish_strided_uid_and_observers() {
  FrameStore store;
  std::atomic<int> obs_calls{0};
  std::atomic<uint32_t> last_sid{0u};
  const uint64_t obs_id = store.add_observer([&](uint32_t sid) {
    obs_calls.fetch_add(1, std::memory_order_relaxed);
    last_sid.store(sid, std::memory_order_relaxed);
    (void)store.latest(sid);
  });
  CHECK(obs_id != 0u);

  const NvSurfaceToken owner{7u, 2u};
  std::vector<uint8_t> strided(20u, 0u);
  strided[0] = 255u; strided[1] = 0u;   strided[2] = 0u; strided[3] = 255u;
  strided[4] = 0u;   strided[5] = 255u; strided[6] = 0u; strided[7] = 255u;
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
  std::fill(strided.begin(), strided.end(), uint8_t{0});

  CHECK(obs_calls.load() == 1);
  CHECK(last_sid.load() == 42u);

  const auto frame1 = store.latest(42u);
  CHECK(frame1 != nullptr);
  CHECK(frame1->uid() != 0u);
  CHECK(frame1->kind() == FrameKind::Cpu);
  CHECK(frame1->width() == 2u && frame1->height() == 2u);
  CHECK(frame1->stride_bytes() == 8u);
  CHECK(frame1->frame_seq() == 11u);
  const CpuPixelView view = frame1->map_cpu_readonly();
  CHECK(view.valid());
  CHECK(view.data()[0] == 255u && view.data()[1] == 0u && view.data()[2] == 0u);
  CHECK(view.data()[4] == 0u && view.data()[5] == 255u && view.data()[6] == 0u);
  CHECK(view.data()[8] == 0u && view.data()[9] == 0u && view.data()[10] == 255u);
  CHECK(view.data()[12] == 255u && view.data()[13] == 255u && view.data()[14] == 255u);

  // Publishing a second frame produces a strictly larger monotonic uid even with same frame_seq.
  std::vector<uint8_t> tight(16u, 0x33u);
  desc.strideBytes = 8u;
  CHECK(store.publish_cpu_frame(owner, desc, tight) == NV_MOD_OK);
  const auto frame2 = store.latest(42u);
  CHECK(frame2 != nullptr && frame2->uid() > frame1->uid());

  store.remove_surface(42u);
  CHECK(store.latest(42u) == nullptr);
  CHECK(obs_calls.load() == 3);

  store.remove_observer(obs_id);
  store.remove_surface(42u);
  CHECK(obs_calls.load() == 3);
}

void test_cross_surface_isolation_and_teardown() {
  FrameStore store;
  std::vector<uint8_t> px_a(16u, 0xAAu);
  std::vector<uint8_t> px_b(16u, 0xBBu);
  CpuFrameDescriptor d{};
  d.surfaceId = 100u;
  d.width = 2u;
  d.height = 2u;
  d.strideBytes = 8u;
  d.pixelFormat = GpuSurfacePixelFormat::Rgba8;
  d.frameSeq = 1u;

  const NvSurfaceToken surf_a_g1{10u, 1u};
  const NvSurfaceToken surf_a_g2{10u, 2u};
  const NvSurfaceToken surf_b{20u, 1u};

  // Surface A publishes surface_id 100.
  CHECK(store.publish_cpu_frame(surf_a_g1, d, px_a) == NV_MOD_OK);

  // Surface B MUST NOT overwrite or remove Surface A's active surface_id 100.
  d.frameSeq = 2u;
  CHECK(store.publish_cpu_frame(surf_b, d, px_b) == NV_MOD_PERMISSION_DENIED);
  CHECK(store.remove_surface(surf_b, 100u) == NV_MOD_PERMISSION_DENIED);
  const auto still_a = store.latest(100u);
  CHECK(still_a != nullptr && still_a->frame_seq() == 1u && still_a->cpu_bytes()[0] == 0xAAu);

  // Surface B is also rejected on GPU publish to Surface A's surface_id.
  GpuFrameDescriptor gdesc{};
  gdesc.surfaceId = 100u;
  gdesc.width = 2u;
  gdesc.height = 2u;
  gdesc.strideBytes = 8u;
  gdesc.pixelFormat = GpuSurfacePixelFormat::Bgra8;
#if defined(__APPLE__)
  gdesc.backingKind = GpuSurfaceBackingKind::Iosurface;
#elif defined(_WIN32)
  gdesc.backingKind = GpuSurfaceBackingKind::D3d11SharedHandle;
#elif defined(__linux__) && !defined(__ANDROID__)
  gdesc.backingKind = GpuSurfaceBackingKind::DmaBuf;
#else
  gdesc.backingKind = GpuSurfaceBackingKind::Iosurface;
#endif
  const int32_t gpu_st = store.publish_gpu_frame(surf_b, gdesc);
  CHECK(gpu_st == NV_MOD_PERMISSION_DENIED || gpu_st == NV_MOD_UNSUPPORTED);

  // Same surface A with newer reload_gen CAN supersede gen 1; stale gen 1 CANNOT clobber gen 2.
  d.frameSeq = 3u;
  CHECK(store.publish_cpu_frame(surf_a_g2, d, px_a) == NV_MOD_OK);
  CHECK(store.latest(100u)->frame_seq() == 3u);
  d.frameSeq = 4u;
  CHECK(store.publish_cpu_frame(surf_a_g1, d, px_a) == NV_MOD_PERMISSION_DENIED);
  CHECK(store.remove_surface(surf_a_g1, 100u) == NV_MOD_PERMISSION_DENIED);

  // Teardown of (10, gen=1) does NOT drop (10, gen=2); (10, gen=0) drops it.
  d.surfaceId = 200u;
  CHECK(store.publish_cpu_frame(surf_b, d, px_b) == NV_MOD_OK);
  store.on_surface_teardown(surf_a_g1);
  CHECK(store.latest(100u) != nullptr);
  store.on_surface_teardown(NvSurfaceToken{10u, 0u});
  CHECK(store.latest(100u) == nullptr);
  CHECK(store.latest(200u) != nullptr);

  // Once removed/torn down, Surface B can claim surface_id 100 cleanly.
  d.surfaceId = 100u;
  d.frameSeq = 5u;
  CHECK(store.publish_cpu_frame(surf_b, d, px_b) == NV_MOD_OK);
  CHECK(store.remove_surface(surf_b, 100u) == NV_MOD_OK);
  CHECK(store.latest(100u) == nullptr);
}

void test_toolkit_backing_mask_enforcement() {
  FrameStore cpu_only(FrameStoreOptions::cpu_only());
  const GpuSurfaceCapabilities caps = cpu_only.capabilities();
  CHECK(caps.supported);
  CHECK(caps.supportsCpuFallback);
  CHECK(!caps.supportsIosurface);
  CHECK(!caps.supportsD3d11SharedHandle);
  CHECK(!caps.supportsDmabuf);
  CHECK(!caps.supportsAhardwareBuffer);
  CHECK(caps.preferredBacking == GpuSurfaceBackingKind::CpuBuffer);

  GpuFrameDescriptor g{};
  g.surfaceId = 12u;
  g.width = 4u;
  g.height = 4u;
  g.strideBytes = 16u;
  g.pixelFormat = GpuSurfacePixelFormat::Bgra8;
  g.backingKind = GpuSurfaceBackingKind::Iosurface;
  CHECK(cpu_only.publish_gpu_frame(NvSurfaceToken{1u, 1u}, g) == NV_MOD_UNSUPPORTED);
  g.backingKind = GpuSurfaceBackingKind::DmaBuf;
  CHECK(cpu_only.publish_gpu_frame(NvSurfaceToken{1u, 1u}, g) == NV_MOD_UNSUPPORTED);
  g.backingKind = GpuSurfaceBackingKind::D3d11SharedHandle;
  CHECK(cpu_only.publish_gpu_frame(NvSurfaceToken{1u, 1u}, g) == NV_MOD_UNSUPPORTED);
}

void test_os_gpu_handle_lifecycle() {
  FrameStore store;
  const NvSurfaceToken owner{3u, 1u};

  GpuFrameDescriptor bad{};
  bad.surfaceId = 9u;
  bad.width = 4u;
  bad.height = 4u;
  bad.strideBytes = 16u;
  bad.pixelFormat = GpuSurfacePixelFormat::Bgra8;
  bad.backingKind = GpuSurfaceBackingKind::CpuBuffer;
  CHECK(store.publish_gpu_frame(owner, bad) == NV_MOD_UNSUPPORTED);

#if defined(__APPLE__)
  const int32_t w = 4, h = 4, bpe = 4, bpr = 16;
  const uint32_t fmt = nv::gpu_canvas::testing::kPixelFormat32Bgra;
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
    base[0] = 10u; base[1] = 180u; base[2] = 240u; base[3] = 255u;
    CHECK(IOSurfaceUnlock(surf, 0, nullptr) == KERN_SUCCESS);

    const CFIndex rc_before = CFGetRetainCount(surf);
    CHECK(!IOSurfaceIsInUse(surf));

    // 1) Publish via raw_handle with aux_handle = 0 (CFRetain + IOSurfaceIncrementUseCount).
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
    CHECK(IOSurfaceIsInUse(surf));
    store.remove_surface(50u);
    CHECK(CFGetRetainCount(surf) == rc_before);
    CHECK(!IOSurfaceIsInUse(surf));

    // 2) Non-zero invalid aux_handle MUST fall back to valid raw_handle instead of failing!
    GpuFrameDescriptor fb_desc = raw_desc;
    fb_desc.surfaceId = 52u;
    fb_desc.auxHandle = 0x7FFFFFFFu;  // non-existent IOSurfaceID
    CHECK(store.publish_gpu_frame(owner, fb_desc) == NV_MOD_OK);
    CHECK(IOSurfaceIsInUse(surf));
    store.remove_surface(52u);
    CHECK(!IOSurfaceIsInUse(surf));

    // 3) Reject oversized requested dimensions against smaller IOSurface.
    GpuFrameDescriptor bad_dim = raw_desc;
    bad_dim.surfaceId = 53u;
    bad_dim.width = 16u;
    CHECK(store.publish_gpu_frame(owner, bad_dim) == NV_MOD_INVALID_ARG);
    CHECK(!IOSurfaceIsInUse(surf));

    // 4) Publish via aux_handle = IOSurfaceGetID + raw_handle fallback + dlclose release.
    GpuFrameDescriptor id_desc = raw_desc;
    id_desc.surfaceId = 51u;
    id_desc.auxHandle = static_cast<uint64_t>(IOSurfaceGetID(surf));
    id_desc.frameSeq = 2u;
    CHECK(store.publish_gpu_frame(owner, id_desc) == NV_MOD_OK);
    CFRelease(surf);

    const auto retained = store.latest(51u);
    CHECK(retained != nullptr && retained->kind() == FrameKind::IoSurface);
    CHECK(retained->iosurface_handle() != nullptr);
    CHECK(IOSurfaceIsInUse(reinterpret_cast<IOSurfaceRef>(retained->iosurface_handle())));
    {
      const CpuPixelView mapped = retained->map_cpu_readonly();
      CHECK(mapped.valid() && mapped.width() == 4u && mapped.height() == 4u);
      CHECK(mapped.data()[0] == 10u && mapped.data()[1] == 180u &&
            mapped.data()[2] == 240u && mapped.data()[3] == 255u);
    }
    store.remove_surface(51u);
    CHECK(store.latest(51u) == nullptr);
  }
#elif defined(_WIN32)
  // Reject INVALID_HANDLE_VALUE and Win32 pseudo-handles (-1 current process, -2 current thread).
  GpuFrameDescriptor pseudo{};
  pseudo.surfaceId = 59u;
  pseudo.width = 4u;
  pseudo.height = 4u;
  pseudo.strideBytes = 16u;
  pseudo.backingKind = GpuSurfaceBackingKind::D3d11SharedHandle;
  pseudo.pixelFormat = GpuSurfacePixelFormat::Bgra8;
  pseudo.rawHandle = static_cast<uint64_t>(reinterpret_cast<uintptr_t>(INVALID_HANDLE_VALUE));
  CHECK(store.publish_gpu_frame(owner, pseudo) == NV_MOD_INVALID_ARG);
  pseudo.rawHandle = static_cast<uint64_t>(reinterpret_cast<uintptr_t>(::GetCurrentProcess()));
  CHECK(store.publish_gpu_frame(owner, pseudo) == NV_MOD_INVALID_ARG);
  pseudo.rawHandle = static_cast<uint64_t>(reinterpret_cast<uintptr_t>(::GetCurrentThread()));
  CHECK(store.publish_gpu_frame(owner, pseudo) == NV_MOD_INVALID_ARG);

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
    ::CloseHandle(ev);
    const auto retained = store.latest(60u);
    CHECK(retained != nullptr && retained->win_shared_handle() != nullptr);
    DWORD flags = 0u;
    CHECK(::GetHandleInformation(retained->win_shared_handle(), &flags) != 0);
    store.remove_surface(60u);
  }
#elif defined(__linux__) && !defined(__ANDROID__)
  // Reject rawHandle == 0 (stdin) and strideBytes < width * 4.
  GpuFrameDescriptor bad_dmabuf{};
  bad_dmabuf.surfaceId = 69u;
  bad_dmabuf.width = 4u;
  bad_dmabuf.height = 4u;
  bad_dmabuf.strideBytes = 16u;
  bad_dmabuf.backingKind = GpuSurfaceBackingKind::DmaBuf;
  bad_dmabuf.pixelFormat = GpuSurfacePixelFormat::Bgra8;
  bad_dmabuf.rawHandle = 0u;
  CHECK(store.publish_gpu_frame(owner, bad_dmabuf) == NV_MOD_INVALID_ARG);

  int fds[2] = {-1, -1};
  CHECK(::pipe(fds) == 0);
  if (fds[0] >= 0) {
    GpuFrameDescriptor d{};
    d.surfaceId = 70u;
    d.width = 4u;
    d.height = 4u;
    d.strideBytes = 12u;  // < 4 * 4
    d.backingKind = GpuSurfaceBackingKind::DmaBuf;
    d.pixelFormat = GpuSurfacePixelFormat::Bgra8;
    d.frameSeq = 1u;
    d.rawHandle = static_cast<uint64_t>(fds[0]);
    CHECK(store.publish_gpu_frame(owner, d) == NV_MOD_INVALID_ARG);

    d.strideBytes = 16u;
    CHECK(store.publish_gpu_frame(owner, d) == NV_MOD_OK);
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

void test_direct_ffi_and_wire_safe_bridge() {
  GpuSurfaceDirectHost host;
  GpuSurfaceDirectRegistration reg(host);
  const NvModGpuSurfaceHostOps* ops = reg.ops();
  CHECK(ops != nullptr);
  CHECK(ops->interface_id == NV_MOD_GPU_SURFACE_SERVICE_ID);

  // Direct local call succeeds & enforces owner_surface isolation.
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
  CHECK(ops->remove_surface(ops->host_ctx, NvSurfaceToken{2u, 1u}, 5u) == NV_MOD_PERMISSION_DENIED);
  CHECK(ops->remove_surface(ops->host_ctx, NvSurfaceToken{1u, 1u}, 0u) == NV_MOD_INVALID_ARG);
  CHECK(ops->remove_surface(ops->host_ctx, NvSurfaceToken{1u, 1u}, 5u) == NV_MOD_OK);
  CHECK(host.frame_store()->latest(5u) == nullptr);

  // Remote wire bridge: CAPABILITIES strips all local GPU handle capabilities.
  struct WireReply {
    int32_t status = -999;
    std::vector<uint8_t> bytes;
  };
  auto on_done = [](void* ctx, uint64_t, int32_t status, const uint8_t* ptr, size_t len) noexcept {
    auto* r = static_cast<WireReply*>(ctx);
    r->status = status;
    r->bytes.assign(ptr, ptr + len);
  };

  WireReply caps_reply{};
  CHECK(wire_to_direct_gpu_surface_safe(ops, NvSurfaceToken{1u, 1u}, 1u,
                                        NV_MOD_GPU_SURFACE_METHOD_CAPABILITIES, nullptr, 0u,
                                        on_done, &caps_reply) == NV_MOD_OK);
  CHECK(caps_reply.status == NV_MOD_OK);
  nv::host::WireReader cr(caps_reply.bytes);
  const GpuSurfaceCapabilities wire_caps = GpuSurfaceCapabilities::decode_wire(cr);
  CHECK(cr.require_end());
  CHECK(wire_caps.supported && wire_caps.supportsCpuFallback);
  CHECK(!wire_caps.supportsIosurface && !wire_caps.supportsD3d11SharedHandle &&
        !wire_caps.supportsDmabuf && !wire_caps.supportsAhardwareBuffer);
  CHECK(wire_caps.preferredBacking == GpuSurfaceBackingKind::CpuBuffer);

  // Remote wire bridge: PUBLISH_GPU_FRAME with arbitrary remote pointer MUST return
  // NV_MOD_UNSUPPORTED without dereferencing rawHandle!
  nv::host::WireWriter gw;
  GpuFrameDescriptor fake_gpu{};
  fake_gpu.surfaceId = 7u;
  fake_gpu.width = 4u;
  fake_gpu.height = 4u;
  fake_gpu.strideBytes = 16u;
  fake_gpu.backingKind = GpuSurfaceBackingKind::Iosurface;
  fake_gpu.pixelFormat = GpuSurfacePixelFormat::Bgra8;
  fake_gpu.rawHandle = 0xDEAD0000BEEF0000ULL;
  fake_gpu.auxHandle = 0u;
  fake_gpu.encode_wire(gw);
  WireReply gpu_reply{};
  CHECK(wire_to_direct_gpu_surface_safe(ops, NvSurfaceToken{1u, 1u}, 2u,
                                        NV_MOD_GPU_SURFACE_METHOD_PUBLISH_GPU_FRAME,
                                        gw.bytes().data(), gw.bytes().size(), on_done,
                                        &gpu_reply) == NV_MOD_UNSUPPORTED);
  CHECK(host.frame_store()->latest(7u) == nullptr);

  // Remote wire bridge: PUBLISH_CPU_FRAME succeeds over wire.
  nv::host::WireWriter cw;
  CpuFrameDescriptor::from_abi(cdesc).encode_wire(cw);
  cw.put_bytes(px);
  WireReply cpu_reply{};
  CHECK(wire_to_direct_gpu_surface_safe(ops, NvSurfaceToken{9u, 3u}, 3u,
                                        NV_MOD_GPU_SURFACE_METHOD_PUBLISH_CPU_FRAME,
                                        cw.bytes().data(), cw.bytes().size(), on_done,
                                        &cpu_reply) == NV_MOD_OK);
  CHECK(cpu_reply.status == NV_MOD_OK);
  CHECK(host.frame_store()->latest(5u) != nullptr);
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
        // Each producer thread owns its own disjoint surface_id to respect owner_surface isolation.
        d.surfaceId = 1u + t;
        d.width = 4u;
        d.height = 4u;
        d.strideBytes = 16u;
        d.pixelFormat = GpuSurfacePixelFormat::Rgba8;
        d.frameSeq = seq;
        px[0] = static_cast<uint8_t>(seq & 0xFFu);
        const NvSurfaceToken tok{1u + t, 1u};
        CHECK(store.publish_cpu_frame(tok, d, px) == NV_MOD_OK);
        if ((seq % 37u) == 0u) {
          CHECK(store.remove_surface(tok, d.surfaceId) == NV_MOD_OK);
        }
      }
    });
  }

  std::thread reader([&]() {
    while (!stop.load(std::memory_order_relaxed)) {
      for (uint32_t sid = 1u; sid <= 3u; ++sid) {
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
  test_cpu_publish_strided_uid_and_observers();
  test_cross_surface_isolation_and_teardown();
  test_toolkit_backing_mask_enforcement();
  test_os_gpu_handle_lifecycle();
  test_direct_ffi_and_wire_safe_bridge();
  test_concurrent_publish_read_stress();
  if (g_failures > 0) {
    std::fprintf(stderr, "gpu_canvas_frame_store_test: %d failure(s)\n", g_failures);
    return 1;
  }
  std::printf("gpu_canvas_frame_store_test: OK\n");
  return 0;
}
