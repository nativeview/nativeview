// Shared C++20 custom GPU shader helpers (`nv::shader_cxx`):
//   - Reflection-driven and canonical std140 uniform buffer packing (`pack_reflected_uniforms_std140`,
//     `pack_custom_uniforms_std140`) matching `nativeview-shader-compiler::ShaderReflection::pack_std140`
//   - Bounded LRU compiled-program cache with negative caching (`ShaderProgramCache`)
//   - Fullscreen triangle vertex shaders (HLSL SM 5.0, GLSL ES 3.00, Desktop GLSL 330 core)
//   - GLSL ES 3.00 -> Desktop Core 3.30 header adapter, SPIR-V header inspection, and
//     premultiplied pixel readback conversions for Windows D2D, Qt 6, and GTK4.
#pragma once

#include <algorithm>
#include <array>
#include <bit>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <cstring>
#include <list>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <unordered_map>
#include <utility>
#include <vector>

#include <nv/host/api.h>
#include <nv/host/xxh64.hpp>

#include "source.hpp"
#include "uniforms.hpp"

namespace nv::shader_cxx {

/// Default maximum compiled custom GPU programs retained per desktop renderer (including negative entries).
inline constexpr size_t kDefaultShaderProgramCacheMaxEntries = 64u;
/// Maximum uniform/cbuffer byte size accepted from GPU shader reflection.
inline constexpr size_t kMaxReflectedUniformBufferBytes = 4096u;

/// Precomputed `xxh64` hashes for engine-supplied built-in fragment shader uniforms.
inline constexpr host::Key64 kBuiltinResolution = host::Key64::of("iResolution");
inline constexpr host::Key64 kBuiltinTime = host::Key64::of("iTime");
inline constexpr host::Key64 kBuiltinScale = host::Key64::of("iScale");

/// Returns `true` when `name` is one of the engine-managed built-in fragment shader uniforms
/// (`iResolution`, `iTime`, `iScale`) that user uniform buffers must never overwrite.
[[nodiscard]] inline bool is_builtin_shader_uniform(std::string_view name) noexcept {
  return name == "iResolution" || name == "iTime" || name == "iScale";
}

/// Reflected uniform slot type for custom GPU constant buffers (HLSL `cbuffer`, std140 UBOs).
enum class ReflectedUniformKind : uint8_t {
  Resolution = 0u,
  Time = 1u,
  Scale = 2u,
  Float = 3u,
  Vec2 = 4u,
  Vec3 = 5u,
  Vec4 = 6u,
  Int = 7u,
  Uint = 8u,
};

/// Reflected scalar/vector member inside a GPU uniform buffer.
struct ReflectedUniformSlot {
  host::Key64 name_hash{};
  std::string name{};
  uint32_t offset_bytes = 0u;
  uint32_t size_bytes = 0u;
  ReflectedUniformKind kind = ReflectedUniformKind::Float;
};

/// Frame-level built-in and user uniform inputs for custom GPU shader execution.
struct CustomUniformInputs {
  float width = 0.0f;
  float height = 0.0f;
  float time_s = 0.0f;
  float scale = 1.0f;
  const ShaderUniformsView* uniforms = nullptr;
};

/// Sanitizes device pixel scale (`scale > 0 && isfinite`, else `1.0f`).
[[nodiscard]] inline float sanitize_scale(float scale) noexcept {
  return (std::isfinite(scale) && scale > 0.0f) ? sanitize_f32(scale) : 1.0f;
}

/// Classifies a reflected scalar/vector uniform member by name and element type.
[[nodiscard]] inline std::optional<ReflectedUniformKind> classify_reflected_uniform(std::string_view name,
                                                                                    uint32_t components,
                                                                                    bool is_float, bool is_sint,
                                                                                    bool is_uint) noexcept {
  if (is_float) {
    if (components == 1u) {
      const host::Key64 h = uniform_name_hash(name);
      if (h == kBuiltinTime && name == "iTime") return ReflectedUniformKind::Time;
      if (h == kBuiltinScale && name == "iScale") return ReflectedUniformKind::Scale;
      return ReflectedUniformKind::Float;
    }
    if (components == 2u) {
      const host::Key64 h = uniform_name_hash(name);
      if (h == kBuiltinResolution && name == "iResolution") return ReflectedUniformKind::Resolution;
      return ReflectedUniformKind::Vec2;
    }
    if (components == 3u) return ReflectedUniformKind::Vec3;
    if (components == 4u) return ReflectedUniformKind::Vec4;
    return std::nullopt;
  }
  if (components == 1u && is_sint) return ReflectedUniformKind::Int;
  if (components == 1u && is_uint) return ReflectedUniformKind::Uint;
  return std::nullopt;
}

/// Returns the byte width of one `ReflectedUniformKind` value.
[[nodiscard]] constexpr uint32_t reflected_uniform_kind_bytes(ReflectedUniformKind kind) noexcept {
  switch (kind) {
    case ReflectedUniformKind::Resolution:
    case ReflectedUniformKind::Vec2:
      return 8u;
    case ReflectedUniformKind::Vec3:
      return 12u;
    case ReflectedUniformKind::Vec4:
      return 16u;
    case ReflectedUniformKind::Time:
    case ReflectedUniformKind::Scale:
    case ReflectedUniformKind::Float:
    case ReflectedUniformKind::Int:
    case ReflectedUniformKind::Uint:
      return 4u;
  }
  return 0u;
}

/// Zero-allocation std140 / HLSL `cbuffer` packer matching `ShaderReflection::pack_std140`.
/// Zeroes `out[0..buffer_size_bytes]` and writes little-endian IEEE-754 sanitized values into
/// each reflected slot. Returns `buffer_size_bytes` on success, or `0` if invalid/too small.
[[nodiscard]] inline size_t pack_reflected_uniforms_std140(std::span<const ReflectedUniformSlot> uniform_slots,
                                                           size_t buffer_size_bytes,
                                                           const CustomUniformInputs& inputs,
                                                           std::span<uint8_t> out) noexcept {
  if (buffer_size_bytes == 0u || buffer_size_bytes > kMaxReflectedUniformBufferBytes ||
      out.size() < buffer_size_bytes) {
    return 0u;
  }
  std::memset(out.data(), 0, buffer_size_bytes);

  const float w = sanitize_f32(inputs.width);
  const float h = sanitize_f32(inputs.height);
  const float t = sanitize_f32(inputs.time_s);
  const float sc = sanitize_scale(inputs.scale);

  const auto write_f32 = [&](size_t off, float v) noexcept {
    nv_store_u32_le(out.data() + off, std::bit_cast<uint32_t>(sanitize_f32(v)));
  };

  for (const ReflectedUniformSlot& slot : uniform_slots) {
    const uint32_t need = reflected_uniform_kind_bytes(slot.kind);
    if (need == 0u || slot.size_bytes < need) continue;
    const size_t off = static_cast<size_t>(slot.offset_bytes);
    if (off > buffer_size_bytes || (buffer_size_bytes - off) < need) continue;

    switch (slot.kind) {
      case ReflectedUniformKind::Resolution:
        write_f32(off + 0u, w);
        write_f32(off + 4u, h);
        continue;
      case ReflectedUniformKind::Time:
        write_f32(off, t);
        continue;
      case ReflectedUniformKind::Scale:
        write_f32(off, sc);
        continue;
      default:
        break;
    }

    if (inputs.uniforms == nullptr) continue;
    const auto val = inputs.uniforms->get_by_hash_and_name(slot.name_hash, slot.name);
    if (!val) continue;

    switch (slot.kind) {
      case ReflectedUniformKind::Float:
        if (const auto v = val->as_float()) write_f32(off, *v);
        break;
      case ReflectedUniformKind::Vec2:
        if (const auto v = val->as_vec2()) {
          write_f32(off + 0u, (*v)[0]);
          write_f32(off + 4u, (*v)[1]);
        }
        break;
      case ReflectedUniformKind::Vec3:
        if (const auto v = val->as_vec3()) {
          write_f32(off + 0u, (*v)[0]);
          write_f32(off + 4u, (*v)[1]);
          write_f32(off + 8u, (*v)[2]);
        }
        break;
      case ReflectedUniformKind::Vec4:
        if (const auto v = val->as_rgba_f32()) {
          write_f32(off + 0u, (*v)[0]);
          write_f32(off + 4u, (*v)[1]);
          write_f32(off + 8u, (*v)[2]);
          write_f32(off + 12u, (*v)[3]);
        }
        break;
      case ReflectedUniformKind::Int:
        if (const auto v = val->as_int()) {
          nv_store_u32_le(out.data() + off, static_cast<uint32_t>(*v));
        }
        break;
      case ReflectedUniformKind::Uint:
        if (const auto v = val->as_int()) {
          nv_store_u32_le(out.data() + off, static_cast<uint32_t>(*v));
        }
        break;
      case ReflectedUniformKind::Resolution:
      case ReflectedUniformKind::Time:
      case ReflectedUniformKind::Scale:
        break;
    }
  }
  return buffer_size_bytes;
}

/// Packs built-in `(iResolution, iTime, iScale)` followed by all entries in `inputs.uniforms` into
/// a canonical 16-byte-rounded std140 byte buffer. Returns the packed byte length.
[[nodiscard]] inline size_t pack_custom_uniforms_std140(const CustomUniformInputs& inputs,
                                                        std::vector<uint8_t>& out) {
  auto align_up = [](size_t off, size_t align) noexcept -> size_t {
    return (off + (align - 1u)) & ~(align - 1u);
  };

  size_t total = 16u;  // iResolution (0..8), iTime (8..12), iScale (12..16)
  if (inputs.uniforms != nullptr) {
    for (const ShaderUniformRef& entry : *inputs.uniforms) {
      size_t align = 4u;
      size_t sz = 4u;
      switch (entry.value.type) {
        case UniformType::Float:
        case UniformType::Int:
          align = 4u;
          sz = 4u;
          break;
        case UniformType::Vec2:
          align = 8u;
          sz = 8u;
          break;
        case UniformType::Vec3:
          align = 16u;
          sz = 12u;
          break;
        case UniformType::Vec4:
        case UniformType::Color:
          align = 16u;
          sz = 16u;
          break;
      }
      total = align_up(total, align) + sz;
    }
  }
  total = align_up(total, 16u);
  if (total > kMaxReflectedUniformBufferBytes) {
    out.clear();
    return 0u;
  }

  out.assign(total, 0u);
  const auto write_f32 = [&](size_t off, float v) noexcept {
    nv_store_u32_le(out.data() + off, std::bit_cast<uint32_t>(sanitize_f32(v)));
  };
  write_f32(0u, inputs.width);
  write_f32(4u, inputs.height);
  write_f32(8u, inputs.time_s);
  write_f32(12u, sanitize_scale(inputs.scale));

  size_t cursor = 16u;
  if (inputs.uniforms != nullptr) {
    for (const ShaderUniformRef& entry : *inputs.uniforms) {
      switch (entry.value.type) {
        case UniformType::Float:
          cursor = align_up(cursor, 4u);
          write_f32(cursor, entry.value.f[0]);
          cursor += 4u;
          break;
        case UniformType::Vec2:
          cursor = align_up(cursor, 8u);
          write_f32(cursor + 0u, entry.value.f[0]);
          write_f32(cursor + 4u, entry.value.f[1]);
          cursor += 8u;
          break;
        case UniformType::Vec3:
          cursor = align_up(cursor, 16u);
          write_f32(cursor + 0u, entry.value.f[0]);
          write_f32(cursor + 4u, entry.value.f[1]);
          write_f32(cursor + 8u, entry.value.f[2]);
          cursor += 12u;
          break;
        case UniformType::Vec4:
          cursor = align_up(cursor, 16u);
          write_f32(cursor + 0u, entry.value.f[0]);
          write_f32(cursor + 4u, entry.value.f[1]);
          write_f32(cursor + 8u, entry.value.f[2]);
          write_f32(cursor + 12u, entry.value.f[3]);
          cursor += 16u;
          break;
        case UniformType::Color: {
          cursor = align_up(cursor, 16u);
          const auto rgba = entry.value.color.to_f32();
          write_f32(cursor + 0u, rgba[0]);
          write_f32(cursor + 4u, rgba[1]);
          write_f32(cursor + 8u, rgba[2]);
          write_f32(cursor + 12u, rgba[3]);
          cursor += 16u;
          break;
        }
        case UniformType::Int:
          cursor = align_up(cursor, 4u);
          nv_store_u32_le(out.data() + cursor, static_cast<uint32_t>(entry.value.i));
          cursor += 4u;
          break;
      }
    }
  }
  return total;
}

/// Lookup result for `ShaderProgramCache`.
enum class ProgramCacheLookup : uint8_t {
  Miss = 0u,
  Hit = 1u,
  Failed = 2u,
};

/// Bounded O(1) LRU cache for compiled GPU shader programs keyed by `ShaderSourceView::content_hash()`,
/// with built-in negative caching so invalid shaders are never recompiled on every paint.
template <class ProgramT, class DestroyFn>
class ShaderProgramCache {
 public:
  explicit ShaderProgramCache(size_t max_entries = kDefaultShaderProgramCacheMaxEntries,
                              DestroyFn destroy = DestroyFn{}) noexcept
      : max_entries_(std::max<size_t>(1u, max_entries)), destroy_(std::move(destroy)) {}

  ~ShaderProgramCache() noexcept { clear(); }

  ShaderProgramCache(const ShaderProgramCache&) = delete;
  ShaderProgramCache& operator=(const ShaderProgramCache&) = delete;

  [[nodiscard]] ProgramCacheLookup lookup(uint64_t source_hash, ProgramT** out_program) noexcept {
    if (out_program != nullptr) *out_program = nullptr;
    const auto it = index_.find(source_hash);
    if (it == index_.end()) return ProgramCacheLookup::Miss;
    lru_.splice(lru_.begin(), lru_, it->second);
    if (it->second->failed) return ProgramCacheLookup::Failed;
    if (out_program != nullptr) *out_program = &it->second->program;
    return ProgramCacheLookup::Hit;
  }

  [[nodiscard]] ProgramT* insert_compiled(uint64_t source_hash, ProgramT program) noexcept {
    if (const auto it = index_.find(source_hash); it != index_.end()) {
      if (!it->second->failed) destroy_(it->second->program);
      it->second->program = std::move(program);
      it->second->failed = false;
      lru_.splice(lru_.begin(), lru_, it->second);
      return &it->second->program;
    }
    evict_to(max_entries_ - 1u);
    bool pushed = false;
    try {
      lru_.push_front(Node{source_hash, ProgramT{}, false});
      pushed = true;
      index_.emplace(source_hash, lru_.begin());
    } catch (...) {
      if (pushed) lru_.pop_front();
      destroy_(program);
      return nullptr;
    }
    lru_.front().program = std::move(program);
    return &lru_.front().program;
  }

  void insert_failed(uint64_t source_hash) noexcept {
    if (const auto it = index_.find(source_hash); it != index_.end()) {
      if (!it->second->failed) destroy_(it->second->program);
      it->second->program = ProgramT{};
      it->second->failed = true;
      lru_.splice(lru_.begin(), lru_, it->second);
      return;
    }
    evict_to(max_entries_ - 1u);
    bool pushed = false;
    try {
      lru_.push_front(Node{source_hash, ProgramT{}, true});
      pushed = true;
      index_.emplace(source_hash, lru_.begin());
    } catch (...) {
      if (pushed) lru_.pop_front();
    }
  }

  void clear() noexcept {
    for (auto& node : lru_) {
      if (!node.failed) destroy_(node.program);
    }
    index_.clear();
    lru_.clear();
  }

  [[nodiscard]] size_t size() const noexcept { return lru_.size(); }
  [[nodiscard]] bool empty() const noexcept { return lru_.empty(); }
  [[nodiscard]] size_t max_entries() const noexcept { return max_entries_; }

 private:
  struct Node {
    uint64_t key = 0u;
    ProgramT program{};
    bool failed = false;
  };

  void evict_to(size_t target_entries) noexcept {
    while (lru_.size() > target_entries) {
      Node& tail = lru_.back();
      index_.erase(tail.key);
      if (!tail.failed) destroy_(tail.program);
      lru_.pop_back();
    }
  }

  size_t max_entries_ = kDefaultShaderProgramCacheMaxEntries;
  DestroyFn destroy_{};
  std::list<Node> lru_;
  std::unordered_map<uint64_t, typename std::list<Node>::iterator> index_;
};

/// HLSL SM 5.0 fullscreen triangle vertex shader (`vs_5_0`, entry `vs_main`).
inline constexpr const char* kFullscreenTriangleVertHlsl =
    "float4 vs_main(uint vid : SV_VertexID) : SV_Position {\n"
    "  float2 p = float2((vid == 1u) ? 3.0 : -1.0, (vid == 2u) ? 3.0 : -1.0);\n"
    "  return float4(p, 0.0, 1.0);\n"
    "}\n";

/// GLSL ES 3.00 fullscreen triangle vertex shader (`#version 300 es`).
inline constexpr const char* kFullscreenTriangleVertGlslEs300 =
    "#version 300 es\n"
    "precision highp float;\n"
    "void main() {\n"
    "  vec2 p = vec2((gl_VertexID == 1) ? 3.0 : -1.0, (gl_VertexID == 2) ? 3.0 : -1.0);\n"
    "  gl_Position = vec4(p, 0.0, 1.0);\n"
    "}\n";

/// Desktop OpenGL 3.3 Core fullscreen triangle vertex shader (`#version 330 core`).
inline constexpr const char* kFullscreenTriangleVertGlsl330Core =
    "#version 330 core\n"
    "void main() {\n"
    "  vec2 p = vec2((gl_VertexID == 1) ? 3.0 : -1.0, (gl_VertexID == 2) ? 3.0 : -1.0);\n"
    "  gl_Position = vec4(p, 0.0, 1.0);\n"
    "}\n";

/// Adapts a `#version 300 es` fragment shader for desktop OpenGL 3.3 Core Profile contexts by
/// rewriting (or prepending) `#version 330 core` and stripping top-level `precision <qual> <type>;`
/// directives (which fail under hosts such as Qt `QOpenGLShader` that `#define highp` to empty on
/// Desktop GL).
[[nodiscard]] inline std::string adapt_glsl_es300_for_desktop_core(std::string_view glsl_es300) {
  constexpr std::string_view kEsVersion = "#version 300 es";
  size_t start = 0u;
  while (start < glsl_es300.size() && (glsl_es300[start] == ' ' || glsl_es300[start] == '\t' ||
                                       glsl_es300[start] == '\r' || glsl_es300[start] == '\n')) {
    ++start;
  }
  std::string_view body = glsl_es300.substr(start);
  std::string out;
  out.reserve(glsl_es300.size() + 24u);
  if (body.starts_with(kEsVersion)) {
    out.append("#version 330 core");
    body.remove_prefix(kEsVersion.size());
  } else if (!body.starts_with("#version")) {
    out.append("#version 330 core\n");
  }
  size_t pos = 0u;
  while (pos < body.size()) {
    const size_t nl = body.find('\n', pos);
    const size_t line_end = (nl == std::string_view::npos) ? body.size() : (nl + 1u);
    const std::string_view line = body.substr(pos, line_end - pos);
    std::string_view rem = line;
    bool stripped_any = false;
    while (true) {
      size_t lead = 0u;
      while (lead < rem.size() && (rem[lead] == ' ' || rem[lead] == '\t')) ++lead;
      const std::string_view trimmed = rem.substr(lead);
      if (trimmed.starts_with("precision") && trimmed.size() > 9u &&
          (trimmed[9u] == ' ' || trimmed[9u] == '\t')) {
        const size_t semi = trimmed.find(';');
        if (semi != std::string_view::npos) {
          rem = trimmed.substr(semi + 1u);
          stripped_any = true;
          continue;
        }
      }
      break;
    }
    if (!stripped_any) {
      out.append(line);
    } else {
      size_t ws = 0u;
      while (ws < rem.size() && (rem[ws] == ' ' || rem[ws] == '\t')) ++ws;
      const std::string_view tail = rem.substr(ws);
      if (!tail.empty()) {
        out.append(tail);
      } else if (nl != std::string_view::npos) {
        out.push_back('\n');
      }
    }
    pos = line_end;
  }
  return out;
}

/// Decoded SPIR-V module header metadata from `ShaderSourceView::spirv_bytes()`.
struct SpirvHeaderInfo {
  uint32_t version_major = 0u;
  uint32_t version_minor = 0u;
  uint32_t generator = 0u;
  uint32_t bound = 0u;
  size_t word_count = 0u;
};

/// Inspects the validated SPIR-V 5-word header attached to `source`, or `std::nullopt` if absent.
[[nodiscard]] inline std::optional<SpirvHeaderInfo> inspect_spirv_header(const ShaderSourceView& source) noexcept {
  const std::span<const uint8_t> spv = source.spirv_bytes();
  if (spv.size() < kShaderSpirvMinWords * 4u) return std::nullopt;
  const uint32_t magic = nv_load_u32_le(spv.data() + 0u);
  const uint32_t version = nv_load_u32_le(spv.data() + 4u);
  const uint32_t generator = nv_load_u32_le(spv.data() + 8u);
  const uint32_t bound = nv_load_u32_le(spv.data() + 12u);
  const uint32_t schema = nv_load_u32_le(spv.data() + 16u);
  if (magic != kShaderSpirvMagic || bound == 0u || schema != 0u) return std::nullopt;
  return SpirvHeaderInfo{
      .version_major = (version >> 16u) & 0xFFu,
      .version_minor = (version >> 8u) & 0xFFu,
      .generator = generator,
      .bound = bound,
      .word_count = spv.size() / 4u,
  };
}

/// Clamps one premultiplied 8-bit color channel so malformed shaders never emit invalid `c > a`
/// pixels into Cairo / Qt / Direct2D / CoreGraphics premultiplied surfaces.
[[nodiscard]] constexpr uint8_t clamp_premultiplied_channel(uint8_t c, uint8_t a) noexcept {
  return c <= a ? c : a;
}

/// Shared strided premultiplied 8-bit pixel conversion (optional vertical flip and R/B swizzle).
/// Preserves premultiplied fragment output (`ShaderSource` contract: `rgb <= a`) without
/// double-premultiplying, defensively clamping any channel exceeding alpha.
template <bool FlipY, bool SwapRB>
inline void convert_premultiplied_strided(const uint8_t* src, size_t src_stride, uint32_t w, uint32_t h,
                                          uint8_t* dst, size_t dst_stride) noexcept {
  if (src == nullptr || dst == nullptr || w == 0u || h == 0u) return;
  const size_t row_bytes = static_cast<size_t>(w) * 4u;
  if (src_stride < row_bytes || dst_stride < row_bytes) return;
  for (uint32_t y = 0u; y < h; ++y) {
    const uint32_t src_y = FlipY ? (h - 1u - y) : y;
    const uint8_t* srow = src + static_cast<size_t>(src_y) * src_stride;
    uint8_t* drow = dst + static_cast<size_t>(y) * dst_stride;
    for (uint32_t x = 0u; x < w; ++x) {
      const size_t o = static_cast<size_t>(x) * 4u;
      const uint8_t a = srow[o + 3u];
      const uint8_t c0 = clamp_premultiplied_channel(srow[o + (SwapRB ? 2u : 0u)], a);
      const uint8_t c1 = clamp_premultiplied_channel(srow[o + 1u], a);
      const uint8_t c2 = clamp_premultiplied_channel(srow[o + (SwapRB ? 0u : 2u)], a);
      drow[o + 0u] = c0;
      drow[o + 1u] = c1;
      drow[o + 2u] = c2;
      drow[o + 3u] = a;
    }
  }
}

/// Flips OpenGL bottom-up premultiplied RGBA8 (`glReadPixels`) into top-down premultiplied
/// RGBA8888 (for Qt `QImage::Format_RGBA8888_Premultiplied`), defensively clamping `r, g, b <= a`.
inline void flip_premultiplied_rgba_to_rgba_strided(const uint8_t* src_bottom_up_rgba, uint32_t w, uint32_t h,
                                                    uint8_t* dst_top_down, size_t dst_stride) noexcept {
  convert_premultiplied_strided<true, false>(src_bottom_up_rgba, static_cast<size_t>(w) * 4u, w, h, dst_top_down,
                                             dst_stride);
}

/// Flips and swizzles OpenGL bottom-up premultiplied RGBA8 (`glReadPixels`) into top-down
/// premultiplied `CAIRO_FORMAT_ARGB32` (little-endian BGRA8 bytes), defensively clamping `r, g, b <= a`.
inline void flip_premultiplied_rgba_to_argb32_strided(const uint8_t* src_bottom_up_rgba, uint32_t w, uint32_t h,
                                                      uint8_t* dst_top_down, size_t dst_stride) noexcept {
  convert_premultiplied_strided<true, true>(src_bottom_up_rgba, static_cast<size_t>(w) * 4u, w, h, dst_top_down,
                                            dst_stride);
}

/// Copies top-down premultiplied BGRA8 (`DXGI_FORMAT_B8G8R8A8_UNORM`) into top-down premultiplied
/// BGRA8 (`D2D1_ALPHA_MODE_PREMULTIPLIED`), defensively clamping `b, g, r <= a`.
inline void copy_premultiplied_bgra_strided(const uint8_t* src_bgra, size_t src_stride, uint32_t w, uint32_t h,
                                            uint8_t* dst_bgra, size_t dst_stride) noexcept {
  convert_premultiplied_strided<false, false>(src_bgra, src_stride, w, h, dst_bgra, dst_stride);
}

/// Defensively clamps premultiplied RGBA8/BGRA8 pixels in place (`c <= a`) so malformed shaders
/// cannot produce out-of-range premultiplied channels for CoreGraphics / Direct2D compositing.
inline void clamp_premultiplied_rgba_in_place(uint8_t* pixels, size_t stride, uint32_t w, uint32_t h) noexcept {
  convert_premultiplied_strided<false, false>(pixels, stride, w, h, pixels, stride);
}

}  // namespace nv::shader_cxx
