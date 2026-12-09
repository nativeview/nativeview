#include <nv/gpu_canvas/host.hpp>

namespace nv::gpu_canvas {

int32_t wire_to_direct_gpu_surface_safe(const void* raw_ops,
                                        NvSurfaceToken surface,
                                        uint64_t request_id,
                                        uint32_t method_id,
                                        const uint8_t* req_ptr,
                                        size_t req_len,
                                        NvAsyncBytesDone on_done,
                                        void* done_ctx) noexcept {
  if (!raw_ops) return NV_MOD_NULL_HANDLE;
  if (!nv::host::valid_slice(req_ptr, req_len)) return NV_MOD_INVALID_ARG;
  const auto* ops = static_cast<const NvModGpuSurfaceHostOps*>(raw_ops);
  if (ops->abi_version != NV_DIRECT_ABI_VERSION ||
      ops->struct_size < static_cast<uint32_t>(sizeof(NvModGpuSurfaceHostOps)) ||
      ops->interface_id != NV_MOD_GPU_SURFACE_SERVICE_ID ||
      ops->schema_hash != NV_MOD_GPU_SURFACE_SCHEMA_HASH) {
    return NV_MOD_SCHEMA_MISMATCH;
  }

  // Never dereference raw pointers, FDs, or OS handles received across remote wire transport.
  if (method_id == NV_MOD_GPU_SURFACE_METHOD_PUBLISH_GPU_FRAME) {
    return NV_MOD_UNSUPPORTED;
  }

  // Strip local-process GPU handle capabilities for remote wire clients so `nv pair` uses CPU
  // frames directly without attempting a rejected GPU publish.
  if (method_id == NV_MOD_GPU_SURFACE_METHOD_CAPABILITIES) {
    if (!on_done) return NV_MOD_INVALID_ARG;
    if (!ops->capabilities) return NV_MOD_UNSUPPORTED;
    if (req_len != 0u) return NV_MOD_CODEC;
    const NvSurfaceToken canon = nv::host::canonicalize_surface_token(surface);
    NvHybridGpuSurfaceCapabilities out_raw{};
    const int32_t st = ops->capabilities(ops->host_ctx, canon, &out_raw);
    if (st < 0) return st;
    if (st != NV_MOD_OK) return NV_MOD_CODEC;
    out_raw.supports_iosurface = false;
    out_raw.supports_d3d11_shared_handle = false;
    out_raw.supports_dmabuf = false;
    out_raw.supports_ahardware_buffer = false;
    out_raw.preferred_backing = NV_HYBRID_GPU_SURFACE_BACKING_KIND_CPU_BUFFER;
    out_raw.supported = out_raw.supports_cpu_fallback;
    try {
      nv::host::WireWriter rw;
      const auto val = nv::hybrid::GpuSurfaceCapabilities::from_abi(out_raw);
      val.encode_wire(rw);
      if (!rw.ok()) return NV_MOD_CODEC;
      nv::host::invoke_async_done(on_done, done_ctx, request_id, NV_MOD_OK, rw.bytes());
      return NV_MOD_OK;
    } catch (...) {
      return NV_MOD_INTERNAL_ERROR;
    }
  }

  return nv::hybrid::GpuSurfaceHostRegistration::wire_to_direct_gpu_surface(
      raw_ops, surface, request_id, method_id, req_ptr, req_len, on_done, done_ctx);
}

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
