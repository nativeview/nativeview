// Single-source C++20 Video media URI, volume, playback-rate, and timestamp clamping helpers
// matching `packages/modules/video/src/policy.rs` (`MediaUriSchemePolicy::Native`).
#pragma once

#include <nv/video/nv_video_policy.generated.h>

#include <algorithm>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <limits>
#include <optional>
#include <string_view>

namespace nv::video_cxx {

inline constexpr size_t kMaxUriBytes = static_cast<size_t>(NV_VIDEO_MAX_URI_BYTES);
inline constexpr float kMinPlaybackRate =
    static_cast<float>(NV_VIDEO_MIN_PLAYBACK_RATE_TEN_THOUSANDTHS) / 10000.0f;
inline constexpr float kMaxPlaybackRate =
    static_cast<float>(NV_VIDEO_MAX_PLAYBACK_RATE_TEN_THOUSANDTHS) / 10000.0f;

[[nodiscard]] constexpr unsigned char ascii_lower(unsigned char c) noexcept {
  return (c >= 'A' && c <= 'Z') ? static_cast<unsigned char>(c + ('a' - 'A')) : c;
}

[[nodiscard]] inline bool has_prefix_with_tail(std::string_view s,
                                               std::string_view lower_prefix) noexcept {
  if (s.size() <= lower_prefix.size()) return false;
  for (size_t i = 0u; i < lower_prefix.size(); ++i) {
    if (ascii_lower(static_cast<unsigned char>(s[i])) !=
        static_cast<unsigned char>(lower_prefix[i])) {
      return false;
    }
  }
  return true;
}

[[nodiscard]] inline bool has_valid_authority(std::string_view rest) noexcept {
  if (rest.empty()) return false;
  const char first = rest[0];
  return first != '/' && first != '?' && first != '#';
}

/// Validates a media URI against NV's native scheme policy (`https://`, `http://`, `file://`),
/// returning the trimmed slice on success.
///
/// Mirrors `nativeview_video::policy::validate_media_uri(..., MediaUriSchemePolicy::Native)`:
/// - Rejects empty strings and inputs exceeding `NV_VIDEO_MAX_URI_BYTES` before trimming spaces.
/// - Strips leading ASCII spaces (`0x20`) only; rejects empty remainder, ASCII `<= 0x20`
///   (including internal/trailing spaces and control chars), and `0x7F`.
/// - Allows case-insensitive `https://<authority>`, `http://<authority>`, and `file://<path>`.
/// - Rejects `blob:`, `javascript:`, `data:`, `about:`, protocol-relative `//`, and all others.
[[nodiscard]] inline std::optional<std::string_view> validate_media_uri(
    std::string_view uri) noexcept {
  if (uri.empty() || uri.size() > kMaxUriBytes) return std::nullopt;
  size_t off = 0u;
  while (off < uri.size() && uri[off] == ' ') ++off;
  const std::string_view trimmed = uri.substr(off);
  if (trimmed.empty()) return std::nullopt;
  for (const char ch : trimmed) {
    const auto b = static_cast<unsigned char>(ch);
    if (b <= 0x20u || b == 0x7Fu) return std::nullopt;
  }
  if (has_prefix_with_tail(trimmed, "https://")) {
    return has_valid_authority(trimmed.substr(8u)) ? std::optional<std::string_view>(trimmed)
                                                   : std::nullopt;
  }
  if (has_prefix_with_tail(trimmed, "http://")) {
    return has_valid_authority(trimmed.substr(7u)) ? std::optional<std::string_view>(trimmed)
                                                   : std::nullopt;
  }
  if (has_prefix_with_tail(trimmed, "file://")) {
    return trimmed;
  }
  return std::nullopt;
}

[[nodiscard]] inline bool is_safe_media_uri(std::string_view uri) noexcept {
  return validate_media_uri(uri).has_value();
}

/// Validates and clamps linear output volume (`0.0..=1.0`), rejecting NaN/Inf.
[[nodiscard]] inline std::optional<float> validate_volume(float volume) noexcept {
  if (!std::isfinite(volume)) return std::nullopt;
  return std::clamp(volume, 0.0f, 1.0f);
}

/// Validates and clamps playback speed (`> 0.0`, finite) to `[kMinPlaybackRate, kMaxPlaybackRate]`.
[[nodiscard]] inline std::optional<float> validate_playback_rate(float rate) noexcept {
  if (!std::isfinite(rate) || rate <= 0.0f) return std::nullopt;
  return std::clamp(rate, kMinPlaybackRate, kMaxPlaybackRate);
}

/// Converts floating-point seconds to clamped milliseconds (NaN/negative -> `0`, overflow -> `UINT64_MAX`).
[[nodiscard]] inline uint64_t seconds_to_clamped_ms(double sec) noexcept {
  if (!std::isfinite(sec) || sec <= 0.0) return 0u;
  const double ms = sec * 1000.0;
  constexpr double kMaxUint64AsDouble = 18446744073709549568.0;
  if (!std::isfinite(ms) || ms >= kMaxUint64AsDouble) return std::numeric_limits<uint64_t>::max();
  return static_cast<uint64_t>(ms);
}

/// Converts signed nanoseconds (e.g. GStreamer `gint64` / `GstClockTime`) to clamped milliseconds.
[[nodiscard]] constexpr uint64_t ns_to_clamped_ms(int64_t ns) noexcept {
  if (ns <= 0) return 0u;
  return static_cast<uint64_t>(ns) / 1000000ULL;
}

/// Converts signed 100-nanosecond ticks (Windows Media Foundation `MFP_POSITIONTYPE_100NS`) to ms.
[[nodiscard]] constexpr uint64_t hns_to_clamped_ms(int64_t hns) noexcept {
  if (hns <= 0) return 0u;
  return static_cast<uint64_t>(hns) / 10000ULL;
}

/// Converts milliseconds to signed 100-nanosecond ticks, clamping to `INT64_MAX` without overflow.
[[nodiscard]] constexpr int64_t ms_to_clamped_hns(uint64_t ms) noexcept {
  constexpr uint64_t kMaxMs = static_cast<uint64_t>(std::numeric_limits<int64_t>::max()) / 10000ULL;
  if (ms >= kMaxMs) return std::numeric_limits<int64_t>::max();
  return static_cast<int64_t>(ms * 10000ULL);
}

/// Converts milliseconds to signed nanoseconds, clamping to `INT64_MAX` without overflow.
[[nodiscard]] constexpr int64_t ms_to_clamped_ns(uint64_t ms) noexcept {
  constexpr uint64_t kMaxMs =
      static_cast<uint64_t>(std::numeric_limits<int64_t>::max()) / 1000000ULL;
  if (ms >= kMaxMs) return std::numeric_limits<int64_t>::max();
  return static_cast<int64_t>(ms * 1000000ULL);
}

}  // namespace nv::video_cxx
