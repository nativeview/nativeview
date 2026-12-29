// NV host runtime: shared keyboard-inset push/dedup state and focused-node scroll reveal math
// matching `nativeview_abi::keyboard::keyboard_reveal_limit` and `nativeview_abi::reveal::reveal_delta`.
#pragma once

#include <algorithm>
#include <atomic>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <cstring>
#include <limits>
#include <memory>
#include <span>
#include <type_traits>
#include <utility>
#include <vector>

#include "../generated/nv_abi.generated.h"
#include "../generated/nv_runtime_abi.generated.h"

namespace nv::host {

/// Exact port of `nativeview_abi::keyboard::keyboard_reveal_limit`: layout y a focused node's
/// bottom edge must stay above while a keyboard shows, or `NaN` when hidden or invalid.
[[nodiscard]] inline float keyboard_reveal_limit(float layout_height, float keyboard_height,
                                                 bool visible, bool os_adjusts_resize) noexcept {
  if (!visible || !std::isfinite(layout_height) || layout_height <= 0.0f) {
    return std::numeric_limits<float>::quiet_NaN();
  }
  const float covered =
      os_adjusts_resize ? 0.0f : ((std::isfinite(keyboard_height) && keyboard_height > 0.0f) ? keyboard_height : 0.0f);
  return std::max(0.0f, layout_height - covered - static_cast<float>(NV_KEYBOARD_REVEAL_MARGIN_PX));
}

/// Exact port of `nativeview_abi::reveal::reveal_delta`: minimal 1D scroll delta bringing
/// `[target_start, target_end]` into `[view_start, view_end]`. Returns `0.0f` when any input is
/// non-finite or the viewport is empty/inverted (`view_end <= view_start`).
[[nodiscard]] inline float reveal_delta(float target_start, float target_end, float view_start,
                                        float view_end) noexcept {
  if (!std::isfinite(target_start) || !std::isfinite(target_end) || !std::isfinite(view_start) ||
      !std::isfinite(view_end) || view_end <= view_start) {
    return 0.0f;
  }
  if (target_start < view_start) return target_start - view_start;
  if (target_end > view_end) return std::min(target_end - view_end, target_start - view_start);
  return 0.0f;
}

/// Target scroll offset when restoring a keyboard-revealed scroller: returns `saved` when the
/// scroller stayed within `tol` of `last_revealed`, otherwise keeps `current` (preserving manual
/// user scrolling), clamped to sanitized `[min_v, max_v]` without signed-overflow or `std::clamp`
/// UB or `NaN` propagation.
template <typename T>
[[nodiscard]] inline T keyboard_reveal_restore_target(T current, T saved, T last_revealed,
                                                      T min_v, T max_v, T tol) noexcept {
  if constexpr (std::is_floating_point_v<T>) {
    const T lo = std::isfinite(min_v) ? min_v : T{0};
    const T hi = (std::isfinite(max_v) && max_v >= lo) ? max_v : lo;
    const T clean_tol = (std::isfinite(tol) && tol >= T{0}) ? tol : T{0};
    const bool within_tol = std::isfinite(current) && std::isfinite(last_revealed) &&
                            std::fabs(current - last_revealed) <= clean_tol && std::isfinite(saved);
    const T chosen = within_tol ? saved : (std::isfinite(current) ? current : lo);
    return std::clamp(chosen, lo, hi);
  } else {
    static_assert(std::is_integral_v<T> && !std::is_same_v<T, bool>,
                  "keyboard_reveal_restore_target requires a floating-point or integral type");
    const T lo = min_v;
    const T hi = std::max(min_v, max_v);
    using U = std::make_unsigned_t<T>;
    const U diff = current >= last_revealed
                       ? static_cast<U>(static_cast<U>(current) - static_cast<U>(last_revealed))
                       : static_cast<U>(static_cast<U>(last_revealed) - static_cast<U>(current));
    const bool within_tol = tol >= T{0} && diff <= static_cast<U>(tol);
    return std::clamp(within_tol ? saved : current, lo, hi);
  }
}

/// Extracts every record in `saved` for which `is_active(rec)` is `false` into a returned vector
/// in reverse order before the caller dispatches scroll updates that could re-entrantly mutate
/// `saved`.
template <class Record, class IsActiveFn>
[[nodiscard]] inline std::vector<Record> extract_stale_keyboard_scrolls(
    std::vector<Record>& saved, IsActiveFn&& is_active) {
  std::vector<Record> stale;
  for (size_t i = saved.size(); i-- > 0u;) {
    if (is_active(saved[i])) continue;
    stale.push_back(std::move(saved[i]));
    saved.erase(saved.begin() + static_cast<ptrdiff_t>(i));
  }
  return stale;
}

/// All defined `NV_KEYBOARD_INSET_FLAG_*` bits.
inline constexpr uint16_t kKeyboardInsetFlagsMask = static_cast<uint16_t>(
    NV_KEYBOARD_INSET_FLAG_VISIBLE | NV_KEYBOARD_INSET_FLAG_INTERACTIVE_DISMISS |
    NV_KEYBOARD_INSET_FLAG_OS_ADJUSTS_RESIZE);

/// Deduplicated `NV_EVENT_WINDOW_KEYBOARD_INSETS` state shared by desktop C++ hosts.
struct KeyboardInsetState {
  bool has_value = false;
  float height = 0.0f;
  uint16_t duration_ms = 0u;
  uint16_t flags = 0u;
  uint32_t seq = 0u;

  [[nodiscard]] bool visible() const noexcept {
    return (flags & NV_KEYBOARD_INSET_FLAG_VISIBLE) != 0u && height > 0.5f;
  }

  [[nodiscard]] bool os_adjusts_resize() const noexcept {
    return (flags & NV_KEYBOARD_INSET_FLAG_OS_ADJUSTS_RESIZE) != 0u;
  }
};

/// Encodes and pushes deduplicated `NV_EVENT_WINDOW_KEYBOARD_INSETS` (`NV_SERVICE_WINDOW`) with
/// zero heap allocations. Commits `state` with a monotonic sequence number before invoking
/// `push_host_event` so re-entrant observers neither recurse infinitely nor get clobbered, and
/// rolls back on delivery error only when `alive` still holds and no newer commit intervened.
template <class Session>
[[nodiscard]] inline bool push_keyboard_insets(
    const Session& session, std::shared_ptr<std::atomic<bool>> alive, KeyboardInsetState& state,
    float height_px, uint16_t animation_duration_ms, uint16_t flags,
    bool ignore_zero_duration_dedup = false) {
  const float h = (std::isfinite(height_px) && height_px > 0.0f) ? height_px : 0.0f;
  uint16_t clean_flags = static_cast<uint16_t>(flags & kKeyboardInsetFlagsMask);
  if (h <= 0.0f) {
    clean_flags = static_cast<uint16_t>(clean_flags & ~static_cast<uint16_t>(NV_KEYBOARD_INSET_FLAG_VISIBLE));
  }
  const bool same_dur =
      state.duration_ms == animation_duration_ms || (ignore_zero_duration_dedup && animation_duration_ms == 0u);
  if (state.has_value && state.height == h && state.flags == clean_flags && same_dur) return false;
  uint8_t payload[8];
  uint32_t h_bits = 0u;
  std::memcpy(&h_bits, &h, 4u);
  for (size_t i = 0u; i < 4u; ++i) payload[i] = static_cast<uint8_t>((h_bits >> (8u * i)) & 0xFFu);
  payload[4] = static_cast<uint8_t>(animation_duration_ms & 0xFFu);
  payload[5] = static_cast<uint8_t>((animation_duration_ms >> 8u) & 0xFFu);
  payload[6] = static_cast<uint8_t>(clean_flags & 0xFFu);
  payload[7] = static_cast<uint8_t>((clean_flags >> 8u) & 0xFFu);
  const KeyboardInsetState prev = state;
  const uint32_t my_seq = state.seq + 1u;
  state.has_value = true;
  state.height = h;
  state.duration_ms = animation_duration_ms;
  state.flags = clean_flags;
  state.seq = my_seq;
  if (session.push_host_event(NV_SERVICE_WINDOW, NV_EVENT_WINDOW_KEYBOARD_INSETS,
                              std::span<const uint8_t>(payload, sizeof(payload))) != NV_RUNTIME_OK) {
    if ((!alive || alive->load(std::memory_order_acquire)) && state.seq == my_seq) state = prev;
    return false;
  }
  return true;
}

}  // namespace nv::host
