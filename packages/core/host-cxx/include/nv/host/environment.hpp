// Encoding of the `NV_EVENT_WINDOW_HOST_ENVIRONMENT` push every host sends on `NV_SERVICE_WINDOW`:
// which toolkit it renders with (`NV_HOST_TOOLKIT_*`) and which node tables it realizes (the
// `table_key()` of every registered plugin). Controls with an OS-native leaf choose it only when
// the host declares that leaf's table; the runtime replays the latest report to every app it
// attaches, so hosts send it after registering plugins and again whenever the set changes.
#pragma once

#include <nv/generated/nv_abi.generated.h>

#include <algorithm>
#include <bit>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <span>
#include <vector>

namespace nv::host {

namespace detail {
inline float sanitize_non_neg(float v) noexcept {
  return (std::isfinite(v) && v > 0.0f) ? v : 0.0f;
}
inline void put_u16_le(uint8_t *dst, uint16_t v) noexcept {
  dst[0] = static_cast<uint8_t>(v & 0xFFu);
  dst[1] = static_cast<uint8_t>((v >> 8u) & 0xFFu);
}
inline void put_f32_le(uint8_t *dst, float v) noexcept {
  const uint32_t bits = std::bit_cast<uint32_t>(sanitize_non_neg(v));
  dst[0] = static_cast<uint8_t>(bits & 0xFFu);
  dst[1] = static_cast<uint8_t>((bits >> 8u) & 0xFFu);
  dst[2] = static_cast<uint8_t>((bits >> 16u) & 0xFFu);
  dst[3] = static_cast<uint8_t>((bits >> 24u) & 0xFFu);
}
}  // namespace detail

/// Encodes a canonical `NV_EVENT_WINDOW_DISPLAY_CUTOUT` payload (`20 + count * 24` bytes) into
/// `out` with zero heap allocations. Returns the exact encoded byte length (`20..=116`).
inline size_t encode_display_cutout(
    float safe_top, float safe_right, float safe_bottom, float safe_left,
    uint8_t kind, uint16_t flags, std::span<const NvDisplayCutoutRect> rects,
    uint8_t out[NV_DISPLAY_CUTOUT_MAX_BYTES]) noexcept {
  size_t count = 0u;
  for (const auto &r : rects) {
    if (count >= NV_DISPLAY_CUTOUT_MAX_RECTS) break;
    const float w = detail::sanitize_non_neg(r.width);
    const float h = detail::sanitize_non_neg(r.height);
    if (w <= 0.0f || h <= 0.0f) continue;
    uint8_t *dst = out + NV_DISPLAY_CUTOUT_HEADER_BYTES + count * NV_DISPLAY_CUTOUT_RECT_BYTES;
    detail::put_f32_le(dst, r.x);
    detail::put_f32_le(dst + 4u, r.y);
    detail::put_f32_le(dst + 8u, w);
    detail::put_f32_le(dst + 12u, h);
    detail::put_f32_le(dst + 16u, r.corner_radius);
    dst[20] = r.kind;
    dst[21] = r.edge;
    dst[22] = 0u;
    dst[23] = 0u;
    ++count;
  }
  const uint8_t eff_kind = (kind == NV_DISPLAY_CUTOUT_KIND_NONE && count > 0u)
                               ? out[NV_DISPLAY_CUTOUT_HEADER_BYTES + 20u]
                               : kind;
  detail::put_f32_le(out, safe_top);
  detail::put_f32_le(out + 4u, safe_right);
  detail::put_f32_le(out + 8u, safe_bottom);
  detail::put_f32_le(out + 12u, safe_left);
  out[16] = eff_kind;
  out[17] = static_cast<uint8_t>(count);
  detail::put_u16_le(out + 18u, flags);
  return NV_DISPLAY_CUTOUT_HEADER_BYTES + count * NV_DISPLAY_CUTOUT_RECT_BYTES;
}

/// Pushes an `NV_EVENT_WINDOW_DISPLAY_CUTOUT` payload through any session exposing
/// `push_host_event(uint32_t service, uint32_t event, std::span<const uint8_t>)`.
template <class Session>
auto push_display_cutout(
    const Session &session,
    float safe_top, float safe_right, float safe_bottom, float safe_left,
    uint8_t kind, uint16_t flags, std::span<const NvDisplayCutoutRect> rects) {
  uint8_t buf[NV_DISPLAY_CUTOUT_MAX_BYTES];
  const size_t len = encode_display_cutout(
      safe_top, safe_right, safe_bottom, safe_left, kind, flags, rects, buf);
  return session.push_host_event(NV_SERVICE_WINDOW, NV_EVENT_WINDOW_DISPLAY_CUTOUT,
                                 std::span<const uint8_t>(buf, len));
}

/// Appends the little-endian `NV_EVENT_WINDOW_HOST_ENVIRONMENT` payload for `toolkit` and
/// `table_keys` to a cleared `out` (keys past `NV_HOST_ENVIRONMENT_MAX_TABLES` are dropped).
inline void encode_host_environment(uint32_t toolkit, std::span<const uint64_t> table_keys,
                                    std::vector<uint8_t> &out) {
  const size_t count = std::min<size_t>(table_keys.size(), NV_HOST_ENVIRONMENT_MAX_TABLES);
  out.assign(NV_HOST_ENVIRONMENT_HEADER_BYTES + count * 8u, 0u);
  auto put = [&out](size_t at, uint64_t value, size_t bytes) {
    for (size_t i = 0; i < bytes; ++i) out[at + i] = static_cast<uint8_t>(value >> (8u * i));
  };
  put(0u, toolkit, 4u);
  put(4u, count, 4u);
  for (size_t i = 0; i < count; ++i) put(NV_HOST_ENVIRONMENT_HEADER_BYTES + i * 8u, table_keys[i], 8u);
}

/// Pushes the host environment through any session exposing
/// `push_host_event(uint32_t service, uint32_t event, std::span<const uint8_t>)`.
template <class Session>
auto push_host_environment(const Session &session, uint32_t toolkit, std::span<const uint64_t> table_keys) {
  std::vector<uint8_t> payload;
  encode_host_environment(toolkit, table_keys, payload);
  return session.push_host_event(NV_SERVICE_WINDOW, NV_EVENT_WINDOW_HOST_ENVIRONMENT,
                                 std::span<const uint8_t>(payload));
}

}  // namespace nv::host
