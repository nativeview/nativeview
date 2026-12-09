// Thread-safe `FrameStore` and `FrameStoreRef` implementation: toolkit-scoped capabilities,
// cross-surface ownership isolation, and lock-outside destruction/notification discipline.
#include <nv/gpu_canvas/frame_store.hpp>

#include <atomic>
#include <utility>

namespace nv::gpu_canvas {

namespace detail {
[[nodiscard]] bool android_ahb_available() noexcept;
}  // namespace detail

namespace {

using nv::hybrid::GpuSurfaceBackingKind;
using nv::hybrid::GpuSurfaceCapabilities;

GpuBackingMask mask_for_backing_kind(GpuSurfaceBackingKind kind) noexcept {
  switch (kind) {
    case GpuSurfaceBackingKind::CpuBuffer:
      return GpuBackingMask::Cpu;
    case GpuSurfaceBackingKind::Iosurface:
      return GpuBackingMask::IoSurface;
    case GpuSurfaceBackingKind::D3d11SharedHandle:
      return GpuBackingMask::D3d11SharedHandle;
    case GpuSurfaceBackingKind::DmaBuf:
      return GpuBackingMask::DmaBuf;
    case GpuSurfaceBackingKind::AndroidHardwareBuffer:
      return GpuBackingMask::AndroidHardwareBuffer;
  }
  return GpuBackingMask::None;
}

/// Cross-surface ownership check: a surface may only overwrite or remove its own active `surface_id`
/// (and a newer reload generation of the same surface may supersede an older generation, while an
/// older generation cannot clobber a newer generation).
bool owner_can_mutate(NvSurfaceToken existing_owner, NvSurfaceToken caller_owner) noexcept {
  if (existing_owner.surface_id != caller_owner.surface_id) {
    return false;
  }
  if (caller_owner.reload_gen == 0u || existing_owner.reload_gen == 0u) {
    return true;
  }
  return caller_owner.reload_gen >= existing_owner.reload_gen;
}

}  // namespace

struct FrameStoreRef::Impl {
  explicit Impl(GpuBackingMask mask) noexcept
      : supported_backings(static_cast<uint32_t>(mask)) {}

  std::atomic<uint32_t> supported_backings{0u};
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
  ObserverFn removed;
  {
    std::lock_guard<std::mutex> lock(strong->mutex);
    if (const auto it = strong->observers.find(observer_id); it != strong->observers.end()) {
      removed = std::move(it->second);
      strong->observers.erase(it);
    }
  }
}

FrameStore& FrameStore::shared() noexcept {
  static FrameStore* const instance = new FrameStore();
  return *instance;
}

FrameStore::FrameStore(FrameStoreOptions options)
    : impl_(std::make_shared<Impl>(options.supported_backings)) {}

FrameStore::~FrameStore() noexcept {
  if (!impl_) return;
  std::unordered_map<uint32_t, std::shared_ptr<const OwnedFrame>> dropped_frames;
  std::unordered_map<uint64_t, ObserverFn> dropped_observers;
  {
    std::lock_guard<std::mutex> lock(impl_->mutex);
    dropped_frames.swap(impl_->frames);
    dropped_observers.swap(impl_->observers);
  }
}

void FrameStore::set_supported_backings(GpuBackingMask mask) noexcept {
  impl_->supported_backings.store(static_cast<uint32_t>(mask), std::memory_order_release);
}

GpuBackingMask FrameStore::supported_backings() const noexcept {
  return static_cast<GpuBackingMask>(impl_->supported_backings.load(std::memory_order_acquire));
}

FrameStoreRef FrameStore::weak_ref() const noexcept {
  return FrameStoreRef(impl_);
}

GpuSurfaceCapabilities FrameStore::capabilities() const noexcept {
  const GpuBackingMask mask = supported_backings();
  GpuSurfaceCapabilities caps{};
  caps.supportsCpuFallback = has_backing(mask, GpuBackingMask::Cpu);
  caps.preferredBacking = GpuSurfaceBackingKind::CpuBuffer;
#if defined(__APPLE__)
  caps.supportsIosurface = has_backing(mask, GpuBackingMask::IoSurface);
  if (caps.supportsIosurface) {
    caps.preferredBacking = GpuSurfaceBackingKind::Iosurface;
  }
#elif defined(_WIN32)
  caps.supportsD3d11SharedHandle = has_backing(mask, GpuBackingMask::D3d11SharedHandle);
  if (caps.supportsD3d11SharedHandle) {
    caps.preferredBacking = GpuSurfaceBackingKind::D3d11SharedHandle;
  }
#elif defined(__ANDROID__)
  caps.supportsAhardwareBuffer =
      has_backing(mask, GpuBackingMask::AndroidHardwareBuffer) && detail::android_ahb_available();
  if (caps.supportsAhardwareBuffer) {
    caps.preferredBacking = GpuSurfaceBackingKind::AndroidHardwareBuffer;
  }
#elif defined(__linux__)
  caps.supportsDmabuf = has_backing(mask, GpuBackingMask::DmaBuf);
  if (caps.supportsDmabuf) {
    caps.preferredBacking = GpuSurfaceBackingKind::DmaBuf;
  }
#endif
  caps.supported = caps.supportsCpuFallback || caps.supportsIosurface ||
                   caps.supportsD3d11SharedHandle || caps.supportsDmabuf ||
                   caps.supportsAhardwareBuffer;
  return caps;
}

int32_t FrameStore::publish_gpu_frame(NvSurfaceToken owner,
                                      const nv::hybrid::GpuFrameDescriptor& desc) {
  const GpuBackingMask required = mask_for_backing_kind(desc.backingKind);
  if (required == GpuBackingMask::None || required == GpuBackingMask::Cpu ||
      !has_backing(supported_backings(), required)) {
    return NV_MOD_UNSUPPORTED;
  }

  const NvSurfaceToken canon = nv::host::canonicalize_surface_token(owner);
  {
    std::lock_guard<std::mutex> lock(impl_->mutex);
    if (const auto it = impl_->frames.find(desc.surfaceId);
        it != impl_->frames.end() && !owner_can_mutate(it->second->owner_surface(), canon)) {
      return NV_MOD_PERMISSION_DENIED;
    }
  }

  std::shared_ptr<const OwnedFrame> frame;
  const int32_t st = OwnedFrame::create_gpu(canon, desc, frame);
  if (st != NV_MOD_OK) return st;

  bool denied = false;
  std::shared_ptr<const OwnedFrame> dropped;
  {
    std::lock_guard<std::mutex> lock(impl_->mutex);
    if (const auto it = impl_->frames.find(desc.surfaceId); it != impl_->frames.end()) {
      if (!owner_can_mutate(it->second->owner_surface(), canon)) {
        dropped = std::move(frame);
        denied = true;
      } else {
        dropped = std::move(it->second);
        it->second = std::move(frame);
      }
    } else {
      impl_->frames.emplace(desc.surfaceId, std::move(frame));
    }
  }
  dropped.reset();
  if (denied) return NV_MOD_PERMISSION_DENIED;
  notify_observers(desc.surfaceId);
  return NV_MOD_OK;
}

int32_t FrameStore::publish_cpu_frame(NvSurfaceToken owner,
                                      const nv::hybrid::CpuFrameDescriptor& desc,
                                      std::span<const uint8_t> pixels) {
  if (!has_backing(supported_backings(), GpuBackingMask::Cpu)) {
    return NV_MOD_UNSUPPORTED;
  }

  const NvSurfaceToken canon = nv::host::canonicalize_surface_token(owner);
  {
    std::lock_guard<std::mutex> lock(impl_->mutex);
    if (const auto it = impl_->frames.find(desc.surfaceId);
        it != impl_->frames.end() && !owner_can_mutate(it->second->owner_surface(), canon)) {
      return NV_MOD_PERMISSION_DENIED;
    }
  }

  std::shared_ptr<const OwnedFrame> frame;
  const int32_t st = OwnedFrame::create_cpu(canon, desc, pixels, frame);
  if (st != NV_MOD_OK) return st;

  bool denied = false;
  std::shared_ptr<const OwnedFrame> dropped;
  {
    std::lock_guard<std::mutex> lock(impl_->mutex);
    if (const auto it = impl_->frames.find(desc.surfaceId); it != impl_->frames.end()) {
      if (!owner_can_mutate(it->second->owner_surface(), canon)) {
        dropped = std::move(frame);
        denied = true;
      } else {
        dropped = std::move(it->second);
        it->second = std::move(frame);
      }
    } else {
      impl_->frames.emplace(desc.surfaceId, std::move(frame));
    }
  }
  dropped.reset();
  if (denied) return NV_MOD_PERMISSION_DENIED;
  notify_observers(desc.surfaceId);
  return NV_MOD_OK;
}

std::shared_ptr<const OwnedFrame> FrameStore::latest(uint32_t surface_id) const {
  if (surface_id == 0u) return nullptr;
  std::lock_guard<std::mutex> lock(impl_->mutex);
  const auto it = impl_->frames.find(surface_id);
  return it != impl_->frames.end() ? it->second : nullptr;
}

int32_t FrameStore::remove_surface(NvSurfaceToken owner, uint32_t surface_id) {
  if (surface_id == 0u) return NV_MOD_INVALID_ARG;
  const NvSurfaceToken canon = nv::host::canonicalize_surface_token(owner);
  bool removed = false;
  std::shared_ptr<const OwnedFrame> dropped;
  {
    std::lock_guard<std::mutex> lock(impl_->mutex);
    if (const auto it = impl_->frames.find(surface_id); it != impl_->frames.end()) {
      if (!owner_can_mutate(it->second->owner_surface(), canon)) {
        return NV_MOD_PERMISSION_DENIED;
      }
      dropped = std::move(it->second);
      impl_->frames.erase(it);
      removed = true;
    }
  }
  dropped.reset();
  if (removed) {
    notify_observers(surface_id);
  }
  return NV_MOD_OK;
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
  std::unordered_map<uint32_t, std::shared_ptr<const OwnedFrame>> dropped;
  std::vector<uint32_t> removed_ids;
  try {
    {
      std::lock_guard<std::mutex> lock(impl_->mutex);
      dropped.swap(impl_->frames);
    }
    removed_ids.reserve(dropped.size());
    for (const auto& [sid, _] : dropped) {
      removed_ids.push_back(sid);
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
  ObserverFn removed;
  {
    std::lock_guard<std::mutex> lock(impl_->mutex);
    if (const auto it = impl_->observers.find(observer_id); it != impl_->observers.end()) {
      removed = std::move(it->second);
      impl_->observers.erase(it);
    }
  }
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

}  // namespace nv::gpu_canvas
