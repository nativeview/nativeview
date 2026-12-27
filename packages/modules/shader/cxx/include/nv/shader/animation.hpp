#pragma once

#include <nv/shader/evaluator.hpp>
#include <optional>

namespace nv::shader_cxx {

/// Monotonic time shared by scene painters and standalone widgets. Only a seek or
/// clearing animate discards elapsed time. The OS preference never edits props.
class AnimationClock {
 public:
  void sync(float base, bool animate, bool running, bool reduced, uint64_t now_ms) noexcept {
    base = sanitize_f32(base);
    if (!animate || base != base_) {
      base_ = base;
      elapsed_ = 0.0;
      start_.reset();
    }
    if (running && !reduced) {
      if (!start_) start_ = now_ms;
    } else if (start_) {
      elapsed_ += delta(now_ms);
      start_.reset();
    }
  }

  [[nodiscard]] bool running() const noexcept { return start_.has_value(); }
  [[nodiscard]] float time(uint64_t now_ms) const noexcept {
    return sanitize_f32(base_ + static_cast<float>(elapsed_ + delta(now_ms)));
  }

 private:
  [[nodiscard]] double delta(uint64_t now_ms) const noexcept {
    return start_ && now_ms >= *start_ ? static_cast<double>(now_ms - *start_) * 0.001 : 0.0;
  }
  float base_ = 0;
  double elapsed_ = 0;
  std::optional<uint64_t> start_;
};

}  // namespace nv::shader_cxx
