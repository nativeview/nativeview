// The in-flight presses of the close-request keys (`is_close_request_key`,
// [INV:close-request-single-path]): whether a host consumes each press and whether its UP is
// forwarded at all. Every first DOWN of a close key starts a press, and so does a repeat with no
// press in flight (its first DOWN went elsewhere: the repeat is the press's first DOWN here, its
// UP is paired with it); whether it is consumed is
// decided there, from the `close_target` scene fact, and kept for its repeats and its UP (the
// overlay is closed by the time the UP arrives). An UP without a recorded DOWN (its DOWN went
// elsewhere, or a platform already synthesized the whole press, as AppKit's `cancelOperation:`
// does before the real `keyUp:`) is dropped: never forwarded, never consumed. Other keys pass
// through untracked. The host forwards every DOWN, and every UP this answers `forward` for.
#pragma once

#include <cstdint>
#include <string_view>

#include "nve/generated/nve_scene_facts.generated.hpp"

namespace nve::host {

class CloseKeyPress {
 public:
  /// The verdict on one UP.
  struct Up {
    bool forward = true;    ///< forward the UP (its DOWN was recorded, or it is no close key)
    bool consumed = false;  ///< the host consumes the UP (its press was consumed)
    constexpr bool operator==(const Up&) const noexcept = default;
  };

  /// A DOWN of `key`; `close_target` is the last frame's fact (0: none). Returns whether it is consumed.
  [[nodiscard]] constexpr bool down(std::string_view key, bool repeat, uint32_t close_target) noexcept {
    const uint8_t b = bit(key);
    if (b != 0u && (!repeat || (in_flight_ & b) == 0u)) {
      in_flight_ |= b;
      consumed_ = close_target != 0u ? static_cast<uint8_t>(consumed_ | b) : static_cast<uint8_t>(consumed_ & ~b);
    }
    return (in_flight_ & consumed_ & b) != 0u;
  }

  /// The UP of `key`: forwarded iff its DOWN was recorded (or it is no close key), consumed iff its
  /// press was.
  [[nodiscard]] constexpr Up up(std::string_view key) noexcept {
    const uint8_t b = bit(key);
    if (b == 0u) return {true, false};
    if ((in_flight_ & b) == 0u) return {false, false};
    const Up verdict{true, (consumed_ & b) != 0u};
    in_flight_ = static_cast<uint8_t>(in_flight_ & ~b);
    consumed_ = static_cast<uint8_t>(consumed_ & ~b);
    return verdict;
  }

 private:
  /// Bit `i` for `CLOSE_REQUEST_KEYS[i]`, 0 for any other key.
  static constexpr uint8_t bit(std::string_view key) noexcept {
    for (uint8_t i = 0u; i < std::size(CLOSE_REQUEST_KEYS); ++i) {
      if (CLOSE_REQUEST_KEYS[i] == key) return static_cast<uint8_t>(1u << i);
    }
    return 0u;
  }

  uint8_t in_flight_ = 0u;
  uint8_t consumed_ = 0u;
};

}  // namespace nve::host
