// Zero-copy `nv.res.shader_source` flat-word decoder & validator (`nv::shader_cxx`).
//
// Wire layout matches `packages/modules/shader/src/source/` bit-for-bit:
//   word[0]: content_hash_lo  (xxh64 of words[2..] seeded with `Key64::of("nv.res.shader_source")`)
//   word[1]: content_hash_hi
//   word[2]: lang_mask        (non-zero subset of SKSL | GLSL_ES300 | WGSL | MSL | HLSL | SPIRV)
//   word[3]: spirv_word_count (0 iff BIT_SPIRV unset; otherwise SHADER_SPIRV_MIN_WORDS..=MAX_SHADER_SPIRV_BYTES/4)
//   word[4 .. 4 + spirv_word_count]: aligned little-endian SPIR-V `uint32_t` words
//   word[4 + spirv_word_count .. 4 + spirv_word_count + 5]: [len_sksl, len_glsl_es300, len_wgsl, len_msl, len_hlsl]
//   word[4 + spirv_word_count + 5 ..]: concatenated UTF-8 bytes of the 5 strings, zero-padded to a 4-byte boundary.
#pragma once

#include <array>
#include <bit>
#include <cstddef>
#include <cstdint>
#include <limits>
#include <optional>
#include <span>
#include <string_view>

#include <nv/host/api.h>
#include <nv/host/utf8.h>
#include <nv/host/xxh64.hpp>

#include "nv_shader_policy.generated.h"
#include "nv_shader_tables.generated.h"

namespace nv::shader_cxx {

/// `<ShaderSource as FlatResource>::KIND`.
inline constexpr host::Key64 kSourceKind = host::Key64::of("nv.res.shader_source");
static_assert(kSourceKind.value == NV_TABLE_SHADER_SOURCE_RESOURCE_KIND);

/// Maximum UTF-8 byte length permitted per text shading language target.
inline constexpr size_t kMaxShaderSourceBytes = NV_MAX_SHADER_SOURCE_BYTES;
/// Maximum binary byte length permitted for an aligned SPIR-V payload.
inline constexpr size_t kMaxShaderSpirvBytes = NV_MAX_SHADER_SPIRV_BYTES;
/// Maximum number of 32-bit words permitted for an aligned SPIR-V payload.
inline constexpr size_t kMaxShaderSpirvWords = kMaxShaderSpirvBytes / 4u;
/// Little-endian SPIR-V binary magic word (`0x07230203`).
inline constexpr uint32_t kShaderSpirvMagic = NV_SHADER_SPIRV_MAGIC;
/// Minimum SPIR-V module header length in 32-bit words.
inline constexpr size_t kShaderSpirvMinWords = NV_SHADER_SPIRV_MIN_WORDS;
/// Fixed header words (hash lo/hi, language mask, SPIR-V word count) before the SPIR-V words.
inline constexpr size_t kSourceHeaderWords = NV_SHADER_SOURCE_HEADER_WORDS;
/// Byte offset of the first SPIR-V word (just past the fixed header).
inline constexpr size_t kSourceHeaderBytes = kSourceHeaderWords * 4u;
/// Text shading-language slots (SkSL, GLSL ES 3.00, WGSL, MSL, HLSL) in the string pack.
inline constexpr size_t kTextTargets = NV_SHADER_SOURCE_TEXT_TARGETS;

inline constexpr uint32_t kLangBitSksl = 1u << 0u;
inline constexpr uint32_t kLangBitGlslEs300 = 1u << 1u;
inline constexpr uint32_t kLangBitWgsl = 1u << 2u;
inline constexpr uint32_t kLangBitMsl = 1u << 3u;
inline constexpr uint32_t kLangBitHlsl = 1u << 4u;
inline constexpr uint32_t kLangBitSpirv = 1u << 5u;
inline constexpr uint32_t kAllLangMask =
    kLangBitSksl | kLangBitGlslEs300 | kLangBitWgsl | kLangBitMsl | kLangBitHlsl | kLangBitSpirv;

/// Target shading language matching `nativeview_shader::ShaderLanguage`.
enum class ShaderLanguage : uint8_t {
  Sksl = 1u,
  GlslEs300 = 2u,
  Wgsl = 3u,
  Msl = 4u,
  Hlsl = 5u,
  Spirv = 6u,
};

namespace source_detail {

[[nodiscard]] constexpr bool is_disallowed_control_byte(uint8_t b) noexcept {
  return b == 0u || (b < 0x20u && b != '\n' && b != '\r' && b != '\t') || b == 0x7Fu;
}

[[nodiscard]] constexpr bool is_ascii_ws(uint8_t b) noexcept {
  return b == ' ' || b == '\t' || b == '\r' || b == '\n';
}

[[nodiscard]] constexpr bool is_ident_byte(uint8_t b) noexcept {
  return (b >= 'A' && b <= 'Z') || (b >= 'a' && b <= 'z') || (b >= '0' && b <= '9') || b == '_';
}

[[nodiscard]] constexpr bool matches_ident_token(std::string_view src, size_t i, std::string_view token) noexcept {
  if (src.size() - i < token.size()) return false;
  if (src.substr(i, token.size()) != token) return false;
  const bool before_ok = (i == 0u) || !is_ident_byte(static_cast<uint8_t>(src[i - 1u]));
  const size_t after = i + token.size();
  const bool after_ok = (after == src.size()) || !is_ident_byte(static_cast<uint8_t>(src[after]));
  return before_ok && after_ok;
}

[[nodiscard]] constexpr bool matches_wgsl_fragment_attr(std::string_view src, size_t i) noexcept {
  if (i >= src.size() || src[i] != '@') return false;
  size_t j = i + 1u;
  while (j < src.size() && is_ascii_ws(static_cast<uint8_t>(src[j]))) ++j;
  constexpr std::string_view kFrag = "fragment";
  if (src.size() - j < kFrag.size() || src.substr(j, kFrag.size()) != kFrag) return false;
  const size_t after = j + kFrag.size();
  return after == src.size() || !is_ident_byte(static_cast<uint8_t>(src[after]));
}

[[nodiscard]] constexpr bool matches_msl_stitchable_attr(std::string_view src, size_t i) noexcept {
  if (src.size() - i < 2u || src[i] != '[' || src[i + 1u] != '[') return false;
  size_t j = i + 2u;
  while (j < src.size() && is_ascii_ws(static_cast<uint8_t>(src[j]))) ++j;
  constexpr std::string_view kStitch = "stitchable";
  if (src.size() - j < kStitch.size() || src.substr(j, kStitch.size()) != kStitch) return false;
  j += kStitch.size();
  while (j < src.size() && is_ascii_ws(static_cast<uint8_t>(src[j]))) ++j;
  return src.size() - j >= 2u && src[j] == ']' && src[j + 1u] == ']';
}

[[nodiscard]] constexpr uint32_t lang_bit(ShaderLanguage lang) noexcept {
  switch (lang) {
    case ShaderLanguage::Sksl: return kLangBitSksl;
    case ShaderLanguage::GlslEs300: return kLangBitGlslEs300;
    case ShaderLanguage::Wgsl: return kLangBitWgsl;
    case ShaderLanguage::Msl: return kLangBitMsl;
    case ShaderLanguage::Hlsl: return kLangBitHlsl;
    case ShaderLanguage::Spirv: return kLangBitSpirv;
  }
  return 0u;
}

}  // namespace source_detail

/// Validates a SPIR-V binary word stream matching `nativeview_shader::validate_spirv_words`.
[[nodiscard]] inline bool validate_spirv_words(std::span<const uint32_t> words) noexcept {
  if (words.size() < kShaderSpirvMinWords || words.size() > kMaxShaderSpirvWords) return false;
  return words[0] == kShaderSpirvMagic && words[3] != 0u && words[4] == 0u;
}

/// Validates a 4-byte-aligned little-endian SPIR-V byte slice matching `nativeview_shader::validate_spirv_bytes`.
[[nodiscard]] inline bool validate_spirv_bytes(std::span<const uint8_t> bytes) noexcept {
  if ((bytes.size() & 3u) != 0u) return false;
  const size_t wc = bytes.size() / 4u;
  if (wc < kShaderSpirvMinWords || wc > kMaxShaderSpirvWords) return false;
  const uint32_t magic = nv_load_u32_le(bytes.data() + 0u);
  const uint32_t bound = nv_load_u32_le(bytes.data() + 12u);
  const uint32_t schema = nv_load_u32_le(bytes.data() + 16u);
  return magic == kShaderSpirvMagic && bound != 0u && schema == 0u;
}

/// Single-pass zero-allocation validator matching `nativeview_shader::validate_shader_text`.
[[nodiscard]] inline bool validate_shader_text(ShaderLanguage lang, std::string_view src) noexcept {
  if (lang == ShaderLanguage::Spirv) return false;
  if (src.empty() || src.size() > kMaxShaderSourceBytes) return false;
  bool any_non_ws = false;
  for (const char ch : src) {
    if (!source_detail::is_ascii_ws(static_cast<uint8_t>(ch))) {
      any_non_ws = true;
      break;
    }
  }
  if (!any_non_ws) return false;

  size_t i = 0u;
  int32_t paren_depth = 0;
  int32_t brace_depth = 0;
  bool in_line_comment = false;
  size_t block_depth = 0u;
  bool has_entry = false;

  while (i < src.size()) {
    const auto b = static_cast<uint8_t>(src[i]);
    if (source_detail::is_disallowed_control_byte(b)) return false;

    if (in_line_comment) {
      if (b == '\n') in_line_comment = false;
      ++i;
      continue;
    }

    if (block_depth > 0u) {
      if (lang == ShaderLanguage::Wgsl && b == '/' && i + 1u < src.size() && src[i + 1u] == '*') {
        ++block_depth;
        i += 2u;
        continue;
      }
      if (b == '*' && i + 1u < src.size() && src[i + 1u] == '/') {
        --block_depth;
        i += 2u;
        continue;
      }
      ++i;
      continue;
    }

    if (b == '/' && i + 1u < src.size() && src[i + 1u] == '/') {
      in_line_comment = true;
      i += 2u;
      continue;
    }
    if (b == '/' && i + 1u < src.size() && src[i + 1u] == '*') {
      block_depth = 1u;
      i += 2u;
      continue;
    }

    if (b == '(') {
      ++paren_depth;
    } else if (b == ')') {
      if (--paren_depth < 0) return false;
    } else if (b == '{') {
      ++brace_depth;
    } else if (b == '}') {
      if (--brace_depth < 0) return false;
    }

    if (!has_entry) {
      switch (lang) {
        case ShaderLanguage::Sksl:
        case ShaderLanguage::GlslEs300:
          has_entry = (b == 'm') && source_detail::matches_ident_token(src, i, "main");
          break;
        case ShaderLanguage::Wgsl:
          has_entry = (b == '@') && source_detail::matches_wgsl_fragment_attr(src, i);
          break;
        case ShaderLanguage::Msl:
          has_entry = ((b == '[') && source_detail::matches_msl_stitchable_attr(src, i)) ||
                      ((b == 'f') && source_detail::matches_ident_token(src, i, "fragment"));
          break;
        case ShaderLanguage::Hlsl:
          has_entry = ((b == 'm') && source_detail::matches_ident_token(src, i, "main")) ||
                      ((b == 'f') && source_detail::matches_ident_token(src, i, "fs_main"));
          break;
        case ShaderLanguage::Spirv:
          return false;
      }
    }
    ++i;
  }

  return block_depth == 0u && paren_depth == 0 && brace_depth == 0 && has_entry;
}

/// Zero-copy borrowed view over an ingress-validated `nv.res.shader_source` flat resource.
class ShaderSourceView {
 public:
  /// Validates and wraps raw `nv.res.shader_source` little-endian flat-word bytes with zero allocations.
  [[nodiscard]] static std::optional<ShaderSourceView> decode(std::span<const uint8_t> bytes) noexcept {
    if ((bytes.size() & 3u) != 0u || bytes.size() < (kSourceHeaderWords + kTextTargets) * 4u) return std::nullopt;
    const size_t word_count = bytes.size() / 4u;
    const auto read_u32 = [&](size_t w) noexcept { return nv_load_u32_le(bytes.data() + w * 4u); };

    const uint32_t mask = read_u32(2u);
    if (mask == 0u || (mask & ~kAllLangMask) != 0u) return std::nullopt;

    const size_t spirv_wc = static_cast<size_t>(read_u32(3u));
    if ((mask & kLangBitSpirv) != 0u) {
      if (spirv_wc < kShaderSpirvMinWords || spirv_wc > kMaxShaderSpirvWords) return std::nullopt;
    } else if (spirv_wc != 0u) {
      return std::nullopt;
    }

    const size_t pack_word_off = kSourceHeaderWords + spirv_wc;
    if (word_count < pack_word_off + kTextTargets) return std::nullopt;

    if (spirv_wc > 0u) {
      if (!validate_spirv_bytes(bytes.subspan(kSourceHeaderBytes, spirv_wc * 4u))) return std::nullopt;
    }

    std::array<size_t, kTextTargets> lens{};
    size_t total_bytes = 0u;
    for (size_t i = 0u; i < kTextTargets; ++i) {
      const size_t len = read_u32(pack_word_off + i);
      if (len > kMaxShaderSourceBytes) return std::nullopt;
      lens[i] = len;
      total_bytes += len;
    }

    const size_t payload_words = (total_bytes + 3u) / 4u;
    if (word_count != pack_word_off + kTextTargets + payload_words) return std::nullopt;

    const size_t rem = total_bytes & 3u;
    if (rem != 0u) {
      const uint32_t pad_mask = ~((uint32_t{1} << (rem * 8u)) - 1u);
      if ((read_u32(pack_word_off + kTextTargets + payload_words - 1u) & pad_mask) != 0u) return std::nullopt;
    }

    constexpr std::array<uint32_t, kTextTargets> kBits = {
        kLangBitSksl, kLangBitGlslEs300, kLangBitWgsl, kLangBitMsl, kLangBitHlsl};
    constexpr std::array<ShaderLanguage, kTextTargets> kLangs = {
        ShaderLanguage::Sksl, ShaderLanguage::GlslEs300, ShaderLanguage::Wgsl,
        ShaderLanguage::Msl, ShaderLanguage::Hlsl};

    std::array<std::string_view, kTextTargets> slices{};
    size_t off = (pack_word_off + kTextTargets) * 4u;
    for (size_t i = 0u; i < kTextTargets; ++i) {
      const uint8_t* ptr = bytes.data() + off;
      const size_t len = lens[i];
      if (len > 0u && nv_utf8_valid(ptr, len) == 0) return std::nullopt;
      const std::string_view sv(reinterpret_cast<const char*>(ptr), len);
      if ((mask & kBits[i]) != 0u) {
        if (!validate_shader_text(kLangs[i], sv)) return std::nullopt;
        slices[i] = sv;
      } else if (len != 0u) {
        return std::nullopt;
      }
      off += len;
    }

    const uint64_t stored_hash = host::Key64::from_halves(read_u32(0u), read_u32(1u)).value;
    const uint64_t computed_hash = host::xxh64(bytes.subspan(8u), kSourceKind.value);
    if (stored_hash != computed_hash) return std::nullopt;

    return ShaderSourceView(bytes, stored_hash, mask, spirv_wc, slices);
  }

  /// Validates and wraps a 4-byte-aligned `nv.res.shader_source` word slice with zero allocations.
  [[nodiscard]] static std::optional<ShaderSourceView> decode(std::span<const uint32_t> words) noexcept {
    static_assert(std::endian::native == std::endian::little, "nv::shader_cxx requires little-endian host");
    if (words.size() > (std::numeric_limits<size_t>::max() / 4u)) return std::nullopt;
    auto view = decode(std::span<const uint8_t>(reinterpret_cast<const uint8_t*>(words.data()), words.size() * 4u));
    if (view.has_value() && (view->mask_ & kLangBitSpirv) != 0u && view->spirv_word_count_ > 0u) {
      view->spirv_words_direct_ = words.subspan(kSourceHeaderWords, view->spirv_word_count_);
    }
    return view;
  }

  /// Alias for `decode(std::span<const uint8_t>)`.
  [[nodiscard]] static std::optional<ShaderSourceView> try_decode(std::span<const uint8_t> bytes) noexcept {
    return decode(bytes);
  }

  /// Alias for `decode(std::span<const uint32_t>)`.
  [[nodiscard]] static std::optional<ShaderSourceView> try_decode(std::span<const uint32_t> words) noexcept {
    return decode(words);
  }

  [[nodiscard]] uint64_t content_hash() const noexcept { return content_hash_; }
  [[nodiscard]] uint32_t mask() const noexcept { return mask_; }
  [[nodiscard]] std::span<const uint8_t> bytes() const noexcept { return bytes_; }
  [[nodiscard]] size_t spirv_word_count() const noexcept { return spirv_word_count_; }

  [[nodiscard]] bool has(ShaderLanguage lang) const noexcept {
    return (mask_ & source_detail::lang_bit(lang)) != 0u;
  }

  [[nodiscard]] std::optional<std::string_view> sksl() const noexcept {
    return (mask_ & kLangBitSksl) != 0u ? std::optional<std::string_view>(slices_[0]) : std::nullopt;
  }
  [[nodiscard]] std::optional<std::string_view> glsl_es300() const noexcept {
    return (mask_ & kLangBitGlslEs300) != 0u ? std::optional<std::string_view>(slices_[1]) : std::nullopt;
  }
  [[nodiscard]] std::optional<std::string_view> wgsl() const noexcept {
    return (mask_ & kLangBitWgsl) != 0u ? std::optional<std::string_view>(slices_[2]) : std::nullopt;
  }
  [[nodiscard]] std::optional<std::string_view> msl() const noexcept {
    return (mask_ & kLangBitMsl) != 0u ? std::optional<std::string_view>(slices_[3]) : std::nullopt;
  }
  [[nodiscard]] std::optional<std::string_view> hlsl() const noexcept {
    return (mask_ & kLangBitHlsl) != 0u ? std::optional<std::string_view>(slices_[4]) : std::nullopt;
  }

  /// Zero-copy byte span over the attached SPIR-V binary payload (empty if not attached).
  [[nodiscard]] std::span<const uint8_t> spirv_bytes() const noexcept {
    if ((mask_ & kLangBitSpirv) == 0u || spirv_word_count_ == 0u) return {};
    return bytes_.subspan(kSourceHeaderBytes, spirv_word_count_ * 4u);
  }

  /// Zero-copy `uint32_t` span over the attached SPIR-V payload when decoded from an aligned
  /// `std::span<const uint32_t>`. Returns `std::nullopt` when SPIR-V is absent OR when decoded
  /// from raw `uint8_t` bytes (avoiding strict-aliasing UB; use `spirv_word()` / `copy_spirv_words()`
  /// / `spirv_bytes()` on byte-backed views).
  [[nodiscard]] std::optional<std::span<const uint32_t>> spirv_words() const noexcept {
    if (spirv_words_direct_.empty()) return std::nullopt;
    return spirv_words_direct_;
  }

  /// Endian-, alignment-, and strict-aliasing-safe single SPIR-V word read (`index < spirv_word_count()`).
  [[nodiscard]] std::optional<uint32_t> spirv_word(size_t index) const noexcept {
    if ((mask_ & kLangBitSpirv) == 0u || index >= spirv_word_count_) return std::nullopt;
    return nv_load_u32_le(bytes_.data() + kSourceHeaderBytes + index * 4u);
  }

  /// Copies all attached SPIR-V words into `out` via `nv_load_u32_le` (safe for any alignment).
  /// Returns the number of words copied (0 if SPIR-V is absent or `out.size() < spirv_word_count()`).
  [[nodiscard]] size_t copy_spirv_words(std::span<uint32_t> out) const noexcept {
    if ((mask_ & kLangBitSpirv) == 0u || spirv_word_count_ == 0u || out.size() < spirv_word_count_) {
      return 0u;
    }
    const uint8_t* base = bytes_.data() + kSourceHeaderBytes;
    for (size_t i = 0u; i < spirv_word_count_; ++i) {
      out[i] = nv_load_u32_le(base + i * 4u);
    }
    return spirv_word_count_;
  }

  [[nodiscard]] std::optional<std::string_view> for_language(ShaderLanguage lang) const noexcept {
    switch (lang) {
      case ShaderLanguage::Sksl: return sksl();
      case ShaderLanguage::GlslEs300: return glsl_es300();
      case ShaderLanguage::Wgsl: return wgsl();
      case ShaderLanguage::Msl: return msl();
      case ShaderLanguage::Hlsl: return hlsl();
      case ShaderLanguage::Spirv: return std::nullopt;
    }
    return std::nullopt;
  }

 private:
  ShaderSourceView(std::span<const uint8_t> bytes, uint64_t content_hash, uint32_t mask,
                   size_t spirv_word_count, std::array<std::string_view, kTextTargets> slices) noexcept
      : bytes_(bytes),
        content_hash_(content_hash),
        mask_(mask),
        spirv_word_count_(spirv_word_count),
        slices_(slices) {}

  std::span<const uint8_t> bytes_{};
  std::span<const uint32_t> spirv_words_direct_{};
  uint64_t content_hash_ = 0u;
  uint32_t mask_ = 0u;
  size_t spirv_word_count_ = 0u;
  std::array<std::string_view, kTextTargets> slices_{};
};

}  // namespace nv::shader_cxx
