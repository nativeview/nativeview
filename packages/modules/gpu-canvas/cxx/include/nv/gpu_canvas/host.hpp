// Cross-platform C++20 Direct-FFI host (`HybridGpuSurfaceHost`, interface 0x0020) backed by
// `nv::gpu_canvas::FrameStore`.
#pragma once

#include <nv/gpu_canvas/GpuCanvasHybridSpec.generated.hpp>
#include <nv/gpu_canvas/frame_store.hpp>

#include <cstdint>
#include <span>

namespace nv::gpu_canvas {

/// Cross-platform Direct-FFI `GpuSurface` host delegating synchronously to a `FrameStore`.
///
/// When constructed with `external_store == nullptr`, owns an isolated `FrameStore` instance
/// accessible via `frame_store()` so host shells can wire it directly to their native component
/// plugin via `NvModuleCatalog` (`core_accessor_name = "gpu_surface_store"`).
class GpuSurfaceDirectHost final : public nv::hybrid::HybridGpuSurfaceHost {
 public:
  explicit GpuSurfaceDirectHost(FrameStore* external_store = nullptr) noexcept;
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

}  // namespace nv::gpu_canvas
