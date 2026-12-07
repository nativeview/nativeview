// Zero-copy `nv.res.shader_uniforms` flat-word decoder & validator (`nv::shader_cxx`).
//
// Wire layout matches `packages/modules/shader/src/uniforms/flat.rs` bit-for-bit:
//   word[0]: content_hash_lo  (xxh64 of words[2..] seeded with `Key64::of("nv.res.shader_uniforms")`)
//   word[1]: content_hash_hi
//   word[2]: count            (<= 32)
//   entries[count]: strictly ascending `(name_hash, name)`:
//     [hash_lo, hash_hi, tag, value_words..., name_byte_len, name_utf8_zero_padded_words...]
#pragma once

#include <array>
#include <bit>
#include <cstddef>
#include <cstdint>
#include <optional>
#include <span>
#include <string_view>

#include <nv/host/api.h>
#include <nv/host/xxh64.hpp>

#include "nv_shader_policy.generated.h"
#include "nv_shader_tables.generated.h"

namespace nv::shader_cxx {

/// `<ShaderUniforms as FlatResource>::KIND`.
inline constexpr host::Key64 kUniformsKind = host::Key64::of("nv.res.shader_uniforms");
static_assert(kUniformsKind.value == NV_TABLE_SHADER_UNIFORMS_RESOURCE_KIND);

/// Maximum number of typed uniform entries permitted in one buffer.
inline constexpr size_t kMaxShaderUniforms = NV_MAX_SHADER_UNIFORMS;
/// Maximum UTF-8 byte length of one shader uniform identifier.
inline constexpr size_t kMaxUniformNameBytes = NV_MAX_UNIFORM_NAME_BYTES;

/// Typed uniform discriminant tags matching `packages/modules/shader/src/uniforms/mod.rs`.
enum class UniformType : uint32_t {
  Float = 1u,
  Vec2 = 2u,
  Vec3 = 3u,
  Vec4 = 4u,
  Color = 5u,
  Int = 6u,
};

/// 8-bit sRGB RGBA color matching `nativeview_abi::ColorRgba`.
struct ColorRgba {
  uint8_t r = 0u;
  uint8_t g = 0u;
  uint8_t b = 0u;
  uint8_t a = 255u;

  [[nodiscard]] static constexpr ColorRgba rgb(uint8_t cr, uint8_t cg, uint8_t cb) noexcept {
    return ColorRgba{cr, cg, cb, 255u};
  }
  [[nodiscard]] static constexpr ColorRgba rgba(uint8_t cr, uint8_t cg, uint8_t cb, uint8_t ca) noexcept {
    return ColorRgba{cr, cg, cb, ca};
  }
  [[nodiscard]] static constexpr ColorRgba from_packed_le(uint32_t word) noexcept {
    return ColorRgba{
        static_cast<uint8_t>(word & 0xFFu),
        static_cast<uint8_t>((word >> 8u) & 0xFFu),
        static_cast<uint8_t>((word >> 16u) & 0xFFu),
        static_cast<uint8_t>((word >> 24u) & 0xFFu),
    };
  }
  [[nodiscard]] constexpr uint32_t pack_le() const noexcept {
    return static_cast<uint32_t>(r) | (static_cast<uint32_t>(g) << 8u) |
           (static_cast<uint32_t>(b) << 16u) | (static_cast<uint32_t>(a) << 24u);
  }
  [[nodiscard]] constexpr std::array<float, 4> to_f32() const noexcept {
    constexpr float kInv255 = 1.0f / 255.0f;
    return {static_cast<float>(r) * kInv255, static_cast<float>(g) * kInv255,
            static_cast<float>(b) * kInv255, static_cast<float>(a) * kInv255};
  }
  friend constexpr bool operator==(ColorRgba, ColorRgba) noexcept = default;
};

/// Returns `true` when IEEE-754 single-precision bit pattern is finite.
[[nodiscard]] constexpr bool is_finite_f32_bits(uint32_t bits) noexcept {
  return (bits & 0x7F800000u) != 0x7F800000u;
}

/// Returns `true` when wire float bits are finite and NOT `-0.0f` (`0x80000000`).
[[nodiscard]] constexpr bool is_canonical_wire_f32_bits(uint32_t bits) noexcept {
  return is_finite_f32_bits(bits) && bits != 0x80000000u;
}

/// Canonicalizes a float for shader evaluation & storage: non-finite values and `-0.0f` become `+0.0f`.
[[nodiscard]] constexpr float sanitize_f32(float v) noexcept {
  const uint32_t bits = std::bit_cast<uint32_t>(v);
  if (!is_finite_f32_bits(bits) || (bits & 0x7FFFFFFFu) == 0u) return 0.0f;
  return v;
}

/// Canonical `xxh64(name, 0)` digest matching `UniformNameHash::of`.
[[nodiscard]] constexpr host::Key64 uniform_name_hash(std::string_view name) noexcept {
  return host::Key64{host::xxh64(name, 0u)};
}

/// Returns `true` when `name` is a non-empty ASCII shader identifier within `kMaxUniformNameBytes`.
[[nodiscard]] constexpr bool is_valid_uniform_name(std::string_view name) noexcept {
  if (name.empty() || name.size() > kMaxUniformNameBytes) return false;
  const auto is_alpha = [](uint8_t c) noexcept {
    return (c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z') || c == '_';
  };
  const auto is_alnum = [&](uint8_t c) noexcept { return is_alpha(c) || (c >= '0' && c <= '9'); };
  if (!is_alpha(static_cast<uint8_t>(name[0]))) return false;
  for (size_t i = 1u; i < name.size(); ++i) {
    if (!is_alnum(static_cast<uint8_t>(name[i]))) return false;
  }
  return true;
}

/// Decoded typed value carried by one shader uniform entry.
struct ShaderUniformValue {
  UniformType type = UniformType::Float;
  std::array<float, 4> f{0.0f, 0.0f, 0.0f, 0.0f};
  ColorRgba color{};
  int32_t i = 0;

  [[nodiscard]] static constexpr ShaderUniformValue make_float(float v) noexcept {
    ShaderUniformValue out{};
    out.type = UniformType::Float;
    out.f[0] = sanitize_f32(v);
    return out;
  }
  [[nodiscard]] static constexpr ShaderUniformValue make_vec2(float x, float y) noexcept {
    ShaderUniformValue out{};
    out.type = UniformType::Vec2;
    out.f = {sanitize_f32(x), sanitize_f32(y), 0.0f, 0.0f};
    return out;
  }
  [[nodiscard]] static constexpr ShaderUniformValue make_vec3(float x, float y, float z) noexcept {
    ShaderUniformValue out{};
    out.type = UniformType::Vec3;
    out.f = {sanitize_f32(x), sanitize_f32(y), sanitize_f32(z), 0.0f};
    return out;
  }
  [[nodiscard]] static constexpr ShaderUniformValue make_vec4(float x, float y, float z, float w) noexcept {
    ShaderUniformValue out{};
    out.type = UniformType::Vec4;
    out.f = {sanitize_f32(x), sanitize_f32(y), sanitize_f32(z), sanitize_f32(w)};
    return out;
  }
  [[nodiscard]] static constexpr ShaderUniformValue make_color(ColorRgba c) noexcept {
    ShaderUniformValue out{};
    out.type = UniformType::Color;
    out.color = c;
    return out;
  }
  [[nodiscard]] static constexpr ShaderUniformValue make_int(int32_t v) noexcept {
    ShaderUniformValue out{};
    out.type = UniformType::Int;
    out.i = v;
    return out;
  }

  [[nodiscard]] constexpr std::optional<float> as_float() const noexcept {
    return type == UniformType::Float ? std::optional<float>(f[0]) : std::nullopt;
  }
  [[nodiscard]] constexpr std::optional<std::array<float, 2>> as_vec2() const noexcept {
    return type == UniformType::Vec2 ? std::optional<std::array<float, 2>>({f[0], f[1]}) : std::nullopt;
  }
  [[nodiscard]] constexpr std::optional<std::array<float, 3>> as_vec3() const noexcept {
    return type == UniformType::Vec3 ? std::optional<std::array<float, 3>>({f[0], f[1], f[2]}) : std::nullopt;
  }
  [[nodiscard]] constexpr std::optional<std::array<float, 4>> as_vec4() const noexcept {
    return type == UniformType::Vec4 ? std::optional<std::array<float, 4>>(f) : std::nullopt;
  }
  [[nodiscard]] constexpr std::optional<ColorRgba> as_color() const noexcept {
    return type == UniformType::Color ? std::optional<ColorRgba>(color) : std::nullopt;
  }
  [[nodiscard]] constexpr std::optional<int32_t> as_int() const noexcept {
    return type == UniformType::Int ? std::optional<int32_t>(i) : std::nullopt;
  }
  [[nodiscard]] constexpr std::optional<std::array<float, 4>> as_rgba_f32() const noexcept {
    if (type == UniformType::Color) return color.to_f32();
    if (type == UniformType::Vec4) return f;
    return std::nullopt;
  }

  friend constexpr bool operator==(const ShaderUniformValue&, const ShaderUniformValue&) noexcept = default;
};

/// Zero-copy borrowed entry yielded while iterating `ShaderUniformsView`.
struct ShaderUniformRef {
  host::Key64 name_hash{};
  std::string_view name{};
  ShaderUniformValue value{};
};

namespace detail {

[[nodiscard]] inline uint32_t read_u32_word(std::span<const uint8_t> bytes, size_t word_index) noexcept {
  return nv_load_u32_le(bytes.data() + word_index * 4u);
}

[[nodiscard]] constexpr uint32_t str_pad_mask(size_t byte_len) noexcept {
  const size_t rem = byte_len & 3u;
  return rem == 0u ? 0u : ~((uint32_t{1} << (rem * 8u)) - 1u);
}

[[nodiscard]] constexpr size_t uniform_value_words(uint32_t tag) noexcept {
  switch (tag) {
    case static_cast<uint32_t>(UniformType::Float): return 1u;
    case static_cast<uint32_t>(UniformType::Vec2): return 2u;
    case static_cast<uint32_t>(UniformType::Vec3): return 3u;
    case static_cast<uint32_t>(UniformType::Vec4): return 4u;
    case static_cast<uint32_t>(UniformType::Color): return 1u;
    case static_cast<uint32_t>(UniformType::Int): return 1u;
    default: return 0u;
  }
}

[[nodiscard]] constexpr bool is_float_uniform_tag(uint32_t tag) noexcept {
  return tag >= static_cast<uint32_t>(UniformType::Float) && tag <= static_cast<uint32_t>(UniformType::Vec4);
}

}  // namespace detail

/// Zero-copy borrowed view over an ingress-validated `nv.res.shader_uniforms` flat resource.
class ShaderUniformsView {
 public:
  class Iterator {
   public:
    Iterator() noexcept = default;
    Iterator(std::span<const uint8_t> bytes, size_t word_pos, size_t remaining) noexcept
        : bytes_(bytes), word_pos_(word_pos), remaining_(remaining) {
      if (remaining_ > 0u) load_current();
    }

    [[nodiscard]] const ShaderUniformRef& operator*() const noexcept { return current_; }
    [[nodiscard]] const ShaderUniformRef* operator->() const noexcept { return &current_; }

    Iterator& operator++() noexcept {
      if (remaining_ > 0u) {
        --remaining_;
        if (remaining_ > 0u) {
          load_current();
        } else {
          current_ = ShaderUniformRef{};
        }
      }
      return *this;
    }

    [[nodiscard]] friend bool operator==(const Iterator& a, const Iterator& b) noexcept {
      return a.remaining_ == b.remaining_ && (a.remaining_ == 0u || a.word_pos_ == b.word_pos_);
    }

   private:
    void load_current() noexcept {
      const size_t total_words = bytes_.size() / 4u;
      if (total_words - word_pos_ < 3u) {
        remaining_ = 0u;
        return;
      }
      const uint32_t lo = detail::read_u32_word(bytes_, word_pos_);
      const uint32_t hi = detail::read_u32_word(bytes_, word_pos_ + 1u);
      const uint32_t tag = detail::read_u32_word(bytes_, word_pos_ + 2u);
      word_pos_ += 3u;

      const size_t val_words = detail::uniform_value_words(tag);
      if (val_words == 0u || total_words - word_pos_ < val_words) {
        remaining_ = 0u;
        return;
      }

      ShaderUniformValue val{};
      switch (static_cast<UniformType>(tag)) {
        case UniformType::Float:
          val = ShaderUniformValue::make_float(std::bit_cast<float>(detail::read_u32_word(bytes_, word_pos_)));
          break;
        case UniformType::Vec2:
          val = ShaderUniformValue::make_vec2(std::bit_cast<float>(detail::read_u32_word(bytes_, word_pos_)),
                                              std::bit_cast<float>(detail::read_u32_word(bytes_, word_pos_ + 1u)));
          break;
        case UniformType::Vec3:
          val = ShaderUniformValue::make_vec3(std::bit_cast<float>(detail::read_u32_word(bytes_, word_pos_)),
                                              std::bit_cast<float>(detail::read_u32_word(bytes_, word_pos_ + 1u)),
                                              std::bit_cast<float>(detail::read_u32_word(bytes_, word_pos_ + 2u)));
          break;
        case UniformType::Vec4:
          val = ShaderUniformValue::make_vec4(std::bit_cast<float>(detail::read_u32_word(bytes_, word_pos_)),
                                              std::bit_cast<float>(detail::read_u32_word(bytes_, word_pos_ + 1u)),
                                              std::bit_cast<float>(detail::read_u32_word(bytes_, word_pos_ + 2u)),
                                              std::bit_cast<float>(detail::read_u32_word(bytes_, word_pos_ + 3u)));
          break;
        case UniformType::Color:
          val = ShaderUniformValue::make_color(ColorRgba::from_packed_le(detail::read_u32_word(bytes_, word_pos_)));
          break;
        case UniformType::Int:
          val = ShaderUniformValue::make_int(static_cast<int32_t>(detail::read_u32_word(bytes_, word_pos_)));
          break;
      }
      word_pos_ += val_words;

      if (total_words - word_pos_ < 1u) {
        remaining_ = 0u;
        return;
      }
      const size_t name_len = detail::read_u32_word(bytes_, word_pos_++);
      const size_t padded_words = (name_len + 3u) / 4u;
      if (total_words - word_pos_ < padded_words) {
        remaining_ = 0u;
        return;
      }
      const std::string_view name(reinterpret_cast<const char*>(bytes_.data() + word_pos_ * 4u), name_len);
      word_pos_ += padded_words;
      current_ = ShaderUniformRef{host::Key64::from_halves(lo, hi), name, val};
    }

    std::span<const uint8_t> bytes_{};
    size_t word_pos_ = 0u;
    size_t remaining_ = 0u;
    ShaderUniformRef current_{};
  };

  /// Validates and wraps raw `nv.res.shader_uniforms` little-endian flat-word bytes with zero allocations.
  [[nodiscard]] static std::optional<ShaderUniformsView> decode(std::span<const uint8_t> bytes) noexcept {
    if ((bytes.size() & 3u) != 0u || bytes.size() < 12u) return std::nullopt;
    const size_t word_count = bytes.size() / 4u;
    const size_t count = detail::read_u32_word(bytes, 2u);
    if (count > kMaxShaderUniforms) return std::nullopt;

    size_t pos = 3u;
    bool has_prev = false;
    host::Key64 prev_hash{};
    std::string_view prev_name{};

    for (size_t i = 0u; i < count; ++i) {
      if (word_count - pos < 3u) return std::nullopt;
      const uint32_t lo = detail::read_u32_word(bytes, pos);
      const uint32_t hi = detail::read_u32_word(bytes, pos + 1u);
      const uint32_t tag = detail::read_u32_word(bytes, pos + 2u);
      const host::Key64 hash = host::Key64::from_halves(lo, hi);
      pos += 3u;

      const size_t val_words = detail::uniform_value_words(tag);
      if (val_words == 0u || word_count - pos < val_words) return std::nullopt;
      if (detail::is_float_uniform_tag(tag)) {
        for (size_t k = 0u; k < val_words; ++k) {
          if (!is_canonical_wire_f32_bits(detail::read_u32_word(bytes, pos + k))) return std::nullopt;
        }
      }
      pos += val_words;

      if (word_count - pos < 1u) return std::nullopt;
      const size_t name_len = detail::read_u32_word(bytes, pos++);
      if (name_len == 0u || name_len > kMaxUniformNameBytes) return std::nullopt;
      const size_t padded_words = (name_len + 3u) / 4u;
      if (word_count - pos < padded_words) return std::nullopt;

      const uint32_t pad_mask = detail::str_pad_mask(name_len);
      if (pad_mask != 0u && (detail::read_u32_word(bytes, pos + padded_words - 1u) & pad_mask) != 0u) {
        return std::nullopt;
      }

      const std::string_view name(reinterpret_cast<const char*>(bytes.data() + pos * 4u), name_len);
      if (!is_valid_uniform_name(name) || uniform_name_hash(name) != hash) return std::nullopt;

      if (has_prev) {
        const bool strictly_greater =
            (prev_hash.value < hash.value) || (prev_hash.value == hash.value && prev_name < name);
        if (!strictly_greater) return std::nullopt;
      }
      has_prev = true;
      prev_hash = hash;
      prev_name = name;
      pos += padded_words;
    }

    if (pos != word_count) return std::nullopt;

    const uint64_t stored_hash =
        host::Key64::from_halves(detail::read_u32_word(bytes, 0u), detail::read_u32_word(bytes, 1u)).value;
    const uint64_t computed_hash = host::xxh64(bytes.subspan(8u), kUniformsKind.value);
    if (stored_hash != computed_hash) return std::nullopt;

    return ShaderUniformsView(bytes, stored_hash, count);
  }

  [[nodiscard]] uint64_t content_hash() const noexcept { return content_hash_; }
  [[nodiscard]] size_t size() const noexcept { return count_; }
  [[nodiscard]] bool empty() const noexcept { return count_ == 0u; }
  [[nodiscard]] std::span<const uint8_t> bytes() const noexcept { return bytes_; }

  [[nodiscard]] Iterator begin() const noexcept { return Iterator(bytes_, 3u, count_); }
  [[nodiscard]] Iterator end() const noexcept { return Iterator(); }

  /// Zero-allocation hash-collision-safe lookup by precomputed `Key64` hash + exact uniform name.
  [[nodiscard]] std::optional<ShaderUniformValue> get_by_hash_and_name(host::Key64 target,
                                                                       std::string_view name) const noexcept {
    for (const ShaderUniformRef& e : *this) {
      if (e.name_hash.value < target.value) continue;
      if (e.name_hash.value > target.value) return std::nullopt;
      if (e.name == name) return e.value;
    }
    return std::nullopt;
  }

  /// Zero-allocation lookup by precomputed `Key64` hash.
  [[nodiscard]] std::optional<ShaderUniformValue> get_by_hash(host::Key64 target) const noexcept {
    for (const ShaderUniformRef& e : *this) {
      if (e.name_hash.value < target.value) continue;
      if (e.name_hash.value > target.value) return std::nullopt;
      return e.value;
    }
    return std::nullopt;
  }

  /// Zero-allocation lookup by exact uniform name.
  [[nodiscard]] std::optional<ShaderUniformValue> get(std::string_view name) const noexcept {
    return get_by_hash_and_name(uniform_name_hash(name), name);
  }

  [[nodiscard]] float float_by_hash_or(host::Key64 target, float def) const noexcept {
    const auto v = get_by_hash(target);
    return (v && v->as_float()) ? *v->as_float() : def;
  }

  [[nodiscard]] std::array<float, 2> vec2_by_hash_or(host::Key64 target,
                                                     std::array<float, 2> def) const noexcept {
    const auto v = get_by_hash(target);
    return (v && v->as_vec2()) ? *v->as_vec2() : def;
  }

  [[nodiscard]] std::array<float, 4> rgba_by_hash_or(host::Key64 target,
                                                     std::array<float, 4> def) const noexcept {
    const auto v = get_by_hash(target);
    return (v && v->as_rgba_f32()) ? *v->as_rgba_f32() : def;
  }

 private:
  ShaderUniformsView(std::span<const uint8_t> bytes, uint64_t content_hash, size_t count) noexcept
      : bytes_(bytes), content_hash_(content_hash), count_(count) {}

  std::span<const uint8_t> bytes_{};
  uint64_t content_hash_ = 0u;
  size_t count_ = 0u;
};

}  // namespace nv::shader_cxx
