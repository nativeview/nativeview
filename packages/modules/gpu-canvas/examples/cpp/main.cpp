// Compiled C++20 quickstart example for GpuSurfaceClient.

#include <nv/gpu_canvas/GpuCanvasHybridSpec.generated.hpp>

#include <array>
#include <cassert>
#include <cstdint>
#include <cstdio>
#include <map>
#include <memory>
#include <span>
#include <vector>

namespace {

using nv::hybrid::CpuFrameDescriptor;
using nv::hybrid::GpuFrameDescriptor;
using nv::hybrid::GpuSurfaceBackingKind;
using nv::hybrid::GpuSurfaceCapabilities;
using nv::hybrid::GpuSurfaceClient;
using nv::hybrid::GpuSurfacePixelFormat;
using nv::hybrid::GpuSurfaceProvider;

class DemoGpuSurfaceProvider final : public GpuSurfaceProvider {
 public:
  std::map<uint32_t, CpuFrameDescriptor> frames;

  GpuSurfaceCapabilities capabilities(NvSurfaceToken) override {
    GpuSurfaceCapabilities caps{};
    caps.supported = true;
    caps.supportsCpuFallback = true;
    caps.preferredBacking = GpuSurfaceBackingKind::CpuBuffer;
    return caps;
  }

  void publishGpuFrame(NvSurfaceToken, const GpuFrameDescriptor&) override {}

  void publishCpuFrame(NvSurfaceToken,
                       const CpuFrameDescriptor& frame,
                       std::span<const uint8_t>) override {
    frames[frame.surfaceId] = frame;
  }

  void removeSurface(NvSurfaceToken, uint32_t surface_id) override {
    frames.erase(surface_id);
  }
};

}  // namespace

int main() {
  auto provider = std::make_shared<DemoGpuSurfaceProvider>();
  nv::host::ServiceRegistry::register_provider(GpuSurfaceClient::kServiceId, provider);

  // #region quickstart
  GpuSurfaceClient gpu;

  auto caps = gpu.capabilities();
  if (!caps || !caps->supported) return 1;

  CpuFrameDescriptor frame{};
  frame.surfaceId = 1u;
  frame.width = 2u;
  frame.height = 2u;
  frame.strideBytes = 8u;
  frame.pixelFormat = GpuSurfacePixelFormat::Rgba8;
  frame.frameSeq = 1u;

  std::array<uint8_t, 16> pixels{};
  pixels.fill(0xFFu);
  if (!gpu.publish_cpu_frame(frame, pixels)) return 1;
  if (!gpu.remove_surface(1u)) return 1;
  // #endregion quickstart

  assert(provider->frames.empty());
  nv::host::ServiceRegistry::clear();
  std::printf("C++ GpuSurfaceClient example passed: preferred=%u\n",
              static_cast<unsigned>(caps->preferredBacking));
  return 0;
}
