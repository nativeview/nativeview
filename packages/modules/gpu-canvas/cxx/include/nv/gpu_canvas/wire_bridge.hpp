// `wire_to_direct_gpu_surface_safe`: the `GpuSurface` wire bridge every host registers for
// remote (`nv pair`) clients, desktop C++ hosts and the Android JNI leaf alike.
#pragma once

#include <nv/gpu_canvas/GpuCanvasHybridSpec.generated.hpp>

#include <cstddef>
#include <cstdint>

namespace nv::gpu_canvas {

/// Wire-safe `NvDirectWireBridgeFn` for `GpuSurface` (`0x0020`):
/// - Rejects `PUBLISH_GPU_FRAME` across remote wire transport with `NV_MOD_UNSUPPORTED` so
///   untrusted remote `uint64_t` pointers/handles are never dereferenced and `nv pair` falls back
///   cleanly to `publish_cpu_frame`.
/// - Strips local-process GPU handle capabilities from remote `CAPABILITIES` responses.
/// - Delegates `PUBLISH_CPU_FRAME`, `REMOVE_SURFACE`, and cancellation to the generated wire bridge.
inline int32_t wire_to_direct_gpu_surface_safe(const void* raw_ops,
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

}  // namespace nv::gpu_canvas
