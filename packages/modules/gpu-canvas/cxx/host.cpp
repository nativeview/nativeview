#include <nv/gpu_canvas/host.hpp>

namespace nv::gpu_canvas {

GpuSurfaceDirectHost::GpuSurfaceDirectHost(FrameStore* external_store,
                                           FrameStoreOptions options) noexcept
    : owned_store_(options),
      store_(external_store != nullptr ? external_store : &owned_store_) {}

GpuSurfaceDirectHost::GpuSurfaceDirectHost(FrameStoreOptions options) noexcept
    : owned_store_(options), store_(&owned_store_) {}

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
  if (surfaceId == 0u) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG,
                                "GpuSurfaceDirectHost::removeSurface: surface_id must be non-zero");
  }
  const int32_t st = store_->remove_surface(surface, surfaceId);
  if (st != NV_MOD_OK) {
    throw nv::host::DirectError(st, "GpuSurfaceDirectHost::removeSurface failed");
  }
}

void GpuSurfaceDirectHost::onSurfaceTeardown(NvSurfaceToken surface) noexcept {
  store_->on_surface_teardown(surface);
}

int32_t GpuSurfaceDirectRegistration::register_with(
    NvDirectRegisterOpsFn reg_fn,
    NvDirectUnregisterOpsFn unreg_fn,
    NvDirectRegisterWireBridgeFn wire_reg_fn) noexcept {
  const int32_t rc = inner_.register_with(reg_fn, unreg_fn, nullptr);
  if (rc >= 0 && wire_reg_fn != nullptr) {
    (void)wire_reg_fn(NV_MOD_GPU_SURFACE_SERVICE_ID, NV_MOD_GPU_SURFACE_SCHEMA_HASH,
                      &wire_to_direct_gpu_surface_safe);
  }
  return rc;
}

}  // namespace nv::gpu_canvas
