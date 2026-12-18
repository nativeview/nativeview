// Little-endian `u32` word codec shared by module resources (`nv.res.select_options`,
// `nv.res.segmented_options`, `nv.res.context_menu_spec`, ...): alignment-free word loads and
// appends, and length-prefixed, zero-padded UTF-8 string blocks.
#pragma once

#include <nv/host/api.h>
#include <nv/host/utf8.h>

#include <cstddef>
#include <cstdint>
#include <optional>
#include <span>
#include <string_view>
#include <vector>

namespace nv::host::words {

/// The little-endian word at word index `word` of `bytes` (the caller bounds-checks).
[[nodiscard]] inline uint32_t load(std::span<const uint8_t> bytes, size_t word) noexcept {
  return nv_load_u32_le(bytes.data() + word * 4u);
}

/// Appends `v` as one little-endian word.
inline void append(std::vector<uint8_t>& out, uint32_t v) {
  uint8_t b[4];
  nv_store_u32_le(b, v);
  out.insert(out.end(), b, b + 4u);
}

/// Words a string block of `byte_len` bytes occupies after zero padding.
[[nodiscard]] constexpr size_t padded_len(size_t byte_len) noexcept { return (byte_len + 3u) / 4u; }

/// Strictly reads the string block at `word_pos` (length word, then UTF-8 bytes zero-padded to a
/// word boundary, at most `max_len` bytes) and advances `word_pos` past it; `nullopt` when it is
/// truncated, oversized, non-zero padded, or not UTF-8.
[[nodiscard]] inline std::optional<std::string_view> read_str_block(std::span<const uint8_t> bytes, size_t& word_pos,
                                                                    size_t total_words, size_t max_len) noexcept {
  if (word_pos >= total_words) return std::nullopt;
  const uint32_t len = load(bytes, word_pos);
  if (len > max_len) return std::nullopt;
  const size_t pwords = padded_len(len);
  if (pwords > total_words - word_pos - 1u) return std::nullopt;
  const uint8_t* ptr = bytes.data() + (word_pos + 1u) * 4u;
  for (size_t i = len; i < pwords * 4u; ++i) {
    if (ptr[i] != 0u) return std::nullopt;
  }
  if (len > 0u && nv_utf8_valid(ptr, len) == 0) return std::nullopt;
  word_pos += 1u + pwords;
  return std::string_view(reinterpret_cast<const char*>(ptr), len);
}

/// Reads a string block that `read_str_block` already validated, advancing `word_pos` past it.
[[nodiscard]] inline std::string_view read_validated_str_block(std::span<const uint8_t> bytes,
                                                               size_t& word_pos) noexcept {
  const uint32_t len = load(bytes, word_pos);
  const char* ptr = reinterpret_cast<const char*>(bytes.data() + (word_pos + 1u) * 4u);
  word_pos += 1u + padded_len(len);
  return len > 0u ? std::string_view(ptr, len) : std::string_view{};
}

/// Appends `s` as a string block; `false` (nothing appended) when it exceeds `max_len` bytes or is
/// not UTF-8.
inline bool append_str_block(std::vector<uint8_t>& out, std::string_view s, size_t max_len) {
  if (s.size() > max_len) return false;
  const auto* ptr = reinterpret_cast<const uint8_t*>(s.data());
  if (!s.empty() && nv_utf8_valid(ptr, static_cast<uint32_t>(s.size())) == 0) return false;
  append(out, static_cast<uint32_t>(s.size()));
  out.insert(out.end(), ptr, ptr + s.size());
  out.insert(out.end(), padded_len(s.size()) * 4u - s.size(), 0u);
  return true;
}

/// `words` as their little-endian bytes (`nullopt` when the byte length overflows `size_t`).
[[nodiscard]] inline std::optional<std::span<const uint8_t>> as_bytes(std::span<const uint32_t> words) noexcept {
  if (words.size() > SIZE_MAX / 4u) return std::nullopt;
  return std::span<const uint8_t>(reinterpret_cast<const uint8_t*>(words.data()), words.size() * 4u);
}

}  // namespace nv::host::words
