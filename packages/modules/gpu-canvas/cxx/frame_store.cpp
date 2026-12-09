#include <nv/gpu_canvas/frame_store.hpp>

#include <algorithm>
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
using nv::hybrid::GpuSurfaceCapabilities;
using nv::hybrid::GpuSurfacePixelFormat;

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

OwnedFrame::~OwnedFrame() noexcept {
#if defined(__APPLE__)
  if (iosurface_ != nullptr) {
    CFRelease(reinterpret_cast<CFTypeRef>(iosurface_));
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
    if (cpu_pixels_.empty() || width_ == 0u || height_ == 0u || stride_bytes_ < width_ * 4u) {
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
    if (IOSurfaceLock(surf, kIOSurfaceLockReadOnly, nullptr) != KERN_SUCCESS) {
      return {};
    }
    const auto* base = static_cast<const uint8_t*>(IOSurfaceGetBaseAddress(surf));
    const size_t w = IOSurfaceGetWidth(surf);
    const size_t h = IOSurfaceGetHeight(surf);
    const size_t bpr = IOSurfaceGetBytesPerRow(surf);
    if (base == nullptr || w == 0u || h == 0u || w > kMaxSurfaceDimension ||
        h > kMaxSurfaceDimension || bpr < w * 4u ||
        bpr > static_cast<size_t>(std::numeric_limits<uint32_t>::max())) {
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
  if (desc.strideBytes < min_row) {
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
    // Compact row-by-row when caller supplied exactly `(height - 1) * stride + width * 4` bytes so
    // `cpu_pixels_.size() == stride_bytes_ * height_` holds unconditionally for downstream blitters.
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
  } else if (desc.rawHandle != 0u) {
    CFTypeRef cf = reinterpret_cast<CFTypeRef>(static_cast<uintptr_t>(desc.rawHandle));
    if (CFGetTypeID(cf) != IOSurfaceGetTypeID()) {
      return NV_MOD_INVALID_ARG;
    }
    CFRetain(cf);
    surf = reinterpret_cast<IOSurfaceRef>(const_cast<void*>(cf));
  } else {
    return NV_MOD_INVALID_ARG;
  }
  if (surf == nullptr) {
    return NV_MOD_INVALID_ARG;
  }
  if (frame->stride_bytes_ == 0u) {
    frame->stride_bytes_ = static_cast<uint32_t>(IOSurfaceGetBytesPerRow(surf));
  }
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
  HANDLE dup = nullptr;
  HANDLE proc = ::GetCurrentProcess();
  if (!::DuplicateHandle(proc, src, proc, &dup, 0u, FALSE, DUPLICATE_SAME_ACCESS) ||
      dup == nullptr) {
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
  if (desc.rawHandle > static_cast<uint64_t>(std::numeric_limits<int>::max())) {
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

FrameStore& FrameStore::shared() noexcept {
  static FrameStore* const instance = new FrameStore();
  return *instance;
}

GpuSurfaceCapabilities FrameStore::capabilities() const noexcept {
  GpuSurfaceCapabilities caps{};
  caps.supported = true;
  caps.supportsCpuFallback = true;
#if defined(__APPLE__)
  caps.supportsIosurface = true;
  caps.preferredBacking = GpuSurfaceBackingKind::Iosurface;
#elif defined(_WIN32)
  caps.supportsD3d11SharedHandle = true;
  caps.preferredBacking = GpuSurfaceBackingKind::D3d11SharedHandle;
#elif defined(__ANDROID__)
  const auto& api = ahb_api();
  caps.supportsAhardwareBuffer = (api.acquire != nullptr && api.release != nullptr);
  caps.preferredBacking = caps.supportsAhardwareBuffer
                              ? GpuSurfaceBackingKind::AndroidHardwareBuffer
                              : GpuSurfaceBackingKind::CpuBuffer;
#elif defined(__linux__)
  caps.supportsDmabuf = true;
  caps.preferredBacking = GpuSurfaceBackingKind::DmaBuf;
#else
  caps.preferredBacking = GpuSurfaceBackingKind::CpuBuffer;
#endif
  return caps;
}

struct FrameStoreRef::Impl {
  mutable std::mutex mutex;
  std::unordered_map<uint32_t, std::shared_ptr<const OwnedFrame>> frames;
  uint64_t next_observer_id = 1u;
  std::unordered_map<uint64_t, ObserverFn> observers;
};

bool FrameStoreRef::expired() const noexcept {
  return impl_.expired();
}

std::shared_ptr<const OwnedFrame> FrameStoreRef::latest(uint32_t surface_id) const {
  if (surface_id == 0u) return nullptr;
  const auto strong = impl_.lock();
  if (!strong) return nullptr;
  std::lock_guard<std::mutex> lock(strong->mutex);
  const auto it = strong->frames.find(surface_id);
  return it != strong->frames.end() ? it->second : nullptr;
}

uint64_t FrameStoreRef::add_observer(ObserverFn observer) const {
  if (!observer) return 0u;
  const auto strong = impl_.lock();
  if (!strong) return 0u;
  std::lock_guard<std::mutex> lock(strong->mutex);
  const uint64_t id = strong->next_observer_id++;
  strong->observers.emplace(id, std::move(observer));
  return id;
}

void FrameStoreRef::remove_observer(uint64_t observer_id) const noexcept {
  if (observer_id == 0u) return;
  const auto strong = impl_.lock();
  if (!strong) return;
  std::lock_guard<std::mutex> lock(strong->mutex);
  strong->observers.erase(observer_id);
}

FrameStore::FrameStore() : impl_(std::make_shared<Impl>()) {}

FrameStore::~FrameStore() noexcept {
  if (!impl_) return;
  std::vector<std::shared_ptr<const OwnedFrame>> dropped;
  try {
    std::lock_guard<std::mutex> lock(impl_->mutex);
    dropped.reserve(impl_->frames.size());
    for (auto& [_, frame] : impl_->frames) {
      dropped.push_back(std::move(frame));
    }
    impl_->frames.clear();
    impl_->observers.clear();
  } catch (...) {
  }
  dropped.clear();
}

FrameStoreRef FrameStore::weak_ref() const noexcept {
  return FrameStoreRef(impl_);
}

int32_t FrameStore::publish_gpu_frame(NvSurfaceToken owner,
                                      const nv::hybrid::GpuFrameDescriptor& desc) {
  std::shared_ptr<const OwnedFrame> frame;
  const int32_t st = OwnedFrame::create_gpu(owner, desc, frame);
  if (st != NV_MOD_OK) return st;
  {
    std::lock_guard<std::mutex> lock(impl_->mutex);
    impl_->frames[desc.surfaceId] = std::move(frame);
  }
  notify_observers(desc.surfaceId);
  return NV_MOD_OK;
}

int32_t FrameStore::publish_cpu_frame(NvSurfaceToken owner,
                                      const nv::hybrid::CpuFrameDescriptor& desc,
                                      std::span<const uint8_t> pixels) {
  std::shared_ptr<const OwnedFrame> frame;
  const int32_t st = OwnedFrame::create_cpu(owner, desc, pixels, frame);
  if (st != NV_MOD_OK) return st;
  {
    std::lock_guard<std::mutex> lock(impl_->mutex);
    impl_->frames[desc.surfaceId] = std::move(frame);
  }
  notify_observers(desc.surfaceId);
  return NV_MOD_OK;
}

std::shared_ptr<const OwnedFrame> FrameStore::latest(uint32_t surface_id) const {
  if (surface_id == 0u) return nullptr;
  std::lock_guard<std::mutex> lock(impl_->mutex);
  const auto it = impl_->frames.find(surface_id);
  return it != impl_->frames.end() ? it->second : nullptr;
}

void FrameStore::remove_surface(uint32_t surface_id) {
  if (surface_id == 0u) return;
  bool removed = false;
  std::shared_ptr<const OwnedFrame> dropped;
  {
    std::lock_guard<std::mutex> lock(impl_->mutex);
    if (const auto it = impl_->frames.find(surface_id); it != impl_->frames.end()) {
      dropped = std::move(it->second);
      impl_->frames.erase(it);
      removed = true;
    }
  }
  // Drop retained OS handle outside lock before notifying observers.
  dropped.reset();
  if (removed) {
    notify_observers(surface_id);
  }
}

void FrameStore::on_surface_teardown(NvSurfaceToken surface) noexcept {
  const NvSurfaceToken canon = nv::host::canonicalize_surface_token(surface);
  std::vector<uint32_t> removed_ids;
  std::vector<std::shared_ptr<const OwnedFrame>> dropped;
  try {
    {
      std::lock_guard<std::mutex> lock(impl_->mutex);
      for (auto it = impl_->frames.begin(); it != impl_->frames.end();) {
        const NvSurfaceToken owner = it->second->owner_surface();
        const bool match_id = (owner.surface_id == canon.surface_id);
        const bool match_gen = (canon.reload_gen == 0u || owner.reload_gen == canon.reload_gen);
        if (match_id && match_gen) {
          removed_ids.push_back(it->first);
          dropped.push_back(std::move(it->second));
          it = impl_->frames.erase(it);
        } else {
          ++it;
        }
      }
    }
    dropped.clear();
    notify_observers_many(removed_ids);
  } catch (...) {
  }
}

void FrameStore::clear() noexcept {
  std::vector<uint32_t> removed_ids;
  std::vector<std::shared_ptr<const OwnedFrame>> dropped;
  try {
    {
      std::lock_guard<std::mutex> lock(impl_->mutex);
      removed_ids.reserve(impl_->frames.size());
      dropped.reserve(impl_->frames.size());
      for (auto& [sid, frame] : impl_->frames) {
        removed_ids.push_back(sid);
        dropped.push_back(std::move(frame));
      }
      impl_->frames.clear();
    }
    dropped.clear();
    notify_observers_many(removed_ids);
  } catch (...) {
  }
}

size_t FrameStore::surface_count() const noexcept {
  std::lock_guard<std::mutex> lock(impl_->mutex);
  return impl_->frames.size();
}

uint64_t FrameStore::add_observer(ObserverFn observer) {
  if (!observer) return 0u;
  std::lock_guard<std::mutex> lock(impl_->mutex);
  const uint64_t id = impl_->next_observer_id++;
  impl_->observers.emplace(id, std::move(observer));
  return id;
}

void FrameStore::remove_observer(uint64_t observer_id) noexcept {
  if (observer_id == 0u) return;
  std::lock_guard<std::mutex> lock(impl_->mutex);
  impl_->observers.erase(observer_id);
}

void FrameStore::notify_observers(uint32_t surface_id) const noexcept {
  std::vector<ObserverFn> snapshot;
  try {
    {
      std::lock_guard<std::mutex> lock(impl_->mutex);
      snapshot.reserve(impl_->observers.size());
      for (const auto& [_, fn] : impl_->observers) {
        snapshot.push_back(fn);
      }
    }
    for (const auto& fn : snapshot) {
      if (fn) fn(surface_id);
    }
  } catch (...) {
  }
}

void FrameStore::notify_observers_many(const std::vector<uint32_t>& surface_ids) const noexcept {
  if (surface_ids.empty()) return;
  std::vector<ObserverFn> snapshot;
  try {
    {
      std::lock_guard<std::mutex> lock(impl_->mutex);
      snapshot.reserve(impl_->observers.size());
      for (const auto& [_, fn] : impl_->observers) {
        snapshot.push_back(fn);
      }
    }
    for (const uint32_t sid : surface_ids) {
      for (const auto& fn : snapshot) {
        if (fn) fn(sid);
      }
    }
  } catch (...) {
  }
}

bool publish_test_iosurface_bgra_if_supported(FrameStore& store,
                                              NvSurfaceToken owner,
                                              uint32_t surface_id,
                                              uint32_t width,
                                              uint32_t height,
                                              uint64_t frame_seq,
                                              std::span<const uint8_t> bgra_pixels) {
#if defined(__APPLE__)
  if (!valid_dimensions(surface_id, width, height)) return false;
  const size_t min_row = static_cast<size_t>(width) * 4u;
  if (bgra_pixels.size() < min_row * static_cast<size_t>(height)) return false;

  const int32_t w = static_cast<int32_t>(width);
  const int32_t h = static_cast<int32_t>(height);
  const int32_t bpe = 4;
  const int32_t bpr = static_cast<int32_t>(min_row);
  const uint32_t pixfmt = 'BGRA';
  CFNumberRef cf_w = CFNumberCreate(kCFAllocatorDefault, kCFNumberSInt32Type, &w);
  CFNumberRef cf_h = CFNumberCreate(kCFAllocatorDefault, kCFNumberSInt32Type, &h);
  CFNumberRef cf_bpe = CFNumberCreate(kCFAllocatorDefault, kCFNumberSInt32Type, &bpe);
  CFNumberRef cf_bpr = CFNumberCreate(kCFAllocatorDefault, kCFNumberSInt32Type, &bpr);
  CFNumberRef cf_fmt = CFNumberCreate(kCFAllocatorDefault, kCFNumberSInt32Type, &pixfmt);
  const void* keys[] = {kIOSurfaceWidth, kIOSurfaceHeight, kIOSurfaceBytesPerElement,
                        kIOSurfaceBytesPerRow, kIOSurfacePixelFormat};
  const void* vals[] = {cf_w, cf_h, cf_bpe, cf_bpr, cf_fmt};
  CFDictionaryRef dict =
      CFDictionaryCreate(kCFAllocatorDefault, keys, vals, 5, &kCFTypeDictionaryKeyCallBacks,
                         &kCFTypeDictionaryValueCallBacks);
  CFRelease(cf_w);
  CFRelease(cf_h);
  CFRelease(cf_bpe);
  CFRelease(cf_bpr);
  CFRelease(cf_fmt);
  if (dict == nullptr) return false;

  IOSurfaceRef surf = IOSurfaceCreate(dict);
  CFRelease(dict);
  if (surf == nullptr) return false;

  bool wrote = false;
  if (IOSurfaceLock(surf, 0, nullptr) == KERN_SUCCESS) {
    auto* dst = static_cast<uint8_t*>(IOSurfaceGetBaseAddress(surf));
    const size_t dst_bpr = IOSurfaceGetBytesPerRow(surf);
    if (dst != nullptr && dst_bpr >= min_row) {
      for (uint32_t y = 0u; y < height; ++y) {
        std::memcpy(dst + static_cast<size_t>(y) * dst_bpr,
                    bgra_pixels.data() + static_cast<size_t>(y) * min_row, min_row);
      }
      wrote = true;
    }
    (void)IOSurfaceUnlock(surf, 0, nullptr);
  }
  if (!wrote) {
    CFRelease(surf);
    return false;
  }

  nv::hybrid::GpuFrameDescriptor desc{};
  desc.surfaceId = surface_id;
  desc.width = width;
  desc.height = height;
  desc.strideBytes = static_cast<uint32_t>(IOSurfaceGetBytesPerRow(surf));
  desc.backingKind = GpuSurfaceBackingKind::Iosurface;
  desc.pixelFormat = GpuSurfacePixelFormat::Bgra8;
  desc.frameSeq = frame_seq;
  desc.rawHandle = static_cast<uint64_t>(reinterpret_cast<uintptr_t>(surf));
  desc.auxHandle = static_cast<uint64_t>(IOSurfaceGetID(surf));
  const int32_t st = store.publish_gpu_frame(owner, desc);
  // Release producer reference immediately to prove host holds an independent kernel retain.
  CFRelease(surf);
  return st == NV_MOD_OK;
#else
  (void)store;
  (void)owner;
  (void)surface_id;
  (void)width;
  (void)height;
  (void)frame_seq;
  (void)bgra_pixels;
  return false;
#endif
}

}  // namespace nv::gpu_canvas
