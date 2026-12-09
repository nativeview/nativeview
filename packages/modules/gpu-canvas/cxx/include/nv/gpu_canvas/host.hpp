// Cross-platform C++20 Direct-FFI host (`HybridGpuSurfaceHost`, interface 0x0020) backed by
// `nv::gpu_canvas::FrameStore`, plus wire-safe registration rejecting raw-pointer GPU handles
// across remote `nv pair` wire transport.
#pragma once

#include <nv/gpu_canvas/GpuCanvasHybridSpec.generated.hpp>
#include <nv/gpu_canvas/frame_store.hpp>

#include <cstddef>
#include <cstdint>
#include <span>

namespace nv::gpu_canvas {

/// Wire-safe `NvDirectWireBridgeFn` for `GpuSurface` (`0x0020`):
/// - Rejects `PUBLISH_GPU_FRAME` across remote wire transport with `NV_MOD_UNSUPPORTED` so
///   untrusted remote `uint64_t` pointers/handles are never dereferenced and `nv pair` falls back
///   cleanly to `publish_cpu_frame`.
/// - Strips local-process GPU handle capabilities from remote `CAPABILITIES` responses.
/// - Delegates `PUBLISH_CPU_FRAME`, `REMOVE_SURFACE`, and cancellation to the generated wire bridge.
int32_t wire_to_direct_gpu_surface_safe(const void* raw_ops,
                                        NvSurfaceToken surface,
                                        uint64_t request_id,
                                        uint32_t method_id,
                                        const uint8_t* req_ptr,
                                        size_t req_len,
                                        NvAsyncBytesDone on_done,
                                        void* done_ctx) noexcept;

/// Cross-platform Direct-FFI `GpuSurface` host delegating synchronously to a `FrameStore`.
///
/// When constructed with `external_store == nullptr`, owns an isolated `FrameStore` instance
/// accessible via `frame_store()` so host shells can wire it directly to their native component
/// plugin via `NvModuleCatalog` (`core_accessor_name = "gpu_surface_store"`).
class GpuSurfaceDirectHost final : public nv::hybrid::HybridGpuSurfaceHost {
 public:
  explicit GpuSurfaceDirectHost(FrameStore* external_store = nullptr,
                                FrameStoreOptions options = {}) noexcept;
  explicit GpuSurfaceDirectHost(FrameStoreOptions options) noexcept;
  ~GpuSurfaceDirectHost() override = default;

  GpuSurfaceDirectHost(const GpuSurfaceDirectHost&) = delete;
  GpuSurfaceDirectHost& operator=(const GpuSurfaceDirectHost&) = delete;

  [[nodiscard]] FrameStore* frame_store() noexcept { return store_; }
  [[nodiscard]] const FrameStore* frame_store() const noexcept { return store_; }

  nv::hybrid::GpuSurfaceCapabilities capabilities(NvSurfaceToken surface) override;
  void publishGpuFrame(NvSurfaceToken surface,
                       const nv::hybrid::GpuFrameDescriptor& frame) override;
  void publishCpuFrame(NvSurfaceToken surface,
                       const nv::hybrid::CpuFrameDescriptor& frame,
                       std::span<const uint8_t> pixels) override;
  void removeSurface(NvSurfaceToken surface, uint32_t surfaceId) override;
  void onSurfaceTeardown(NvSurfaceToken surface) noexcept override;

 private:
  FrameStore owned_store_;
  FrameStore* store_;
};

/// RAII Direct-FFI registration wrapper that installs `wire_to_direct_gpu_surface_safe` instead of
/// the raw generated wire bridge so remote `nv pair` clients can never pass raw process pointers
/// into `publish_gpu_frame`.
class GpuSurfaceDirectRegistration final {
 public:
  explicit GpuSurfaceDirectRegistration(nv::hybrid::HybridGpuSurfaceHost& host) noexcept
      : inner_(host) {}
  ~GpuSurfaceDirectRegistration() noexcept = default;

  GpuSurfaceDirectRegistration(const GpuSurfaceDirectRegistration&) = delete;
  GpuSurfaceDirectRegistration& operator=(const GpuSurfaceDirectRegistration&) = delete;
  GpuSurfaceDirectRegistration(GpuSurfaceDirectRegistration&&) = delete;
  GpuSurfaceDirectRegistration& operator=(GpuSurfaceDirectRegistration&&) = delete;

  [[nodiscard]] const NvModGpuSurfaceHostOps* ops() const noexcept { return inner_.ops(); }

  int32_t register_with(NvDirectRegisterOpsFn reg_fn,
                        NvDirectUnregisterOpsFn unreg_fn = nullptr,
                        NvDirectRegisterWireBridgeFn wire_reg_fn = nullptr) noexcept;

  void unregister() noexcept { inner_.unregister(); }

 private:
  nv::hybrid::GpuSurfaceHostRegistration inner_;
};

}  // namespace nv::gpu_canvas
