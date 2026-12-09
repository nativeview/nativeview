#include <nv/gpu_canvas/host.hpp>

namespace nv::gpu_canvas {

GpuSurfaceDirectHost::GpuSurfaceDirectHost(FrameStore* external_store) noexcept
    : store_(external_store != nullptr ? external_store : &owned_store_) {}

nv::hybrid::GpuSurfaceCapabilities GpuSurfaceDirectHost::capabilities(NvSurfaceToken surface) {
  (void)surface;
  return store_->capabilities();
}

void GpuSurfaceDirectHost::publishGpuFrame(NvSurfaceToken surface,
                                           const nv::hybrid::GpuFrameDescriptor& frame) {
  const int32_t st = store_->publish_gpu_frame(surface, frame);
  if (st != NV_MOD_OK) {
    throw nv::host::DirectError(st, "GpuSurfaceDirectHost::publishGpuFrame failed");
  }
}

void GpuSurfaceDirectHost::publishCpuFrame(NvSurfaceToken surface,
                                           const nv::hybrid::CpuFrameDescriptor& frame,
                                           std::span<const uint8_t> pixels) {
  const int32_t st = store_->publish_cpu_frame(surface, frame, pixels);
  if (st != NV_MOD_OK) {
    throw nv::host::DirectError(st, "GpuSurfaceDirectHost::publishCpuFrame failed");
  }
}

void GpuSurfaceDirectHost::removeSurface(NvSurfaceToken surface, uint32_t surfaceId) {
  (void)surface;
  if (surfaceId == 0u) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG,
                                "GpuSurfaceDirectHost::removeSurface: surface_id must be non-zero");
  }
  store_->remove_surface(surfaceId);
}

void GpuSurfaceDirectHost::onSurfaceTeardown(NvSurfaceToken surface) noexcept {
  store_->on_surface_teardown(surface);
}

}  // namespace nv::gpu_canvas
