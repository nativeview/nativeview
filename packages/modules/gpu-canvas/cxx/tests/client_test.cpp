// C++20 GpuSurfaceClient tests covering in-process provider, ServiceRegistry default,
// wire ServiceTransport, and live libnv_runtime router transport.

#include <nv/gpu_canvas/GpuCanvasHybridSpec.generated.hpp>
#include <nv/host/service_transport.hpp>
#include <nv/host/testing/runtime_loader.hpp>

#include <cassert>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <map>
#include <memory>
#include <span>
#include <string>
#include <vector>

namespace {

using nv::host::DirectError;
using nv::host::Expected;
using nv::host::ServiceRegistry;
using nv::host::ServiceTransport;
using nv::host::Unexpected;
using nv::host::WireReader;
using nv::host::WireWriter;
using nv::hybrid::CpuFrameDescriptor;
using nv::hybrid::GpuFrameDescriptor;
using nv::hybrid::GpuSurfaceBackingKind;
using nv::hybrid::GpuSurfaceCapabilities;
using nv::hybrid::GpuSurfaceClient;
using nv::hybrid::GpuSurfaceHostRegistration;
using nv::hybrid::GpuSurfacePixelFormat;
using nv::hybrid::GpuSurfaceProvider;

struct StoredCpuFrame {
  CpuFrameDescriptor desc{};
  std::vector<uint8_t> pixels;
};

class MemoryGpuSurfaceProvider final : public GpuSurfaceProvider {
 public:
  std::map<uint32_t, StoredCpuFrame> cpu_frames;
  std::map<uint32_t, GpuFrameDescriptor> gpu_frames;
  std::vector<uint32_t> removed_surfaces;

  GpuSurfaceCapabilities capabilities(NvSurfaceToken) override {
    GpuSurfaceCapabilities caps{};
    caps.supported = true;
    caps.supportsIosurface = true;
    caps.supportsCpuFallback = true;
    caps.preferredBacking = GpuSurfaceBackingKind::Iosurface;
    return caps;
  }

  void publishGpuFrame(NvSurfaceToken, const GpuFrameDescriptor& frame) override {
    if (frame.surfaceId == 0u || frame.width == 0u || frame.height == 0u) {
      throw DirectError(NV_MOD_INVALID_ARG, "invalid GPU frame descriptor");
    }
    if (frame.backingKind != GpuSurfaceBackingKind::Iosurface) {
      throw DirectError(NV_MOD_UNSUPPORTED, "unsupported GPU backing kind");
    }
    gpu_frames[frame.surfaceId] = frame;
  }

  void publishCpuFrame(NvSurfaceToken,
                       const CpuFrameDescriptor& frame,
                       std::span<const uint8_t> pixels) override {
    if (frame.surfaceId == 0u || frame.width == 0u || frame.height == 0u) {
      throw DirectError(NV_MOD_INVALID_ARG, "invalid CPU frame descriptor");
    }
    const size_t min_bytes = static_cast<size_t>(frame.strideBytes) * frame.height;
    if (frame.strideBytes < frame.width * 4u || pixels.size() < min_bytes) {
      throw DirectError(NV_MOD_INVALID_ARG, "pixel buffer shorter than stride * height");
    }
    cpu_frames[frame.surfaceId] = StoredCpuFrame{
        frame, std::vector<uint8_t>(pixels.begin(), pixels.end())};
  }

  void removeSurface(NvSurfaceToken, uint32_t surface_id) override {
    if (surface_id == 0u) {
      throw DirectError(NV_MOD_INVALID_ARG, "surface_id must be non-zero");
    }
    cpu_frames.erase(surface_id);
    gpu_frames.erase(surface_id);
    removed_surfaces.push_back(surface_id);
  }
};

class WireGpuSurfaceTransport final : public ServiceTransport {
 public:
  MemoryGpuSurfaceProvider backend;

  Expected<std::vector<uint8_t>, DirectError> invoke_sync(
      uint32_t service_id,
      uint32_t method_id,
      std::span<const uint8_t> request) override {
    if (service_id != GpuSurfaceClient::kServiceId) {
      return Unexpected<DirectError>(DirectError(NV_MOD_UNSUPPORTED, "wrong service"));
    }
    try {
      const NvSurfaceToken surface{0u, 0u};
      switch (method_id) {
        case NV_MOD_GPU_SURFACE_METHOD_CAPABILITIES: {
          if (!request.empty()) {
            return Unexpected<DirectError>(DirectError(NV_MOD_CODEC, "unexpected payload"));
          }
          WireWriter w;
          backend.capabilities(surface).encode_wire(w);
          const auto b = w.bytes();
          return std::vector<uint8_t>(b.begin(), b.end());
        }
        case NV_MOD_GPU_SURFACE_METHOD_PUBLISH_GPU_FRAME: {
          WireReader r(request);
          const auto desc = GpuFrameDescriptor::decode_wire(r);
          if (!r.require_end()) {
            return Unexpected<DirectError>(DirectError(NV_MOD_CODEC, "trailing bytes"));
          }
          backend.publishGpuFrame(surface, desc);
          return std::vector<uint8_t>{};
        }
        case NV_MOD_GPU_SURFACE_METHOD_PUBLISH_CPU_FRAME: {
          WireReader r(request);
          const auto desc = CpuFrameDescriptor::decode_wire(r);
          const auto pixels = r.read_bytes();
          if (!r.require_end()) {
            return Unexpected<DirectError>(DirectError(NV_MOD_CODEC, "trailing bytes"));
          }
          backend.publishCpuFrame(surface, desc, pixels);
          return std::vector<uint8_t>{};
        }
        case NV_MOD_GPU_SURFACE_METHOD_REMOVE_SURFACE: {
          WireReader r(request);
          const uint32_t sid = r.read_u32();
          if (!r.require_end()) {
            return Unexpected<DirectError>(DirectError(NV_MOD_CODEC, "trailing bytes"));
          }
          backend.removeSurface(surface, sid);
          return std::vector<uint8_t>{};
        }
        default:
          return Unexpected<DirectError>(DirectError(NV_MOD_UNSUPPORTED, "unknown method"));
      }
    } catch (const DirectError& e) {
      return Unexpected<DirectError>(e);
    }
  }

  nv::host::AsyncCallHandle invoke_async(
      uint32_t,
      uint32_t,
      std::span<const uint8_t>,
      std::function<void(Expected<std::vector<uint8_t>, DirectError>)> on_done) override {
    if (on_done) {
      on_done(Unexpected<DirectError>(DirectError(NV_MOD_UNSUPPORTED, "no async methods")));
    }
    return {};
  }

  nv::host::EventSubscription subscribe_events(
      uint32_t,
      std::function<void(uint32_t, uint32_t, std::span<const uint8_t>)>) override {
    return {};
  }
};

void test_in_process_and_default_registry() {
  ServiceRegistry::clear();

  // Unconfigured client fails cleanly.
  GpuSurfaceClient empty_client;
  auto no_caps = empty_client.capabilities();
  assert(!no_caps.has_value());
  assert(no_caps.error().code() == NV_MOD_NULL_HANDLE);

  auto provider = std::make_shared<MemoryGpuSurfaceProvider>();
  ServiceRegistry::register_provider(GpuSurfaceClient::kServiceId, provider);

  GpuSurfaceClient client;
  auto caps = client.capabilities();
  assert(caps.has_value());
  assert(caps->supported);
  assert(caps->supportsIosurface);
  assert(caps->supportsCpuFallback);
  assert(caps->preferredBacking == GpuSurfaceBackingKind::Iosurface);

  CpuFrameDescriptor cpu_frame{};
  cpu_frame.surfaceId = 7u;
  cpu_frame.width = 2u;
  cpu_frame.height = 2u;
  cpu_frame.strideBytes = 8u;
  cpu_frame.pixelFormat = GpuSurfacePixelFormat::Rgba8;
  cpu_frame.frameSeq = 1u;
  std::vector<uint8_t> pixels(16u, 0xABu);
  assert(client.publish_cpu_frame(cpu_frame, pixels).has_value());
  assert(provider->cpu_frames.at(7u).desc.frameSeq == 1u);
  assert(provider->cpu_frames.at(7u).pixels.size() == 16u);

  GpuFrameDescriptor gpu_frame{};
  gpu_frame.surfaceId = 7u;
  gpu_frame.width = 1920u;
  gpu_frame.height = 1080u;
  gpu_frame.strideBytes = 0u;
  gpu_frame.backingKind = GpuSurfaceBackingKind::Iosurface;
  gpu_frame.pixelFormat = GpuSurfacePixelFormat::Bgra8;
  gpu_frame.frameSeq = 2u;
  gpu_frame.rawHandle = 0x1F40u;
  gpu_frame.auxHandle = 42u;
  assert(client.publish_gpu_frame(gpu_frame).has_value());
  assert(provider->gpu_frames.at(7u).auxHandle == 42u);

  // Unsupported backing returns UNSUPPORTED.
  GpuFrameDescriptor bad_gpu = gpu_frame;
  bad_gpu.backingKind = GpuSurfaceBackingKind::DmaBuf;
  auto bad_res = client.publish_gpu_frame(bad_gpu);
  assert(!bad_res.has_value());
  assert(bad_res.error().code() == NV_MOD_UNSUPPORTED);

  // Remove surface clears stored frames.
  assert(client.remove_surface(7u).has_value());
  assert(provider->cpu_frames.empty());
  assert(provider->gpu_frames.empty());
  assert(provider->removed_surfaces.size() == 1u);

  ServiceRegistry::clear();
}

void test_wire_transport() {
  auto tx = std::make_shared<WireGpuSurfaceTransport>();
  GpuSurfaceClient client(tx);

  auto caps = client.capabilities();
  assert(caps.has_value() && caps->supported);

  CpuFrameDescriptor cpu_frame{};
  cpu_frame.surfaceId = 9u;
  cpu_frame.width = 4u;
  cpu_frame.height = 2u;
  cpu_frame.strideBytes = 16u;
  cpu_frame.pixelFormat = GpuSurfacePixelFormat::Bgra8;
  cpu_frame.frameSeq = 55u;
  std::vector<uint8_t> pixels(32u, 0x5Au);
  assert(client.publish_cpu_frame(cpu_frame, pixels).has_value());
  assert(tx->backend.cpu_frames.at(9u).desc.frameSeq == 55u);
  assert(tx->backend.cpu_frames.at(9u).pixels[0] == 0x5Au);

  auto bad_remove = client.remove_surface(0u);
  assert(!bad_remove.has_value());
  assert(bad_remove.error().code() == NV_MOD_INVALID_ARG);

  assert(client.remove_surface(9u).has_value());
  assert(tx->backend.cpu_frames.empty());
}

void test_live_runtime_router() {
  auto rt = nv::host::testing::DynamicRuntime::open_from_env();
  assert(rt.has_value() && "NV_RUNTIME_LIB must point to libnv_runtime");
  auto session = rt->create_session();
  assert(session.has_value());

  MemoryGpuSurfaceProvider provider;
  GpuSurfaceHostRegistration reg(provider);
  assert(reg.register_with(rt->api()->register_host_ops, rt->api()->unregister_host_ops) >= 0);

  struct SyncWireReply {
    int32_t status = NV_MOD_INTERNAL_ERROR;
    std::vector<uint8_t> bytes;
  };
  NvHostCallbacks hcb{};
  hcb.host_ctx = const_cast<NvModGpuSurfaceHostOps*>(reg.ops());
  hcb.invoke = [](void* ctx, uint32_t service_id, uint32_t method_id, uint64_t request_id,
                  NvBufferSlice req, uint8_t* out_buf, size_t out_cap, size_t* out_len) -> int32_t {
    if (service_id != GpuSurfaceClient::kServiceId) return NV_HOST_UNSUPPORTED;
    SyncWireReply reply{};
    auto on_done = [](void* done_ctx, uint64_t, int32_t st, const uint8_t* ptr, size_t len) noexcept {
      auto* r = static_cast<SyncWireReply*>(done_ctx);
      r->status = st;
      if (ptr != nullptr && len > 0u) r->bytes.assign(ptr, ptr + len);
    };
    const int32_t rc = GpuSurfaceHostRegistration::wire_to_direct_gpu_surface(
        ctx, {0u, 0u}, request_id, method_id, req.ptr, req.len, on_done, &reply);
    if (rc < 0) return rc;
    if (reply.status < 0) return reply.status;
    if (out_len != nullptr) *out_len = reply.bytes.size();
    if (reply.bytes.size() > out_cap) return NV_HOST_BUFFER_TOO_SMALL;
    if (!reply.bytes.empty() && out_buf != nullptr) {
      std::memcpy(out_buf, reply.bytes.data(), reply.bytes.size());
    }
    return NV_HOST_OK;
  };
  assert(session->set_host_callbacks(&hcb) == NV_RUNTIME_OK);

  auto tx = std::make_shared<nv::host::RuntimeRouterTransport>(*session);
  GpuSurfaceClient client(tx);

  auto caps = client.capabilities();
  assert(caps.has_value());
  assert(caps->supported);
  assert(caps->preferredBacking == GpuSurfaceBackingKind::Iosurface);

  CpuFrameDescriptor cpu_frame{};
  cpu_frame.surfaceId = 11u;
  cpu_frame.width = 2u;
  cpu_frame.height = 2u;
  cpu_frame.strideBytes = 8u;
  cpu_frame.pixelFormat = GpuSurfacePixelFormat::Rgba8;
  cpu_frame.frameSeq = 100u;
  std::vector<uint8_t> pixels(16u, 0xCCu);
  assert(client.publish_cpu_frame(cpu_frame, pixels).has_value());
  assert(provider.cpu_frames.at(11u).desc.frameSeq == 100u);

  GpuFrameDescriptor gpu_frame{};
  gpu_frame.surfaceId = 11u;
  gpu_frame.width = 640u;
  gpu_frame.height = 480u;
  gpu_frame.strideBytes = 2560u;
  gpu_frame.backingKind = GpuSurfaceBackingKind::Iosurface;
  gpu_frame.pixelFormat = GpuSurfacePixelFormat::Bgra8;
  gpu_frame.frameSeq = 101u;
  gpu_frame.rawHandle = 0x1000u;
  gpu_frame.auxHandle = 77u;
  assert(client.publish_gpu_frame(gpu_frame).has_value());
  assert(provider.gpu_frames.at(11u).frameSeq == 101u);

  assert(client.remove_surface(11u).has_value());
  assert(provider.cpu_frames.empty());
  assert(provider.gpu_frames.empty());

  tx.reset();
  (void)session->clear_host_callbacks();
  reg.unregister();
}

}  // namespace

int main() {
  test_in_process_and_default_registry();
  test_wire_transport();
  test_live_runtime_router();
  std::printf("gpu-canvas C++ GpuSurfaceClient tests passed\n");
  return 0;
}
