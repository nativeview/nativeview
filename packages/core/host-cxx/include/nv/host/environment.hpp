// Encoding of the `NV_EVENT_WINDOW_HOST_ENVIRONMENT` push every host sends on `NV_SERVICE_WINDOW`:
// which toolkit it renders with (`NV_HOST_TOOLKIT_*`) and which node tables it realizes (the
// `table_key()` of every registered plugin). Controls with an OS-native leaf choose it only when
// the host declares that leaf's table; the runtime replays the latest report to every app it
// attaches, so hosts send it after registering plugins and again whenever the set changes.
#pragma once

#include <nv/generated/nv_abi.generated.h>
#include <nv/generated/nv_display_corners_policy.generated.h>

#include <algorithm>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <cstring>
#include <span>
#include <type_traits>
#include <vector>

namespace nv::host {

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

/// Clamps non-finite, negative, or `-0.0f` display corner radii to `+0.0f`.
[[nodiscard]] inline float sanitize_corner_radius(float r) noexcept {
  return (std::isfinite(r) && r > 0.0f) ? r : 0.0f;
}

/// Returns `corners` with all four radii sanitized and `continuous` normalized to `0` or `1`.
[[nodiscard]] inline NvDisplayCornerRadii sanitize_display_corners(NvDisplayCornerRadii corners) noexcept {
  return NvDisplayCornerRadii{
      sanitize_corner_radius(corners.top_left),
      sanitize_corner_radius(corners.top_right),
      sanitize_corner_radius(corners.bottom_right),
      sanitize_corner_radius(corners.bottom_left),
      corners.continuous != 0u ? 1u : 0u,
  };
}

/// Encodes sanitized `corners` into the canonical 20-byte little-endian
/// `NV_EVENT_WINDOW_DISPLAY_CORNERS` payload without heap allocation.
inline void encode_display_corners(NvDisplayCornerRadii corners,
                                   uint8_t (&out)[NV_WINDOW_DISPLAY_CORNERS_BYTES]) noexcept {
  const NvDisplayCornerRadii clean = sanitize_display_corners(corners);
  auto put32 = [&out](size_t at, uint32_t v) noexcept {
    for (size_t i = 0; i < 4u; ++i) out[at + i] = static_cast<uint8_t>(v >> (8u * i));
  };
  auto putf = [&](size_t at, float f) noexcept {
    uint32_t bits = 0u;
    std::memcpy(&bits, &f, 4u);
    put32(at, bits);
  };
  putf(0u, clean.top_left);
  putf(4u, clean.top_right);
  putf(8u, clean.bottom_right);
  putf(12u, clean.bottom_left);
  put32(16u, clean.continuous);
}

/// Masks window/screen display corner radii onto a surface rect `(sx, sy, sw, sh)` inside
/// `(win_w, win_h)` (top-left logical points). Only corners flush with both adjacent window edges
/// (within `1.0f` pt tolerance) inherit their radius; non-finite/non-positive dimensions or
/// overflowing right/bottom sums yield 0.
[[nodiscard]] inline NvDisplayCornerRadii mask_display_corners_for_surface(
    NvDisplayCornerRadii win, float win_w, float win_h,
    float sx, float sy, float sw, float sh) noexcept {
  if (!std::isfinite(win_w) || !std::isfinite(win_h) || !std::isfinite(sx) || !std::isfinite(sy) ||
      !std::isfinite(sw) || !std::isfinite(sh) || win_w <= 0.0f || win_h <= 0.0f || sw <= 0.0f || sh <= 0.0f) {
    return NvDisplayCornerRadii{0.0f, 0.0f, 0.0f, 0.0f, 0u};
  }
  const float right = sx + sw;
  const float bottom = sy + sh;
  if (!std::isfinite(right) || !std::isfinite(bottom)) {
    return NvDisplayCornerRadii{0.0f, 0.0f, 0.0f, 0.0f, 0u};
  }
  constexpr float kTol = 1.0f;
  const bool flush_left = std::abs(sx) <= kTol;
  const bool flush_top = std::abs(sy) <= kTol;
  const bool flush_right = std::abs(right - win_w) <= kTol;
  const bool flush_bottom = std::abs(bottom - win_h) <= kTol;
  const float tl = (flush_left && flush_top) ? sanitize_corner_radius(win.top_left) : 0.0f;
  const float tr = (flush_right && flush_top) ? sanitize_corner_radius(win.top_right) : 0.0f;
  const float br = (flush_right && flush_bottom) ? sanitize_corner_radius(win.bottom_right) : 0.0f;
  const float bl = (flush_left && flush_bottom) ? sanitize_corner_radius(win.bottom_left) : 0.0f;
  const bool any = tl > 0.0f || tr > 0.0f || br > 0.0f || bl > 0.0f;
  return NvDisplayCornerRadii{tl, tr, br, bl, (any && win.continuous != 0u) ? 1u : 0u};
}

/// Pushes `NV_EVENT_WINDOW_DISPLAY_CORNERS` through `session` with zero heap allocations. When
/// `last_pushed` is non-null, skips unchanged payloads and updates `*last_pushed` on success.
template <class Session>
inline bool push_display_corners(const Session &session, NvDisplayCornerRadii corners,
                                 NvDisplayCornerRadii *last_pushed = nullptr) noexcept {
  const NvDisplayCornerRadii clean = sanitize_display_corners(corners);
  if (last_pushed != nullptr) {
    const NvDisplayCornerRadii prev = sanitize_display_corners(*last_pushed);
    if (std::memcmp(&prev, &clean, sizeof(NvDisplayCornerRadii)) == 0) return false;
  }
  uint8_t payload[NV_WINDOW_DISPLAY_CORNERS_BYTES];
  encode_display_corners(clean, payload);
  const auto res = session.push_host_event(
      NV_SERVICE_WINDOW, NV_EVENT_WINDOW_DISPLAY_CORNERS,
      std::span<const uint8_t>(payload, NV_WINDOW_DISPLAY_CORNERS_BYTES));
  bool ok = false;
  if constexpr (std::is_same_v<std::decay_t<decltype(res)>, bool>) {
    ok = res;
  } else {
    ok = static_cast<int>(res) == 0;
  }
  if (ok && last_pushed != nullptr) *last_pushed = clean;
  return ok;
}

/// Resolves the Windows 11 DWM window corner radius (DIPs) from `DWMWA_WINDOW_CORNER_PREFERENCE`
/// (`0 = DEFAULT`, `1 = DONOTROUND`, `2 = ROUND`, `3 = ROUNDSMALL`), window frame flags, and
/// maximized/fullscreen state using `NV_PLATFORM_WINDOW_CORNERS_X100`.
[[nodiscard]] inline float resolve_win32_corner_radius(
    uint32_t corner_pref, bool dwm_ok, bool has_caption_or_thickframe,
    bool is_maximized, bool is_fullscreen) noexcept {
  if (is_maximized || is_fullscreen || !dwm_ok) return 0.0f;
  const float round_r = static_cast<float>(NV_PLATFORM_WINDOW_CORNERS_X100[4]) / 100.0f;
  const float small_r = static_cast<float>(NV_PLATFORM_WINDOW_CORNERS_X100[5]) / 100.0f;
  if (corner_pref == 1u) return 0.0f;
  if (corner_pref == 3u) return small_r;
  if (corner_pref == 2u) return round_r;
  if (corner_pref == 0u) return has_caption_or_thickframe ? round_r : 0.0f;
  return 0.0f;
}

/// Resolves macOS window corner radii from window style, theme-frame layer radius, and OS major
/// version using `NV_PLATFORM_WINDOW_CORNERS_X100`.
[[nodiscard]] inline NvDisplayCornerRadii infer_macos_window_display_corners(
    bool is_fullscreen, bool is_borderless, bool is_titled,
    float layer_corner_radius, int os_major_version) noexcept {
  if (is_fullscreen) return NvDisplayCornerRadii{0.0f, 0.0f, 0.0f, 0.0f, 0u};
  float r = 0.0f;
  if (std::isfinite(layer_corner_radius) && layer_corner_radius > 0.0f) {
    r = layer_corner_radius;
  } else if (!is_borderless || is_titled) {
    if (os_major_version >= 26) {
      r = static_cast<float>(NV_PLATFORM_WINDOW_CORNERS_X100[2]) / 100.0f;
    } else if (os_major_version >= 11) {
      r = static_cast<float>(NV_PLATFORM_WINDOW_CORNERS_X100[3]) / 100.0f;
    }
  }
  return NvDisplayCornerRadii{r, r, r, r, r > 0.0f ? 1u : 0u};
}

/// Physical display corner radii for Apple Watch logical screen dimensions using
/// `NV_APPLE_WATCH_CORNER_TABLE`. Orientation-invariant; returns zeros for rectangular Series 1–3
/// watches or unrecognized/invalid dimensions.
[[nodiscard]] inline NvDisplayCornerRadii infer_apple_watch_display_corners(
    float width, float height) noexcept {
  if (!std::isfinite(width) || !std::isfinite(height) || width <= 0.0f || height <= 0.0f) {
    return NvDisplayCornerRadii{0.0f, 0.0f, 0.0f, 0.0f, 0u};
  }
  const float s = std::min(width, height);
  const float l = std::max(width, height);
  for (size_t i = 0u; i + 2u < NV_APPLE_WATCH_CORNER_TABLE_COUNT; i += 3u) {
    const float sw = static_cast<float>(NV_APPLE_WATCH_CORNER_TABLE[i]) / 10.0f;
    const float lh = static_cast<float>(NV_APPLE_WATCH_CORNER_TABLE[i + 1u]) / 10.0f;
    if (std::abs(s - sw) <= 1.0f && std::abs(l - lh) <= 1.0f) {
      const float r = static_cast<float>(NV_APPLE_WATCH_CORNER_TABLE[i + 2u]) / 100.0f;
      return NvDisplayCornerRadii{r, r, r, r, r > 0.0f ? 1u : 0u};
    }
  }
  return NvDisplayCornerRadii{0.0f, 0.0f, 0.0f, 0.0f, 0u};
}

/// Fallback iOS/iPadOS physical display corner table used when `NV_ALLOW_PRIVATE_APIS=0` or
/// `UIScreen._displayCornerRadius` is unavailable, backed by `DISPLAY_CORNERS_POLICY`.
/// Pass `max(sa.top, max(sa.left, sa.right))` as `notch_inset` so landscape iPhone 12/13 mini
/// (`375x812@3`) reports `44pt` consistently with portrait; preserves landscape orientation for
/// the asymmetric iPhone Duo cover display (`466x678`).
[[nodiscard]] inline NvDisplayCornerRadii infer_apple_display_corners(
    float width, float height, float scale, float notch_inset, bool is_pad,
    float safe_bottom = 0.0f) noexcept {
  if (!std::isfinite(width) || !std::isfinite(height) || width <= 0.0f || height <= 0.0f) {
    return NvDisplayCornerRadii{0.0f, 0.0f, 0.0f, 0.0f, 0u};
  }
  const float s = std::min(width, height);
  const float l = std::max(width, height);
  const auto match = [&](float sw, float lh) noexcept {
    return std::abs(s - sw) <= 1.0f && std::abs(l - lh) <= 1.0f;
  };
  if (is_pad) {
    const float top_hint = (std::isfinite(notch_inset) && notch_inset > 0.0f) ? notch_inset : 0.0f;
    const float bot_hint = (std::isfinite(safe_bottom) && safe_bottom > 0.0f) ? safe_bottom : 0.0f;
    const bool has_safe = top_hint > 0.0f || bot_hint > 0.0f;
    const bool classic_square = match(768.0f, 1024.0f) || match(810.0f, 1080.0f) || match(834.0f, 1112.0f) ||
                                (match(1024.0f, 1366.0f) && bot_hint < 15.0f && top_hint < 24.0f);
    const float min_short = static_cast<float>(NV_PLATFORM_WINDOW_CORNERS_X100[1]);
    const float r = (s >= min_short && !classic_square && has_safe)
                        ? static_cast<float>(NV_PLATFORM_WINDOW_CORNERS_X100[0]) / 100.0f
                        : 0.0f;
    return NvDisplayCornerRadii{r, r, r, r, r > 0.0f ? 1u : 0u};
  }
  if (match(static_cast<float>(NV_IPHONE_DUO_COVER_SPEC[0]),
            static_cast<float>(NV_IPHONE_DUO_COVER_SPEC[1]))) {
    const float hinge = static_cast<float>(NV_IPHONE_DUO_COVER_SPEC[2]) / 100.0f;
    const float outer = static_cast<float>(NV_IPHONE_DUO_COVER_SPEC[3]) / 100.0f;
    if (width > height) {
      return NvDisplayCornerRadii{outer, outer, hinge, hinge, 1u};
    }
    return NvDisplayCornerRadii{hinge, outer, outer, hinge, 1u};
  }
  if (match(static_cast<float>(NV_IPHONE_MINI_SPEC[0]),
            static_cast<float>(NV_IPHONE_MINI_SPEC[1])) &&
      std::isfinite(notch_inset) &&
      notch_inset > static_cast<float>(NV_IPHONE_MINI_SPEC[2])) {
    const float r = static_cast<float>(NV_IPHONE_MINI_SPEC[3]) / 100.0f;
    return NvDisplayCornerRadii{r, r, r, r, r > 0.0f ? 1u : 0u};
  }
  for (size_t i = 0u; i + 2u < NV_IPHONE_CORNER_TABLE_COUNT; i += 3u) {
    const float sw = static_cast<float>(NV_IPHONE_CORNER_TABLE[i]);
    const float lh = static_cast<float>(NV_IPHONE_CORNER_TABLE[i + 1u]);
    if (!match(sw, lh)) continue;
    uint16_t rx100 = NV_IPHONE_CORNER_TABLE[i + 2u];
    // 414x896@3x (XS Max / 11 Pro Max) uses the X/11 Pro corner radius (375x812 entry).
    if (NV_IPHONE_CORNER_TABLE[i] == 414u && NV_IPHONE_CORNER_TABLE[i + 1u] == 896u &&
        std::isfinite(scale) && scale >= 2.5f) {
      for (size_t j = 0u; j + 2u < NV_IPHONE_CORNER_TABLE_COUNT; j += 3u) {
        if (NV_IPHONE_CORNER_TABLE[j] == NV_IPHONE_MINI_SPEC[0] &&
            NV_IPHONE_CORNER_TABLE[j + 1u] == NV_IPHONE_MINI_SPEC[1]) {
          rx100 = NV_IPHONE_CORNER_TABLE[j + 2u];
          break;
        }
      }
    }
    const float r = static_cast<float>(rx100) / 100.0f;
    return NvDisplayCornerRadii{r, r, r, r, r > 0.0f ? 1u : 0u};
  }
  return NvDisplayCornerRadii{0.0f, 0.0f, 0.0f, 0.0f, 0u};
}

}  // namespace nv::host
