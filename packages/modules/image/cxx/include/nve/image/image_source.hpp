// Header-only C++20 wire codec for `nve.res.image_src` (`ImageSource`, `decode_image_src`,
// `encode_image_url`, `encode_image_bytes`, `image_cache_key`), word-identical to Rust
// `nve_image::ImageSrc`.
#pragma once

#include <cstdint>
#include <cstdio>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <vector>

#include <nve/host/api.h>
#include <nve/host/ascii.hpp>
#include <nve/host/utf8.h>
#include <nve/host/xxh64.hpp>

#include "nve/image/nve_image_tables.generated.h"

namespace nve::image {

inline constexpr nve::host::Key64 kImageSrcKind{NVE_TABLE_IMAGE_SRC_RESOURCE_KIND};
inline constexpr uint32_t kMaxImageUrlBytes = 256u * 1024u;
inline constexpr uint32_t kMaxImagePayloadBytes = 32u * 1024u * 1024u;

/// Decoded `ImageSrc`: `Kind::Url` (`url`) or `Kind::EncodedBytes` (`encoded`).
struct ImageSource {
  enum class Kind : uint8_t { Url = 0u, EncodedBytes = 1u };
  Kind kind = Kind::Url;
  std::string_view url;
  std::span<const uint8_t> encoded;

  [[nodiscard]] constexpr bool is_url() const noexcept { return kind == Kind::Url; }
  [[nodiscard]] constexpr bool is_encoded_bytes() const noexcept {
    return kind == Kind::EncodedBytes;
  }
  [[nodiscard]] static constexpr ImageSource from_url(std::string_view u) noexcept {
    return ImageSource{Kind::Url, u, {}};
  }
  [[nodiscard]] static constexpr ImageSource from_encoded(std::span<const uint8_t> bytes) noexcept {
    return ImageSource{Kind::EncodedBytes, {}, bytes};
  }
};

/// Stable decoded-image cache key shared by every host: the URL itself, or
/// `bytes:<xxh64 hex>:<len>` for inline bytes (never collides with `Url("")`).
[[nodiscard]] inline std::string image_cache_key(const ImageSource& src) {
  if (src.is_url()) return std::string(src.url);
  char key[48];
  std::snprintf(key, sizeof(key), "bytes:%016llx:%zu",
                static_cast<unsigned long long>(nve::host::xxh64(src.encoded)),
                src.encoded.size());
  return key;
}

/// Extracts the non-empty base64 payload from a `data:image/<subtype>[;params];base64,<payload>`
/// URI. Locates the first `,`, verifies the header starts with `data:image/` (with a non-empty
/// subtype) and ends with `;base64` (ASCII case-insensitive), and returns the payload slice.
[[nodiscard]] inline std::optional<std::string_view> extract_base64_data_uri(
    std::string_view uri) noexcept {
  constexpr std::string_view kPrefix = "data:image/";
  constexpr std::string_view kSuffix = ";base64";
  if (!nve::host::ascii_starts_with_ci(uri, kPrefix)) return std::nullopt;
  const size_t comma = uri.find(',');
  if (comma == std::string_view::npos || comma <= kPrefix.size() + kSuffix.size()) {
    return std::nullopt;
  }
  const std::string_view header = uri.substr(0u, comma);
  if (!nve::host::ascii_iequals(header.substr(header.size() - kSuffix.size()), kSuffix)) {
    return std::nullopt;
  }
  const std::string_view payload = uri.substr(comma + 1u);
  if (payload.empty()) return std::nullopt;
  return payload;
}

/// Decodes `FlatResource` `nve.res.image_src` (`u32 tag | u32 byte_len | payload zero-padded to 4 B`).
[[nodiscard]] inline std::optional<ImageSource> decode_image_src(
    std::span<const uint8_t> bytes) noexcept {
  if (bytes.size() < 8u || (bytes.size() & 3u) != 0u) return std::nullopt;
  const uint32_t tag = nve_load_u32_le(bytes.data());
  if (tag > 1u) return std::nullopt;
  const uint32_t len = nve_load_u32_le(bytes.data() + 4u);
  const uint32_t max_len = (tag == 0u) ? kMaxImageUrlBytes : kMaxImagePayloadBytes;
  if (len > max_len) return std::nullopt;
  const size_t padded = (static_cast<size_t>(len) + 3u) & ~size_t{3u};
  if (bytes.size() != 8u + padded) return std::nullopt;
  const std::span<const uint8_t> raw = bytes.subspan(8u, padded);
  for (const uint8_t pad : raw.subspan(len)) {
    if (pad != 0u) return std::nullopt;
  }
  const std::span<const uint8_t> body = raw.first(len);
  if (tag == 1u) return ImageSource::from_encoded(body);
  if (!body.empty() && nve_utf8_valid(body.data(), body.size()) == 0) return std::nullopt;
  return ImageSource::from_url(
      std::string_view(reinterpret_cast<const char*>(body.data()), body.size()));
}

namespace detail {
inline void put_u32(std::vector<uint8_t>& out, uint32_t v) {
  for (uint32_t s = 0; s < 32u; s += 8u) out.push_back(static_cast<uint8_t>(v >> s));
}
inline void pad4(std::vector<uint8_t>& out) {
  while ((out.size() & 3u) != 0u) out.push_back(0u);
}
}  // namespace detail

[[nodiscard]] inline std::vector<uint8_t> encode_image_url(std::string_view url) {
  if (url.size() > kMaxImageUrlBytes) return {};
  const size_t padded = (url.size() + 3u) & ~size_t{3u};
  std::vector<uint8_t> out;
  out.reserve(8u + padded);
  detail::put_u32(out, 0u);
  detail::put_u32(out, static_cast<uint32_t>(url.size()));
  out.insert(out.end(), url.begin(), url.end());
  detail::pad4(out);
  return out;
}

[[nodiscard]] inline std::vector<uint8_t> encode_image_bytes(std::span<const uint8_t> encoded) {
  if (encoded.size() > kMaxImagePayloadBytes) return {};
  const size_t padded = (encoded.size() + 3u) & ~size_t{3u};
  std::vector<uint8_t> out;
  out.reserve(8u + padded);
  detail::put_u32(out, 1u);
  detail::put_u32(out, static_cast<uint32_t>(encoded.size()));
  out.insert(out.end(), encoded.begin(), encoded.end());
  detail::pad4(out);
  return out;
}

}  // namespace nve::image
