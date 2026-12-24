// NV host runtime: zero-copy decoder and canonical encoder for flat UTF-8 text resources
// (`nv.res.text`, `nativeview_store::TextRes`), word-identical to Rust:
//
//   [byte_len: u32, zero_padded_utf8_words...]
//   little-endian u32 words; `byte_len <= NV_RES_TEXT_MAX_BYTES`; exact word count
//   `1 + ceil(byte_len / 4)`; trailing padding bytes must be `0`; payload bytes must be valid UTF-8.
#pragma once

#include <cstdint>
#include <optional>
#include <span>
#include <string_view>
#include <vector>

#include "../generated/nv_runtime_abi.generated.h"
#include "../generated/nv_tables.generated.h"
#include "le_bytes.hpp"
#include "utf8.h"
#include "xxh64.hpp"

namespace nv::host {

inline constexpr Key64 kTextResKind = Key64::of("nv.res.text");
static_assert(kTextResKind.value == NV_TABLE_TYPOGRAPHY_FONT_FAMILY_RESOURCE_KIND,
              "kTextResKind must match generated NV_TABLE_TYPOGRAPHY_FONT_FAMILY_RESOURCE_KIND");
static_assert(kTextResKind.value == NV_TABLE_TYPOGRAPHY_LIST_MARKER_RESOURCE_KIND,
              "kTextResKind must match generated nv.res.text resource kind");

/// Validates and decodes an `nv.res.text` payload into a zero-copy `std::string_view` borrowing
/// `bytes`, matching `nativeview_store::TextRes::validate` bit-for-bit.
[[nodiscard]] inline std::optional<std::string_view> decode_text_res(std::span<const uint8_t> bytes) noexcept {
  if ((bytes.size() & 3u) != 0u || bytes.size() < 4u) return std::nullopt;
  const uint32_t byte_len = nv_load_u32_le(bytes.data());
  if (byte_len > NV_RES_TEXT_MAX_BYTES) return std::nullopt;
  const size_t padded = (static_cast<size_t>(byte_len) + 3u) & ~size_t{3u};
  if (bytes.size() != 4u + padded) return std::nullopt;
  for (size_t i = 4u + static_cast<size_t>(byte_len); i < bytes.size(); ++i) {
    if (bytes[i] != 0u) return std::nullopt;
  }
  if (byte_len == 0u) return std::string_view{};
  const uint8_t* ptr = bytes.data() + 4u;
  if (nv_utf8_valid(ptr, byte_len) == 0) return std::nullopt;
  return std::string_view(reinterpret_cast<const char*>(ptr), byte_len);
}

/// Encodes `text` into a canonical `nv.res.text` payload (`[byte_len: u32, zero_padded_utf8...]`).
/// Returns `std::nullopt` if `text` exceeds `NV_RES_TEXT_MAX_BYTES` or is not valid UTF-8.
[[nodiscard]] inline std::optional<std::vector<uint8_t>> encode_text_res(std::string_view text) {
  if (text.size() > NV_RES_TEXT_MAX_BYTES) return std::nullopt;
  if (!text.empty() && nv_utf8_valid(reinterpret_cast<const uint8_t*>(text.data()), text.size()) == 0) {
    return std::nullopt;
  }
  const size_t padded = (text.size() + 3u) & ~size_t{3u};
  std::vector<uint8_t> out;
  out.reserve(4u + padded);
  append_u32_le(out, static_cast<uint32_t>(text.size()));
  out.insert(out.end(), reinterpret_cast<const uint8_t*>(text.data()),
             reinterpret_cast<const uint8_t*>(text.data()) + text.size());
  out.resize(4u + padded, 0u);
  return out;
}

}  // namespace nv::host
