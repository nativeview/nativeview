#pragma once

#include <nv/host/api.h>
#include <nv/shader/uniforms.hpp>

#import <CoreGraphics/CoreGraphics.h>
#import <Foundation/Foundation.h>

#include <cstddef>
#include <cstdint>
#include <memory>
#include <string_view>
#include <utility>

namespace nv::shader::apple {

enum class MetalStatus : uint8_t { Unavailable, Failed, Rendered };

CGImageRef make_cgimage_from_rgba(NSData *pixels, uint32_t w, uint32_t h, size_t row_bytes) noexcept;

class AppleMetalRenderer {
 public:
  AppleMetalRenderer();
  ~AppleMetalRenderer() noexcept;
  AppleMetalRenderer(const AppleMetalRenderer &) = delete;
  AppleMetalRenderer &operator=(const AppleMetalRenderer &) = delete;

  std::pair<MetalStatus, CGImageRef> render_custom(uint64_t source_hash, std::string_view msl, uint32_t w,
                                                   uint32_t h, float time_s, float scale,
                                                   const nv::shader_cxx::ShaderUniformsView *uniforms) noexcept;
  void trim_memory(NvMemoryPressureLevel level) noexcept;
  void clear() noexcept;

 private:
  struct Impl;
  std::unique_ptr<Impl> impl_;
};

}  // namespace nv::shader::apple
