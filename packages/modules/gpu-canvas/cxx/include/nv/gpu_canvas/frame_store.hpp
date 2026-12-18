// Cross-platform zero-UAF frame store for `nv.gpu_surface` (`GpuSurface` Direct-FFI host).
//
// Acquires OS-kernel-owned references synchronously inside `publish_gpu_frame` and copies
// validated CPU pixel payloads inside `publish_cpu_frame` so zero `cdylib` code pointers or
// producer-owned buffers ever outlive a publish call across Tier-2 `dlclose` hot-reload.
#pragma once

#include <nv/gpu_canvas/GpuCanvasHybridSpec.generated.hpp>

#include <cstddef>
#include <cstdint>
#include <functional>
#include <memory>
#include <mutex>
#include <span>
#include <unordered_map>
#include <vector>

namespace nv::gpu_canvas {

/// Maximum supported GPU surface edge length in pixels.
inline constexpr uint32_t kMaxSurfaceDimension = 16384u;

/// Upper bound on a single CPU fallback frame upload in bytes (256 MiB).
inline constexpr size_t kMaxCpuFrameBytes = 256u * 1024u * 1024u;

/// Backing storage kind held by an `OwnedFrame`.
enum class FrameKind : uint8_t {
  Cpu = 0u,
  IoSurface = 1u,
  D3d11SharedHandle = 2u,
  DmaBuf = 3u,
  AndroidHardwareBuffer = 4u,
};

/// Explicit toolkit-scoped backing capability mask advertised by a `FrameStore`.
enum class GpuBackingMask : uint32_t {
  None = 0u,
  Cpu = 1u << 0u,
  IoSurface = 1u << 1u,
  D3d11SharedHandle = 1u << 2u,
  DmaBuf = 1u << 3u,
  AndroidHardwareBuffer = 1u << 4u,
};

[[nodiscard]] constexpr GpuBackingMask operator|(GpuBackingMask a, GpuBackingMask b) noexcept {
  return static_cast<GpuBackingMask>(static_cast<uint32_t>(a) | static_cast<uint32_t>(b));
}

[[nodiscard]] constexpr GpuBackingMask operator&(GpuBackingMask a, GpuBackingMask b) noexcept {
  return static_cast<GpuBackingMask>(static_cast<uint32_t>(a) & static_cast<uint32_t>(b));
}

[[nodiscard]] constexpr bool has_backing(GpuBackingMask mask, GpuBackingMask bit) noexcept {
  return (static_cast<uint32_t>(mask) & static_cast<uint32_t>(bit)) != 0u;
}

/// Default OS-capable backing mask (CPU + this OS's native zero-copy GPU handle kind).
[[nodiscard]] constexpr GpuBackingMask default_os_backing_mask() noexcept {
#if defined(__APPLE__)
  return GpuBackingMask::IoSurface | GpuBackingMask::Cpu;
#elif defined(_WIN32)
  return GpuBackingMask::D3d11SharedHandle | GpuBackingMask::Cpu;
#elif defined(__ANDROID__)
  return GpuBackingMask::AndroidHardwareBuffer | GpuBackingMask::Cpu;
#elif defined(__linux__)
  return GpuBackingMask::DmaBuf | GpuBackingMask::Cpu;
#else
  return GpuBackingMask::Cpu;
#endif
}

/// Backings `OwnedFrame::map_cpu_readonly` can read on this OS: CPU frames everywhere, plus
/// IOSurface (locked read-only) on Apple. Toolkit leaves that upload through CPU memory accept
/// exactly these, so they never branch on the OS themselves.
[[nodiscard]] constexpr GpuBackingMask cpu_mappable_backing_mask() noexcept {
#if defined(__APPLE__)
  return GpuBackingMask::IoSurface | GpuBackingMask::Cpu;
#else
  return GpuBackingMask::Cpu;
#endif
}

/// Construction options controlling which backing kinds a `FrameStore` advertises and accepts.
struct FrameStoreOptions {
  GpuBackingMask supported_backings = default_os_backing_mask();

  [[nodiscard]] static constexpr FrameStoreOptions cpu_only() noexcept {
    return FrameStoreOptions{GpuBackingMask::Cpu};
  }
};

class OwnedFrame;

/// RAII read-only CPU pixel view over either a `Cpu` frame buffer or a locked native GPU surface
/// (e.g. `IOSurfaceLock(kIOSurfaceLockReadOnly)` on Apple). Holds a `shared_ptr<const OwnedFrame>`
/// so the underlying OS handle remains valid until after unlock completes.
class CpuPixelView final {
 public:
  using UnlockFn = void (*)(const OwnedFrame* frame) noexcept;

  CpuPixelView() noexcept = default;
  CpuPixelView(std::shared_ptr<const OwnedFrame> owner,
               const uint8_t* data,
               uint32_t width,
               uint32_t height,
               uint32_t stride_bytes,
               nv::hybrid::GpuSurfacePixelFormat pixel_format,
               UnlockFn unlock_fn = nullptr) noexcept
      : owner_(std::move(owner)),
        data_(data),
        width_(width),
        height_(height),
        stride_bytes_(stride_bytes),
        pixel_format_(pixel_format),
        unlock_fn_(unlock_fn) {}

  ~CpuPixelView() noexcept { reset(); }

  CpuPixelView(const CpuPixelView&) = delete;
  CpuPixelView& operator=(const CpuPixelView&) = delete;

  CpuPixelView(CpuPixelView&& other) noexcept
      : owner_(std::move(other.owner_)),
        data_(other.data_),
        width_(other.width_),
        height_(other.height_),
        stride_bytes_(other.stride_bytes_),
        pixel_format_(other.pixel_format_),
        unlock_fn_(other.unlock_fn_) {
    other.data_ = nullptr;
    other.width_ = 0u;
    other.height_ = 0u;
    other.stride_bytes_ = 0u;
    other.unlock_fn_ = nullptr;
  }

  CpuPixelView& operator=(CpuPixelView&& other) noexcept {
    if (this != &other) {
      reset();
      owner_ = std::move(other.owner_);
      data_ = other.data_;
      width_ = other.width_;
      height_ = other.height_;
      stride_bytes_ = other.stride_bytes_;
      pixel_format_ = other.pixel_format_;
      unlock_fn_ = other.unlock_fn_;
      other.data_ = nullptr;
      other.width_ = 0u;
      other.height_ = 0u;
      other.stride_bytes_ = 0u;
      other.unlock_fn_ = nullptr;
    }
    return *this;
  }

  void reset() noexcept {
    if (unlock_fn_ != nullptr && owner_ != nullptr) {
      unlock_fn_(owner_.get());
    }
    unlock_fn_ = nullptr;
    data_ = nullptr;
    width_ = 0u;
    height_ = 0u;
    stride_bytes_ = 0u;
    owner_.reset();
  }

  [[nodiscard]] bool valid() const noexcept {
    return data_ != nullptr && width_ > 0u && height_ > 0u &&
           static_cast<uint64_t>(stride_bytes_) >= static_cast<uint64_t>(width_) * 4u;
  }
  [[nodiscard]] explicit operator bool() const noexcept { return valid(); }

  [[nodiscard]] const uint8_t* data() const noexcept { return data_; }
  [[nodiscard]] uint32_t width() const noexcept { return width_; }
  [[nodiscard]] uint32_t height() const noexcept { return height_; }
  [[nodiscard]] uint32_t stride_bytes() const noexcept { return stride_bytes_; }
  [[nodiscard]] nv::hybrid::GpuSurfacePixelFormat pixel_format() const noexcept {
    return pixel_format_;
  }
  [[nodiscard]] size_t byte_size() const noexcept {
    return static_cast<size_t>(stride_bytes_) * static_cast<size_t>(height_);
  }

 private:
  std::shared_ptr<const OwnedFrame> owner_;
  const uint8_t* data_ = nullptr;
  uint32_t width_ = 0u;
  uint32_t height_ = 0u;
  uint32_t stride_bytes_ = 0u;
  nv::hybrid::GpuSurfacePixelFormat pixel_format_ = nv::hybrid::GpuSurfacePixelFormat::Rgba8;
  UnlockFn unlock_fn_ = nullptr;
};

/// Immutable host-owned frame holding either an OS-kernel-retained GPU handle or a copied CPU
/// pixel buffer. Safe to retain across `dlclose` hot-reloads of the producing app `cdylib`.
class OwnedFrame final : public std::enable_shared_from_this<OwnedFrame> {
 public:
  ~OwnedFrame() noexcept;

  OwnedFrame(const OwnedFrame&) = delete;
  OwnedFrame& operator=(const OwnedFrame&) = delete;
  OwnedFrame(OwnedFrame&&) = delete;
  OwnedFrame& operator=(OwnedFrame&&) = delete;

  [[nodiscard]] uint64_t uid() const noexcept { return uid_; }
  [[nodiscard]] uint32_t surface_id() const noexcept { return surface_id_; }
  [[nodiscard]] uint32_t width() const noexcept { return width_; }
  [[nodiscard]] uint32_t height() const noexcept { return height_; }
  [[nodiscard]] uint32_t stride_bytes() const noexcept { return stride_bytes_; }
  [[nodiscard]] uint64_t frame_seq() const noexcept { return frame_seq_; }
  [[nodiscard]] nv::hybrid::GpuSurfacePixelFormat pixel_format() const noexcept {
    return pixel_format_;
  }
  [[nodiscard]] FrameKind kind() const noexcept { return kind_; }
  [[nodiscard]] uint64_t aux_handle() const noexcept { return aux_handle_; }
  [[nodiscard]] NvSurfaceToken owner_surface() const noexcept { return owner_surface_; }

  /// Retained `IOSurfaceRef` on Apple (`nullptr` on other platforms or non-IOSurface frames).
  [[nodiscard]] void* iosurface_handle() const noexcept { return iosurface_; }
  /// Duplicated Win32 NT `HANDLE` on Windows (`nullptr` on other platforms or non-D3D11 frames).
  [[nodiscard]] void* win_shared_handle() const noexcept { return win_handle_; }
  /// Duplicated CLOEXEC DMA-BUF file descriptor on Linux (`-1` when not DMA-BUF backed).
  [[nodiscard]] int dmabuf_fd() const noexcept { return dmabuf_fd_; }
  /// Retained `AHardwareBuffer*` on Android API 26+ (`nullptr` otherwise).
  [[nodiscard]] void* ahardware_buffer() const noexcept { return ahb_; }

  /// Owned CPU pixel bytes (`empty()` for GPU-backed frames).
  [[nodiscard]] std::span<const uint8_t> cpu_bytes() const noexcept { return cpu_pixels_; }

  /// Maps CPU-readable pixels for `Cpu` frames or lockable GPU frames (e.g. Apple `IOSurface`).
  /// Returns an invalid `CpuPixelView` if the backing cannot be mapped directly to CPU memory.
  [[nodiscard]] CpuPixelView map_cpu_readonly() const noexcept;

  /// Creates an `OwnedFrame` from a validated CPU pixel payload (copies bytes synchronously).
  [[nodiscard]] static int32_t create_cpu(NvSurfaceToken owner,
                                          const nv::hybrid::CpuFrameDescriptor& desc,
                                          std::span<const uint8_t> pixels,
                                          std::shared_ptr<const OwnedFrame>& out_frame);

  /// Creates an `OwnedFrame` by acquiring an OS-kernel-owned reference to the GPU handle.
  [[nodiscard]] static int32_t create_gpu(NvSurfaceToken owner,
                                          const nv::hybrid::GpuFrameDescriptor& desc,
                                          std::shared_ptr<const OwnedFrame>& out_frame);

 private:
  OwnedFrame() noexcept;

  uint64_t uid_ = 0u;
  uint32_t surface_id_ = 0u;
  uint32_t width_ = 0u;
  uint32_t height_ = 0u;
  uint32_t stride_bytes_ = 0u;
  uint64_t frame_seq_ = 0u;
  nv::hybrid::GpuSurfacePixelFormat pixel_format_ = nv::hybrid::GpuSurfacePixelFormat::Rgba8;
  FrameKind kind_ = FrameKind::Cpu;
  uint64_t aux_handle_ = 0u;
  NvSurfaceToken owner_surface_{0u, 0u};

  void* iosurface_ = nullptr;
  void* win_handle_ = nullptr;
  int dmabuf_fd_ = -1;
  void* ahb_ = nullptr;
  std::vector<uint8_t> cpu_pixels_;
};

class FrameStore;

/// Weak, destruction-order-safe reference to a `FrameStore`.
///
/// Native view plugins (Objective-C ARC views, Qt `deleteLater()` widgets, GLib idle sources)
/// may be destroyed after the owning `GpuSurfaceDirectHost` / `FrameStore` exits scope.
/// Holding a `FrameStoreRef` instead of a raw `FrameStore*` guarantees `latest()` and
/// `remove_observer()` become safe no-ops once the store is torn down.
class FrameStoreRef final {
 public:
  using ObserverFn = std::function<void(uint32_t surface_id)>;

  FrameStoreRef() noexcept = default;

  [[nodiscard]] bool expired() const noexcept;
  [[nodiscard]] std::shared_ptr<const OwnedFrame> latest(uint32_t surface_id) const;
  [[nodiscard]] uint64_t add_observer(ObserverFn observer) const;
  void remove_observer(uint64_t observer_id) const noexcept;

 private:
  friend class FrameStore;
  struct Impl;
  explicit FrameStoreRef(std::weak_ptr<Impl> impl) noexcept : impl_(std::move(impl)) {}

  std::weak_ptr<Impl> impl_;
};

/// Thread-safe latest-frame store keyed by `surface_id`, with observer notifications and
/// `NvSurfaceToken`-scoped teardown isolation.
class FrameStore final {
 public:
  using ObserverFn = FrameStoreRef::ObserverFn;

  explicit FrameStore(FrameStoreOptions options = {});
  ~FrameStore() noexcept;

  FrameStore(const FrameStore&) = delete;
  FrameStore& operator=(const FrameStore&) = delete;

  /// Process-wide fallback store when a plugin is created without an explicit host store.
  [[nodiscard]] static FrameStore& shared() noexcept;

  /// Updates the active toolkit's supported backing mask (thread-safe).
  void set_supported_backings(GpuBackingMask mask) noexcept;

  /// Returns the currently configured supported backing mask (thread-safe).
  [[nodiscard]] GpuBackingMask supported_backings() const noexcept;

  /// Returns a destruction-order-safe weak handle to this store.
  [[nodiscard]] FrameStoreRef weak_ref() const noexcept;

  /// Host capabilities advertised by this store (intersected with OS + toolkit backing mask).
  [[nodiscard]] nv::hybrid::GpuSurfaceCapabilities capabilities() const noexcept;

  /// Synchronously acquires an OS handle reference and stores the latest GPU frame.
  [[nodiscard]] int32_t publish_gpu_frame(NvSurfaceToken owner,
                                          const nv::hybrid::GpuFrameDescriptor& desc);

  /// Synchronously validates and copies a CPU RGBA8/BGRA8 frame.
  [[nodiscard]] int32_t publish_cpu_frame(NvSurfaceToken owner,
                                          const nv::hybrid::CpuFrameDescriptor& desc,
                                          std::span<const uint8_t> pixels);

  /// Returns the latest retained frame for `surface_id`, or `nullptr` if none is published.
  [[nodiscard]] std::shared_ptr<const OwnedFrame> latest(uint32_t surface_id) const;

  /// Drops any retained frame for `surface_id` owned by `owner` and notifies observers.
  /// Returns `NV_MOD_PERMISSION_DENIED` if another surface owns the active frame.
  [[nodiscard]] int32_t remove_surface(NvSurfaceToken owner, uint32_t surface_id);

  /// Unscoped administrative removal of any retained frame for `surface_id`.
  void remove_surface(uint32_t surface_id);

  /// Drops all frames owned by `surface` (matched by `surface_id` and, when non-zero,
  /// `reload_gen`) and notifies observers for each dropped surface.
  void on_surface_teardown(NvSurfaceToken surface) noexcept;

  /// Drops all retained frames across every surface and notifies observers.
  void clear() noexcept;

  /// Number of surfaces currently holding a retained frame.
  [[nodiscard]] size_t surface_count() const noexcept;

  /// Registers an invalidation observer invoked (outside the internal mutex) whenever any
  /// surface frame is published, removed, or torn down. Returns a non-zero handle.
  [[nodiscard]] uint64_t add_observer(ObserverFn observer);

  /// Unregisters a previously added observer handle (no-op if unknown or 0).
  void remove_observer(uint64_t observer_id) noexcept;

 private:
  using Impl = FrameStoreRef::Impl;

  void notify_observers(uint32_t surface_id) const noexcept;
  void notify_observers_many(const std::vector<uint32_t>& surface_ids) const noexcept;

  std::shared_ptr<Impl> impl_;
};

}  // namespace nv::gpu_canvas
