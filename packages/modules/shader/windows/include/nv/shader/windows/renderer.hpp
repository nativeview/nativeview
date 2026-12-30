// Standalone Windows Direct2D fragment shader renderer (`nv::shader_windows::ShaderRenderer`)
// backed by `nv::shader_cxx` and optional D3D11 HLSL execution (zero `NvWinHost` / `SceneReader` required).
#pragma once

#include <nv/shader/props.hpp>
#include <nv/shader/windows/hlsl_renderer.hpp>

#include <cstdint>
#include <vector>

#if defined(_WIN32)
#include <d2d1.h>
#endif

namespace nv::shader_windows {

class ShaderRenderer final {
 public:
  ShaderRenderer() noexcept = default;
  ~ShaderRenderer() noexcept = default;

  ShaderRenderer(const ShaderRenderer&) = delete;
  ShaderRenderer& operator=(const ShaderRenderer&) = delete;

#if defined(_WIN32)
  bool paint(ID2D1RenderTarget* rt, const shader_cxx::ShaderProps& props, float x, float y, float width, float height,
             float scale = 1.0f);
#else
  bool paint(const shader_cxx::ShaderProps& props, float x, float y, float width, float height, float scale = 1.0f);
#endif

  void clear() noexcept {
#if defined(_WIN32)
    hlsl_renderer_.reset();
    scratch_bgra_.clear();
#endif
  }

 private:
#if defined(_WIN32)
  D3D11HlslRenderer hlsl_renderer_;
  std::vector<uint8_t> scratch_bgra_;
#endif
};

}  // namespace nv::shader_windows
