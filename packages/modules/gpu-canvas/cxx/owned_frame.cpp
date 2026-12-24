// OS-kernel-retained `OwnedFrame` implementation (`IOSurface`, Win32 shared handle, Linux DMA-BUF,
// Android `AHardwareBuffer`, and validated CPU pixel buffers).
#include <nv/gpu_canvas/frame_store.hpp>

#include <algorithm>
#include <atomic>
#include <cstring>
#include <limits>
#include <utility>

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
#elif defined(__ANDROID__)
#include <dlfcn.h>
#elif defined(__linux__)
#include <fcntl.h>
#include <unistd.h>
#endif

namespace nv::gpu_canvas {

namespace {

using nv::hybrid::GpuSurfaceBackingKind;
using nv::hybrid::GpuSurfacePixelFormat;

std::atomic<uint64_t> g_next_frame_uid{1u};

bool valid_dimensions(uint32_t surface_id, uint32_t width, uint32_t height) noexcept {
  return surface_id != 0u && width > 0u && height > 0u && width <= kMaxSurfaceDimension &&
         height <= kMaxSurfaceDimension;
}

bool valid_pixel_format(GpuSurfacePixelFormat fmt) noexcept {
  return fmt == GpuSurfacePixelFormat::Bgra8 || fmt == GpuSurfacePixelFormat::Rgba8;
}

#if defined(__APPLE__)
void unlock_iosurface_readonly(const OwnedFrame* frame) noexcept {
  if (frame == nullptr) return;
  auto* surf = reinterpret_cast<IOSurfaceRef>(frame->iosurface_handle());
  if (surf != nullptr) {
    (void)IOSurfaceUnlock(surf, kIOSurfaceLockReadOnly, nullptr);
  }
}

bool validate_iosurface_geometry(IOSurfaceRef surf,
                                 uint32_t req_width,
                                 uint32_t req_height,
                                 uint32_t* out_bpr) noexcept {
  if (surf == nullptr) return false;
  if (IOSurfaceGetPlaneCount(surf) != 0u) return false;
  if (IOSurfaceGetBytesPerElement(surf) != 4u) return false;

  const size_t w = IOSurfaceGetWidth(surf);
  const size_t h = IOSurfaceGetHeight(surf);
  const size_t bpr = IOSurfaceGetBytesPerRow(surf);
  const size_t alloc_size = IOSurfaceGetAllocSize(surf);
  if (w == 0u || h == 0u || w > kMaxSurfaceDimension || h > kMaxSurfaceDimension) return false;
  if (w < req_width || h < req_height) return false;
  const uint64_t min_row = static_cast<uint64_t>(w) * 4u;
  if (bpr < min_row || bpr > static_cast<size_t>(std::numeric_limits<uint32_t>::max())) {
    return false;
  }
  if (bpr > alloc_size / h) return false;
  if (out_bpr != nullptr) {
    *out_bpr = static_cast<uint32_t>(bpr);
  }
  return true;
}

IOSurfaceRef retain_iosurface_from_raw(uint64_t raw_handle) noexcept {
  if (raw_handle == 0u) return nullptr;
  CFTypeRef cf = reinterpret_cast<CFTypeRef>(static_cast<uintptr_t>(raw_handle));
  if (CFGetTypeID(cf) != IOSurfaceGetTypeID()) {
    return nullptr;
  }
  CFRetain(cf);
  return reinterpret_cast<IOSurfaceRef>(const_cast<void*>(cf));
}
#endif

#if defined(__ANDROID__)
struct AhbApi {
  using AcquireFn = void (*)(void*);
  using ReleaseFn = void (*)(void*);
  AcquireFn acquire = nullptr;
  ReleaseFn release = nullptr;
};

const AhbApi& ahb_api() noexcept {
  static const AhbApi api = []() {
    AhbApi out{};
    void* lib = ::dlopen("libandroid.so", RTLD_NOW | RTLD_LOCAL);
    if (lib != nullptr) {
      out.acquire = reinterpret_cast<AhbApi::AcquireFn>(::dlsym(lib, "AHardwareBuffer_acquire"));
      out.release = reinterpret_cast<AhbApi::ReleaseFn>(::dlsym(lib, "AHardwareBuffer_release"));
    }
    return out;
  }();
  return api;
}
#endif

}  // namespace

namespace detail {

bool android_ahb_available() noexcept {
#if defined(__ANDROID__)
  const auto& api = ahb_api();
  return api.acquire != nullptr && api.release != nullptr;
#else
  return false;
#endif
}

}  // namespace detail

OwnedFrame::OwnedFrame() noexcept : uid_(g_next_frame_uid.fetch_add(1u, std::memory_order_relaxed)) {}

OwnedFrame::~OwnedFrame() noexcept {
#if defined(__APPLE__)
  if (iosurface_ != nullptr) {
    auto* surf = reinterpret_cast<IOSurfaceRef>(iosurface_);
    IOSurfaceDecrementUseCount(surf);
    CFRelease(reinterpret_cast<CFTypeRef>(surf));
    iosurface_ = nullptr;
  }
#elif defined(_WIN32)
  if (win_handle_ != nullptr) {
    (void)::CloseHandle(static_cast<HANDLE>(win_handle_));
    win_handle_ = nullptr;
  }
#elif defined(__ANDROID__)
  if (ahb_ != nullptr) {
    if (const auto& api = ahb_api(); api.release != nullptr) {
      api.release(ahb_);
    }
    ahb_ = nullptr;
  }
#elif defined(__linux__)
  if (dmabuf_fd_ >= 0) {
    (void)::close(dmabuf_fd_);
    dmabuf_fd_ = -1;
  }
#endif
}

CpuPixelView OwnedFrame::map_cpu_readonly() const noexcept {
  if (kind_ == FrameKind::Cpu) {
    if (cpu_pixels_.empty() || width_ == 0u || height_ == 0u ||
        static_cast<uint64_t>(stride_bytes_) < static_cast<uint64_t>(width_) * 4u) {
      return {};
    }
    const uint64_t need = static_cast<uint64_t>(stride_bytes_) * static_cast<uint64_t>(height_);
    if (cpu_pixels_.size() < need) return {};
    return CpuPixelView(shared_from_this(), cpu_pixels_.data(), width_, height_, stride_bytes_,
                        pixel_format_, nullptr);
  }
#if defined(__APPLE__)
  if (kind_ == FrameKind::IoSurface && iosurface_ != nullptr) {
    auto* surf = reinterpret_cast<IOSurfaceRef>(iosurface_);
    if (!validate_iosurface_geometry(surf, width_, height_, nullptr)) {
      return {};
    }
    if (IOSurfaceLock(surf, kIOSurfaceLockReadOnly, nullptr) != KERN_SUCCESS) {
      return {};
    }
    const auto* base = static_cast<const uint8_t*>(IOSurfaceGetBaseAddress(surf));
    const size_t w = IOSurfaceGetWidth(surf);
    const size_t h = IOSurfaceGetHeight(surf);
    const size_t bpr = IOSurfaceGetBytesPerRow(surf);
    const size_t alloc_size = IOSurfaceGetAllocSize(surf);
    if (base == nullptr || w == 0u || h == 0u || w > kMaxSurfaceDimension ||
        h > kMaxSurfaceDimension ||
        static_cast<uint64_t>(bpr) < static_cast<uint64_t>(w) * 4u ||
        bpr > static_cast<size_t>(std::numeric_limits<uint32_t>::max()) ||
        bpr > alloc_size / h) {
      (void)IOSurfaceUnlock(surf, kIOSurfaceLockReadOnly, nullptr);
      return {};
    }
    return CpuPixelView(shared_from_this(), base, static_cast<uint32_t>(w),
                        static_cast<uint32_t>(h), static_cast<uint32_t>(bpr), pixel_format_,
                        &unlock_iosurface_readonly);
  }
#endif
  return {};
}

int32_t OwnedFrame::create_cpu(NvSurfaceToken owner,
                               const nv::hybrid::CpuFrameDescriptor& desc,
                               std::span<const uint8_t> pixels,
                               std::shared_ptr<const OwnedFrame>& out_frame) {
  out_frame.reset();
  if (!valid_dimensions(desc.surfaceId, desc.width, desc.height) ||
      !valid_pixel_format(desc.pixelFormat)) {
    return NV_MOD_INVALID_ARG;
  }
  const uint64_t min_row = static_cast<uint64_t>(desc.width) * 4u;
  if (static_cast<uint64_t>(desc.strideBytes) < min_row) {
    return NV_MOD_INVALID_ARG;
  }
  const uint64_t stride64 = static_cast<uint64_t>(desc.strideBytes);
  const uint64_t height64 = static_cast<uint64_t>(desc.height);
  if (stride64 > kMaxCpuFrameBytes ||
      height64 > (static_cast<uint64_t>(kMaxCpuFrameBytes) / std::max<uint64_t>(1u, min_row))) {
    return NV_MOD_INVALID_ARG;
  }
  const uint64_t required_bytes = stride64 * (height64 - 1u) + min_row;
  if (required_bytes > kMaxCpuFrameBytes || pixels.size() < required_bytes ||
      pixels.data() == nullptr) {
    return NV_MOD_INVALID_ARG;
  }

  auto frame = std::shared_ptr<OwnedFrame>(new OwnedFrame());
  frame->surface_id_ = desc.surfaceId;
  frame->width_ = desc.width;
  frame->height_ = desc.height;
  frame->frame_seq_ = desc.frameSeq;
  frame->pixel_format_ = desc.pixelFormat;
  frame->kind_ = FrameKind::Cpu;
  frame->owner_surface_ = nv::host::canonicalize_surface_token(owner);

  const uint64_t full_strided = stride64 * height64;
  if (full_strided <= kMaxCpuFrameBytes && pixels.size() >= full_strided) {
    frame->stride_bytes_ = desc.strideBytes;
    frame->cpu_pixels_.assign(pixels.data(), pixels.data() + static_cast<size_t>(full_strided));
  } else {
    const uint64_t tight_total = min_row * height64;
    frame->stride_bytes_ = static_cast<uint32_t>(min_row);
    frame->cpu_pixels_.resize(static_cast<size_t>(tight_total));
    for (uint64_t row = 0u; row < height64; ++row) {
      std::memcpy(frame->cpu_pixels_.data() + static_cast<size_t>(row * min_row),
                  pixels.data() + static_cast<size_t>(row * stride64),
                  static_cast<size_t>(min_row));
    }
  }

  out_frame = std::move(frame);
  return NV_MOD_OK;
}

int32_t OwnedFrame::create_gpu(NvSurfaceToken owner,
                               const nv::hybrid::GpuFrameDescriptor& desc,
                               std::shared_ptr<const OwnedFrame>& out_frame) {
  out_frame.reset();
  if (!valid_dimensions(desc.surfaceId, desc.width, desc.height) ||
      !valid_pixel_format(desc.pixelFormat)) {
    return NV_MOD_INVALID_ARG;
  }

  auto frame = std::shared_ptr<OwnedFrame>(new OwnedFrame());
  frame->surface_id_ = desc.surfaceId;
  frame->width_ = desc.width;
  frame->height_ = desc.height;
  frame->stride_bytes_ = desc.strideBytes;
  frame->frame_seq_ = desc.frameSeq;
  frame->pixel_format_ = desc.pixelFormat;
  frame->aux_handle_ = desc.auxHandle;
  frame->owner_surface_ = nv::host::canonicalize_surface_token(owner);

#if defined(__APPLE__)
  if (desc.backingKind != GpuSurfaceBackingKind::Iosurface) {
    return NV_MOD_UNSUPPORTED;
  }
  IOSurfaceRef surf = nullptr;
  if (desc.auxHandle != 0u) {
    if (desc.auxHandle > static_cast<uint64_t>(std::numeric_limits<uint32_t>::max())) {
      return NV_MOD_INVALID_ARG;
    }
    surf = IOSurfaceLookup(static_cast<IOSurfaceID>(desc.auxHandle));
    if (surf == nullptr && desc.rawHandle != 0u) {
      surf = retain_iosurface_from_raw(desc.rawHandle);
    }
  } else if (desc.rawHandle != 0u) {
    surf = retain_iosurface_from_raw(desc.rawHandle);
  } else {
    return NV_MOD_INVALID_ARG;
  }
  if (surf == nullptr) {
    return NV_MOD_INVALID_ARG;
  }

  uint32_t bpr = 0u;
  if (!validate_iosurface_geometry(surf, desc.width, desc.height, &bpr)) {
    CFRelease(reinterpret_cast<CFTypeRef>(surf));
    return NV_MOD_INVALID_ARG;
  }
  if (frame->stride_bytes_ == 0u) {
    frame->stride_bytes_ = bpr;
  } else if (static_cast<uint64_t>(frame->stride_bytes_) <
                 static_cast<uint64_t>(desc.width) * 4u ||
             frame->stride_bytes_ > bpr) {
    CFRelease(reinterpret_cast<CFTypeRef>(surf));
    return NV_MOD_INVALID_ARG;
  }

  IOSurfaceIncrementUseCount(surf);
  frame->kind_ = FrameKind::IoSurface;
  frame->iosurface_ = reinterpret_cast<void*>(surf);
  out_frame = std::move(frame);
  return NV_MOD_OK;
#elif defined(_WIN32)
  if (desc.backingKind != GpuSurfaceBackingKind::D3d11SharedHandle) {
    return NV_MOD_UNSUPPORTED;
  }
  if (desc.rawHandle == 0u) {
    return NV_MOD_INVALID_ARG;
  }
  HANDLE src = reinterpret_cast<HANDLE>(static_cast<uintptr_t>(desc.rawHandle));
  // Negative values are no handles of an object but pseudo-handles that mean "the current process"
  // (also `INVALID_HANDLE_VALUE`), "the current thread", and so on; `DuplicateHandle` accepts them.
  if (reinterpret_cast<intptr_t>(src) <= 0) {
    return NV_MOD_INVALID_ARG;
  }
  DWORD handle_flags = 0u;
  if (::GetHandleInformation(src, &handle_flags) == 0) {
    return NV_MOD_INVALID_ARG;
  }
  HANDLE dup = nullptr;
  HANDLE proc = ::GetCurrentProcess();
  if (!::DuplicateHandle(proc, src, proc, &dup, 0u, FALSE, DUPLICATE_SAME_ACCESS) ||
      dup == nullptr || dup == INVALID_HANDLE_VALUE) {
    return NV_MOD_INVALID_ARG;
  }
  frame->kind_ = FrameKind::D3d11SharedHandle;
  frame->win_handle_ = static_cast<void*>(dup);
  out_frame = std::move(frame);
  return NV_MOD_OK;
#elif defined(__ANDROID__)
  if (desc.backingKind != GpuSurfaceBackingKind::AndroidHardwareBuffer) {
    return NV_MOD_UNSUPPORTED;
  }
  const auto& api = ahb_api();
  if (api.acquire == nullptr || api.release == nullptr) {
    return NV_MOD_UNSUPPORTED;
  }
  if (desc.rawHandle == 0u) {
    return NV_MOD_INVALID_ARG;
  }
  void* ahb = reinterpret_cast<void*>(static_cast<uintptr_t>(desc.rawHandle));
  api.acquire(ahb);
  frame->kind_ = FrameKind::AndroidHardwareBuffer;
  frame->ahb_ = ahb;
  out_frame = std::move(frame);
  return NV_MOD_OK;
#elif defined(__linux__)
  if (desc.backingKind != GpuSurfaceBackingKind::DmaBuf) {
    return NV_MOD_UNSUPPORTED;
  }
  if (desc.rawHandle == 0u ||
      desc.rawHandle > static_cast<uint64_t>(std::numeric_limits<int>::max())) {
    return NV_MOD_INVALID_ARG;
  }
  if (static_cast<uint64_t>(desc.strideBytes) < static_cast<uint64_t>(desc.width) * 4u) {
    return NV_MOD_INVALID_ARG;
  }
  const int src_fd = static_cast<int>(desc.rawHandle);
  const int dup_fd = ::fcntl(src_fd, F_DUPFD_CLOEXEC, 0);
  if (dup_fd < 0) {
    return NV_MOD_INVALID_ARG;
  }
  frame->kind_ = FrameKind::DmaBuf;
  frame->dmabuf_fd_ = dup_fd;
  out_frame = std::move(frame);
  return NV_MOD_OK;
#else
  (void)desc;
  return NV_MOD_UNSUPPORTED;
#endif
}

}  // namespace nv::gpu_canvas
