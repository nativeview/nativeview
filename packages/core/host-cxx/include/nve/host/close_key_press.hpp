// Whether a host consumes the press of a close-request key (`is_close_request_key`,
// [INV:close-request-single-path]). The answer is decided once, on the press's first DOWN, from the
// `close_target` scene fact, and kept for its repeats and its UP: the overlay is closed by the time
// the UP arrives, so the UP of a consumed press is still consumed and a lone UP (its DOWN went
// elsewhere) never is. The host forwards every DOWN and UP as a plain key itself.
#pragma once

#include <cstdint>
#include <string_view>

#include "nve/generated/nve_scene_facts.generated.hpp"

namespace nve::host {

class CloseKeyPress {
 public:
  /// A DOWN of `key`; `close_target` is the last frame's fact (0: none). Returns whether it is consumed.
  [[nodiscard]] constexpr bool down(std::string_view key, bool repeat, uint32_t close_target) noexcept {
    if (!repeat) consumed_ = close_target != 0u ? canonical(key) : std::string_view{};
    return !consumed_.empty() && key == consumed_;
  }

  /// The UP of `key`: consumed iff its DOWN was.
  [[nodiscard]] constexpr bool up(std::string_view key) noexcept {
    if (consumed_.empty() || key != consumed_) return false;
    consumed_ = {};
    return true;
  }

 private:
  /// The generated constant equal to `key` (static storage, never the caller's buffer), else empty.
  static constexpr std::string_view canonical(std::string_view key) noexcept {
    for (const std::string_view k : CLOSE_REQUEST_KEYS) {
      if (k == key) return k;
    }
    return {};
  }

  /// The close key whose in-flight press is consumed, else empty.
  std::string_view consumed_;
};

}  // namespace nve::host
