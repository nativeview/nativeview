// Dynamic-loaded Direct3D 11 + D3DCompiler 47 custom HLSL SM 5.0 offscreen pixel shader renderer
// for `nv::shader_windows` (zero hard link dependency on `d3d11.lib` / `d3dcompiler.lib`).
#pragma once

#include <nv/shader/uniform_packer.hpp>

#include <algorithm>
#include <cstddef>
#include <cstdint>
#include <cstring>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

#if defined(_WIN32)
#include <d3d11.h>
#include <d3d11shader.h>
#include <d3dcompiler.h>
#include <windows.h>
#endif

namespace nv::shader_windows {

/// Reflected HLSL `cbuffer` layout (slot `b0`) used to pack `iResolution`, `iTime`, `iScale`,
/// and custom `ShaderUniformsView` fields at exact `D3DReflect` byte offsets.
struct HlslCbufferLayout {
  uint32_t aligned_byte_width = 0u;
  std::vector<shader_cxx::ReflectedUniformSlot> slots{};
};

/// Rounds a D3D11 constant buffer size up to the required 16-byte alignment (0 stays 0).
[[nodiscard]] constexpr uint32_t align_hlsl_cbuffer_bytes(uint32_t raw_bytes) noexcept {
  if (raw_bytes == 0u) return 0u;
  return (raw_bytes + 15u) & ~uint32_t{15u};
}

/// Packs `inputs` into `out` according to `layout`, returning the byte width written (or 0).
[[nodiscard]] inline size_t pack_hlsl_cbuffer(const HlslCbufferLayout& layout,
                                              const shader_cxx::CustomUniformInputs& inputs,
                                              std::vector<uint8_t>& out) {
  if (layout.aligned_byte_width == 0u ||
      layout.aligned_byte_width > shader_cxx::kMaxReflectedUniformBufferBytes) {
    out.clear();
    return 0u;
  }
  out.resize(layout.aligned_byte_width);
  return shader_cxx::pack_reflected_uniforms_std140(layout.slots, layout.aligned_byte_width, inputs, out);
}

#if defined(_WIN32)

namespace detail {

// Official IID for `ID3D11ShaderReflection` (D3DCompiler_47.dll), defined inline to avoid
// linking `dxguid.lib` / `d3dcompiler.lib`.
inline constexpr GUID kIidId3d11ShaderReflection = {
    0x8d536ca1u, 0x0ccau, 0x4956u, {0xa8u, 0x37u, 0x78u, 0x69u, 0x63u, 0x75u, 0x55u, 0x84u}};

using PfnD3D11CreateDevice = HRESULT(WINAPI*)(IDXGIAdapter*, D3D_DRIVER_TYPE, HMODULE, UINT,
                                              const D3D_FEATURE_LEVEL*, UINT, UINT, ID3D11Device**,
                                              D3D_FEATURE_LEVEL*, ID3D11DeviceContext**);
using PfnD3DCompile = HRESULT(WINAPI*)(LPCVOID, SIZE_T, LPCSTR, const D3D_SHADER_MACRO*, ID3DInclude*, LPCSTR,
                                       LPCSTR, UINT, UINT, ID3DBlob**, ID3DBlob**);
using PfnD3DReflect = HRESULT(WINAPI*)(LPCVOID, SIZE_T, REFIID, void**);

template <class FnT>
[[nodiscard]] inline FnT load_proc(HMODULE mod, const char* name) noexcept {
  if (mod == nullptr) return nullptr;
  // Cast via `uintptr_t` so GCC/MinGW `-Wcast-function-type` and `-Wpedantic` stay clean under `-Werror`.
  const FARPROC raw = ::GetProcAddress(mod, name);
  return reinterpret_cast<FnT>(reinterpret_cast<uintptr_t>(raw));
}

/// Process-lifetime dynamic loader for `d3d11.dll` and `d3dcompiler_47.dll`.
struct D3D11DynamicApi {
  PfnD3D11CreateDevice create_device = nullptr;
  PfnD3DCompile compile = nullptr;
  PfnD3DReflect reflect = nullptr;

  [[nodiscard]] bool available() const noexcept {
    return create_device != nullptr && compile != nullptr && reflect != nullptr;
  }

  static const D3D11DynamicApi& get() noexcept {
    static const D3D11DynamicApi kApi = []() noexcept {
      D3D11DynamicApi api{};
      // Pin modules for process lifetime so COM/DLL teardown never races during exit.
      HMODULE d3d11 = ::LoadLibraryW(L"d3d11.dll");
      HMODULE d3dc = ::LoadLibraryW(L"d3dcompiler_47.dll");
      if (d3d11 != nullptr && d3dc != nullptr) {
        api.create_device = load_proc<PfnD3D11CreateDevice>(d3d11, "D3D11CreateDevice");
        api.compile = load_proc<PfnD3DCompile>(d3dc, "D3DCompile");
        api.reflect = load_proc<PfnD3DReflect>(d3dc, "D3DReflect");
      }
      return api;
    }();
    return kApi;
  }
};

template <class ComT>
inline void safe_release(ComT*& ptr) noexcept {
  if (ptr != nullptr) {
    ptr->Release();
    ptr = nullptr;
  }
}

[[nodiscard]] inline bool is_synthetic_pad_name(std::string_view name) noexcept {
  if (name.size() <= 4u || !name.starts_with("_pad")) return false;
  for (size_t i = 4u; i < name.size(); ++i) {
    if (name[i] < '0' || name[i] > '9') return false;
  }
  return true;
}

inline void append_reflected_type_slots(ID3D11ShaderReflectionType* type, std::string_view name,
                                        uint32_t base_offset, uint32_t max_bytes,
                                        std::vector<shader_cxx::ReflectedUniformSlot>& out) {
  if (type == nullptr) return;
  D3D11_SHADER_TYPE_DESC tdesc{};
  if (FAILED(type->GetDesc(&tdesc))) return;
  if (tdesc.Elements != 0u) return;

  if (tdesc.Class == D3D_SVC_STRUCT && tdesc.Members > 0u) {
    for (UINT m = 0u; m < tdesc.Members; ++m) {
      const char* mname = type->GetMemberTypeName(m);
      ID3D11ShaderReflectionType* mtype = type->GetMemberTypeByIndex(m);
      if (mname == nullptr || mtype == nullptr) continue;
      D3D11_SHADER_TYPE_DESC mdesc{};
      if (FAILED(mtype->GetDesc(&mdesc))) continue;
      if (mdesc.Offset > max_bytes || base_offset > max_bytes - mdesc.Offset) continue;
      append_reflected_type_slots(mtype, std::string_view(mname), base_offset + mdesc.Offset, max_bytes, out);
    }
    return;
  }

  if (name.empty() || is_synthetic_pad_name(name)) return;
  if (tdesc.Class != D3D_SVC_SCALAR && tdesc.Class != D3D_SVC_VECTOR) return;
  if (tdesc.Rows != 1u || tdesc.Columns < 1u || tdesc.Columns > 4u) return;

  const bool is_float = (tdesc.Type == D3D_SVT_FLOAT);
  const bool is_sint = (tdesc.Type == D3D_SVT_INT);
  const bool is_uint = (tdesc.Type == D3D_SVT_UINT);
  const auto kind = shader_cxx::classify_reflected_uniform(name, tdesc.Columns, is_float, is_sint, is_uint);
  if (!kind) return;

  const uint32_t sz = shader_cxx::reflected_uniform_kind_bytes(*kind);
  if (sz == 0u || base_offset > max_bytes || (max_bytes - base_offset) < sz) return;

  out.push_back(shader_cxx::ReflectedUniformSlot{
      .name_hash = shader_cxx::uniform_name_hash(name),
      .name = std::string(name),
      .offset_bytes = base_offset,
      .size_bytes = sz,
      .kind = *kind,
  });
}

}  // namespace detail

/// Cached compiled HLSL SM 5.0 pixel shader + reflected `cbuffer` layout (`register(b0)`).
struct CompiledHlslProgram {
  ID3D11PixelShader* pixel_shader = nullptr;
  HlslCbufferLayout cbuffer{};
};

struct CompiledHlslDeleter {
  void operator()(CompiledHlslProgram& prog) const noexcept {
    detail::safe_release(prog.pixel_shader);
    prog.cbuffer.aligned_byte_width = 0u;
    prog.cbuffer.slots.clear();
  }
};

/// Offscreen D3D11 custom HLSL SM 5.0 renderer with bounded LRU + negative shader cache and
/// WARP software fallback when no hardware GPU adapter is available.
class D3D11HlslRenderer {
 public:
  explicit D3D11HlslRenderer(size_t max_programs = shader_cxx::kDefaultShaderProgramCacheMaxEntries) noexcept
      : programs_(max_programs) {}

  ~D3D11HlslRenderer() noexcept { reset(); }

  D3D11HlslRenderer(const D3D11HlslRenderer&) = delete;
  D3D11HlslRenderer& operator=(const D3D11HlslRenderer&) = delete;

  /// Renders custom HLSL SM 5.0 pixel shader into premultiplied top-down BGRA8 `out_bgra`.
  /// Returns `false` if D3D11/D3DCompiler is unavailable, HLSL fails compilation, or drawing fails.
  [[nodiscard]] bool render_bgra_premultiplied(uint64_t source_hash, std::string_view hlsl_src, uint32_t w,
                                               uint32_t h, float time_s, float scale,
                                               const shader_cxx::ShaderUniformsView* uniforms,
                                               std::vector<uint8_t>& out_bgra) {
    if (source_hash == 0u || hlsl_src.empty() || w == 0u || h == 0u) return false;
    if (!ensure_device()) return false;

    CompiledHlslProgram* prog = nullptr;
    const auto state = programs_.lookup(source_hash, &prog);
    if (state == shader_cxx::ProgramCacheLookup::Failed) return false;
    if (state == shader_cxx::ProgramCacheLookup::Miss) {
      auto res = compile_and_reflect(hlsl_src);
      if (res.status == CompileStatus::DeviceLost) {
        reset();
        return false;
      }
      if (res.status != CompileStatus::Ok) {
        programs_.insert_failed(source_hash);
        return false;
      }
      prog = programs_.insert_compiled(source_hash, std::move(res.program));
      if (prog == nullptr) return false;
    }

    if (!ensure_targets(w, h)) return false;

    ID3D11Buffer* bound_cb = nullptr;
    if (prog->cbuffer.aligned_byte_width > 0u) {
      const shader_cxx::CustomUniformInputs inputs{
          .width = static_cast<float>(w),
          .height = static_cast<float>(h),
          .time_s = time_s,
          .scale = scale,
          .uniforms = uniforms,
      };
      const size_t packed = pack_hlsl_cbuffer(prog->cbuffer, inputs, cbuffer_scratch_);
      if (packed == 0u || !upload_cbuffer(cbuffer_scratch_)) return false;
      bound_cb = cbuffer_;
    }

    const size_t dst_stride = static_cast<size_t>(w) * 4u;
    const size_t total_bytes = dst_stride * static_cast<size_t>(h);
    if (dst_stride / 4u != w || total_bytes / dst_stride != h) return false;
    out_bgra.resize(total_bytes);

    const FLOAT clear_rgba[4] = {0.0f, 0.0f, 0.0f, 0.0f};
    context_->ClearRenderTargetView(rtv_, clear_rgba);

    D3D11_VIEWPORT vp{};
    vp.TopLeftX = 0.0f;
    vp.TopLeftY = 0.0f;
    vp.Width = static_cast<FLOAT>(w);
    vp.Height = static_cast<FLOAT>(h);
    vp.MinDepth = 0.0f;
    vp.MaxDepth = 1.0f;

    context_->OMSetRenderTargets(1u, &rtv_, nullptr);
    context_->OMSetBlendState(nullptr, nullptr, 0xFFFFFFFFu);
    context_->RSSetViewports(1u, &vp);
    context_->RSSetState(rasterizer_state_);
    context_->IASetInputLayout(nullptr);
    context_->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
    context_->VSSetShader(fullscreen_vs_, nullptr, 0u);
    context_->PSSetShader(prog->pixel_shader, nullptr, 0u);
    context_->PSSetConstantBuffers(0u, 1u, &bound_cb);
    context_->Draw(3u, 0u);

    ID3D11RenderTargetView* null_rtv = nullptr;
    context_->OMSetRenderTargets(1u, &null_rtv, nullptr);
    context_->CopyResource(staging_tex_, rt_tex_);

    D3D11_MAPPED_SUBRESOURCE mapped{};
    const HRESULT map_hr = context_->Map(staging_tex_, 0u, D3D11_MAP_READ, 0u, &mapped);
    if (FAILED(map_hr)) {
      if (is_device_lost(map_hr)) reset();
      return false;
    }
    struct UnmapGuard {
      ID3D11DeviceContext* ctx;
      ID3D11Resource* res;
      ~UnmapGuard() noexcept {
        if (ctx != nullptr && res != nullptr) ctx->Unmap(res, 0u);
      }
    } unmap_guard{context_, staging_tex_};
    if (mapped.pData == nullptr) return false;

    shader_cxx::copy_premultiplied_bgra_strided(static_cast<const uint8_t*>(mapped.pData),
                                                static_cast<size_t>(mapped.RowPitch), w, h, out_bgra.data(), dst_stride);
    return true;
  }

  void trim_programs() noexcept { programs_.clear(); }

  void release_offscreen() noexcept {
    release_targets();
    detail::safe_release(cbuffer_);
    cbuffer_capacity_ = 0u;
    cbuffer_scratch_.clear();
    cbuffer_scratch_.shrink_to_fit();
  }

  void reset() noexcept {
    programs_.clear();
    release_offscreen();
    detail::safe_release(rasterizer_state_);
    detail::safe_release(fullscreen_vs_);
    detail::safe_release(context_);
    detail::safe_release(device_);
    init_failed_ = false;
  }

  [[nodiscard]] size_t cached_program_count() const noexcept { return programs_.size(); }

 private:
  enum class CompileStatus : uint8_t {
    Ok = 0u,
    CompileFailed = 1u,
    DeviceLost = 2u,
  };

  struct CompileResult {
    CompileStatus status = CompileStatus::CompileFailed;
    CompiledHlslProgram program{};
  };

  [[nodiscard]] bool is_device_lost(HRESULT hr) const noexcept {
    if (hr == DXGI_ERROR_DEVICE_REMOVED || hr == DXGI_ERROR_DEVICE_RESET) return true;
    return device_ != nullptr && device_->GetDeviceRemovedReason() != S_OK;
  }

  [[nodiscard]] bool ensure_device() noexcept {
    if (device_ != nullptr && context_ != nullptr && fullscreen_vs_ != nullptr) return true;
    if (init_failed_) return false;

    const auto& api = detail::D3D11DynamicApi::get();
    if (!api.available()) {
      init_failed_ = true;
      return false;
    }

    const D3D_FEATURE_LEVEL levels[] = {D3D_FEATURE_LEVEL_11_0};
    const UINT flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_SINGLETHREADED;
    HRESULT hr = api.create_device(nullptr, D3D_DRIVER_TYPE_HARDWARE, nullptr, flags, levels, 1u, D3D11_SDK_VERSION,
                                   &device_, nullptr, &context_);
    if (FAILED(hr) || device_ == nullptr || context_ == nullptr) {
      detail::safe_release(context_);
      detail::safe_release(device_);
      hr = api.create_device(nullptr, D3D_DRIVER_TYPE_WARP, nullptr, flags, levels, 1u, D3D11_SDK_VERSION, &device_,
                             nullptr, &context_);
    }
    if (FAILED(hr) || device_ == nullptr || context_ == nullptr) {
      reset();
      init_failed_ = true;
      return false;
    }

    ID3DBlob* vs_blob = nullptr;
    ID3DBlob* err_blob = nullptr;
    const std::string_view vs_src(shader_cxx::kFullscreenTriangleVertHlsl);
    hr = api.compile(vs_src.data(), vs_src.size(), "nv_fullscreen_vs.hlsl", nullptr, nullptr, "vs_main", "vs_5_0",
                     D3DCOMPILE_ENABLE_STRICTNESS | D3DCOMPILE_OPTIMIZATION_LEVEL1, 0u, &vs_blob, &err_blob);
    detail::safe_release(err_blob);
    if (FAILED(hr) || vs_blob == nullptr) {
      detail::safe_release(vs_blob);
      reset();
      init_failed_ = true;
      return false;
    }

    hr = device_->CreateVertexShader(vs_blob->GetBufferPointer(), vs_blob->GetBufferSize(), nullptr, &fullscreen_vs_);
    detail::safe_release(vs_blob);
    if (FAILED(hr) || fullscreen_vs_ == nullptr) {
      reset();
      init_failed_ = true;
      return false;
    }

    D3D11_RASTERIZER_DESC rdesc{};
    rdesc.FillMode = D3D11_FILL_SOLID;
    rdesc.CullMode = D3D11_CULL_NONE;
    rdesc.DepthClipEnable = FALSE;
    hr = device_->CreateRasterizerState(&rdesc, &rasterizer_state_);
    if (FAILED(hr) || rasterizer_state_ == nullptr) {
      reset();
      init_failed_ = true;
      return false;
    }
    return true;
  }

  [[nodiscard]] CompileResult compile_and_reflect(std::string_view hlsl_src) {
    const auto& api = detail::D3D11DynamicApi::get();
    if (!api.available() || device_ == nullptr) return {CompileStatus::DeviceLost, {}};

    ID3DBlob* ps_blob = nullptr;
    ID3DBlob* err_blob = nullptr;
    const UINT compile_flags = D3DCOMPILE_ENABLE_STRICTNESS | D3DCOMPILE_OPTIMIZATION_LEVEL1;
    HRESULT hr = api.compile(hlsl_src.data(), hlsl_src.size(), "nv_custom_ps.hlsl", nullptr, nullptr, "fs_main",
                             "ps_5_0", compile_flags, 0u, &ps_blob, &err_blob);
    detail::safe_release(err_blob);
    if (FAILED(hr) || ps_blob == nullptr) {
      detail::safe_release(ps_blob);
      hr = api.compile(hlsl_src.data(), hlsl_src.size(), "nv_custom_ps.hlsl", nullptr, nullptr, "main", "ps_5_0",
                       compile_flags, 0u, &ps_blob, &err_blob);
      detail::safe_release(err_blob);
    }
    if (FAILED(hr) || ps_blob == nullptr) {
      detail::safe_release(ps_blob);
      return {CompileStatus::CompileFailed, {}};
    }

    ID3D11PixelShader* ps = nullptr;
    hr = device_->CreatePixelShader(ps_blob->GetBufferPointer(), ps_blob->GetBufferSize(), nullptr, &ps);
    if (FAILED(hr) || ps == nullptr) {
      const bool lost = is_device_lost(hr);
      detail::safe_release(ps);
      detail::safe_release(ps_blob);
      return {lost ? CompileStatus::DeviceLost : CompileStatus::CompileFailed, {}};
    }

    HlslCbufferLayout layout{};
    ID3D11ShaderReflection* refl = nullptr;
    if (FAILED(api.reflect(ps_blob->GetBufferPointer(), ps_blob->GetBufferSize(), detail::kIidId3d11ShaderReflection,
                           reinterpret_cast<void**>(&refl))) ||
        refl == nullptr) {
      detail::safe_release(ps);
      detail::safe_release(ps_blob);
      return {CompileStatus::CompileFailed, {}};
    }

    D3D11_SHADER_DESC sdesc{};
    if (FAILED(refl->GetDesc(&sdesc))) {
      refl->Release();
      detail::safe_release(ps);
      detail::safe_release(ps_blob);
      return {CompileStatus::CompileFailed, {}};
    }

    if (sdesc.ConstantBuffers > 0u) {
      ID3D11ShaderReflectionConstantBuffer* cb = nullptr;
      for (UINT r = 0u; r < sdesc.BoundResources; ++r) {
        D3D11_SHADER_INPUT_BIND_DESC bdesc{};
        if (SUCCEEDED(refl->GetResourceBindingDesc(r, &bdesc)) && bdesc.Type == D3D_SIT_CBUFFER &&
            bdesc.BindPoint == 0u && bdesc.Name != nullptr) {
          cb = refl->GetConstantBufferByName(bdesc.Name);
          break;
        }
      }
      if (cb == nullptr) {
        refl->Release();
        detail::safe_release(ps);
        detail::safe_release(ps_blob);
        return {CompileStatus::CompileFailed, {}};
      }
      D3D11_SHADER_BUFFER_DESC cbdesc{};
      if (FAILED(cb->GetDesc(&cbdesc)) || cbdesc.Size > shader_cxx::kMaxReflectedUniformBufferBytes) {
        refl->Release();
        detail::safe_release(ps);
        detail::safe_release(ps_blob);
        return {CompileStatus::CompileFailed, {}};
      }
      if (cbdesc.Size > 0u) {
        layout.aligned_byte_width = align_hlsl_cbuffer_bytes(cbdesc.Size);
        for (UINT v = 0u; v < cbdesc.Variables; ++v) {
          ID3D11ShaderReflectionVariable* var = cb->GetVariableByIndex(v);
          if (var == nullptr) continue;
          D3D11_SHADER_VARIABLE_DESC vdesc{};
          if (FAILED(var->GetDesc(&vdesc))) continue;
          ID3D11ShaderReflectionType* vtype = var->GetType();
          const std::string_view vname = vdesc.Name != nullptr ? std::string_view(vdesc.Name) : std::string_view{};
          detail::append_reflected_type_slots(vtype, vname, vdesc.StartOffset, layout.aligned_byte_width, layout.slots);
        }
      }
    }
    refl->Release();
    detail::safe_release(ps_blob);

    CompiledHlslProgram out{};
    out.pixel_shader = ps;
    out.cbuffer = std::move(layout);
    return {CompileStatus::Ok, std::move(out)};
  }

  void release_targets() noexcept {
    detail::safe_release(rtv_);
    detail::safe_release(rt_tex_);
    detail::safe_release(staging_tex_);
    target_w_ = 0u;
    target_h_ = 0u;
  }

  [[nodiscard]] bool ensure_targets(uint32_t w, uint32_t h) noexcept {
    if (rt_tex_ != nullptr && rtv_ != nullptr && staging_tex_ != nullptr && target_w_ == w && target_h_ == h) {
      return true;
    }
    release_targets();

    D3D11_TEXTURE2D_DESC desc{};
    desc.Width = w;
    desc.Height = h;
    desc.MipLevels = 1u;
    desc.ArraySize = 1u;
    desc.Format = DXGI_FORMAT_B8G8R8A8_UNORM;
    desc.SampleDesc.Count = 1u;
    desc.Usage = D3D11_USAGE_DEFAULT;
    desc.BindFlags = D3D11_BIND_RENDER_TARGET;

    HRESULT hr = device_->CreateTexture2D(&desc, nullptr, &rt_tex_);
    if (FAILED(hr) || rt_tex_ == nullptr) {
      if (is_device_lost(hr)) reset();
      else release_targets();
      return false;
    }
    hr = device_->CreateRenderTargetView(rt_tex_, nullptr, &rtv_);
    if (FAILED(hr) || rtv_ == nullptr) {
      if (is_device_lost(hr)) reset();
      else release_targets();
      return false;
    }

    D3D11_TEXTURE2D_DESC sdesc = desc;
    sdesc.Usage = D3D11_USAGE_STAGING;
    sdesc.BindFlags = 0u;
    sdesc.CPUAccessFlags = D3D11_CPU_ACCESS_READ;
    hr = device_->CreateTexture2D(&sdesc, nullptr, &staging_tex_);
    if (FAILED(hr) || staging_tex_ == nullptr) {
      if (is_device_lost(hr)) reset();
      else release_targets();
      return false;
    }

    target_w_ = w;
    target_h_ = h;
    return true;
  }

  [[nodiscard]] bool upload_cbuffer(std::span<const uint8_t> bytes) noexcept {
    const uint32_t needed = align_hlsl_cbuffer_bytes(static_cast<uint32_t>(bytes.size()));
    if (needed == 0u) return false;
    if (cbuffer_ == nullptr || cbuffer_capacity_ < needed) {
      detail::safe_release(cbuffer_);
      cbuffer_capacity_ = 0u;
      D3D11_BUFFER_DESC bdesc{};
      bdesc.ByteWidth = needed;
      bdesc.Usage = D3D11_USAGE_DYNAMIC;
      bdesc.BindFlags = D3D11_BIND_CONSTANT_BUFFER;
      bdesc.CPUAccessFlags = D3D11_CPU_ACCESS_WRITE;
      const HRESULT hr = device_->CreateBuffer(&bdesc, nullptr, &cbuffer_);
      if (FAILED(hr) || cbuffer_ == nullptr) {
        if (is_device_lost(hr)) reset();
        return false;
      }
      cbuffer_capacity_ = needed;
    }
    D3D11_MAPPED_SUBRESOURCE mapped{};
    const HRESULT map_hr = context_->Map(cbuffer_, 0u, D3D11_MAP_WRITE_DISCARD, 0u, &mapped);
    if (FAILED(map_hr)) {
      if (is_device_lost(map_hr)) reset();
      return false;
    }
    struct UnmapGuard {
      ID3D11DeviceContext* ctx;
      ID3D11Resource* res;
      ~UnmapGuard() noexcept {
        if (ctx != nullptr && res != nullptr) ctx->Unmap(res, 0u);
      }
    } unmap_guard{context_, cbuffer_};
    if (mapped.pData == nullptr) return false;
    std::memcpy(mapped.pData, bytes.data(), bytes.size());
    return true;
  }

  ID3D11Device* device_ = nullptr;
  ID3D11DeviceContext* context_ = nullptr;
  ID3D11VertexShader* fullscreen_vs_ = nullptr;
  ID3D11RasterizerState* rasterizer_state_ = nullptr;
  ID3D11Texture2D* rt_tex_ = nullptr;
  ID3D11RenderTargetView* rtv_ = nullptr;
  ID3D11Texture2D* staging_tex_ = nullptr;
  ID3D11Buffer* cbuffer_ = nullptr;
  uint32_t target_w_ = 0u;
  uint32_t target_h_ = 0u;
  uint32_t cbuffer_capacity_ = 0u;
  bool init_failed_ = false;
  std::vector<uint8_t> cbuffer_scratch_{};
  shader_cxx::ShaderProgramCache<CompiledHlslProgram, CompiledHlslDeleter> programs_;
};

#endif  // defined(_WIN32)

}  // namespace nv::shader_windows
