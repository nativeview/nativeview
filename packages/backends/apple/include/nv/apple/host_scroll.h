#pragma once
#include <cstdint>

namespace nv::apple {

/// While one of these lives, the host itself places, fills or scrolls its views. What scrolls then was not scrolled by
/// people, and the runtime knows about it already: nobody is told. Main thread only.
class HostScroll {
 public:
  HostScroll() noexcept { ++depth_; }
  ~HostScroll() { --depth_; }
  HostScroll(const HostScroll &) = delete;
  HostScroll &operator=(const HostScroll &) = delete;

  [[nodiscard]] static bool is_active() noexcept { return depth_ != 0u; }

 private:
  static inline uint32_t depth_ = 0u;
};

}  // namespace nv::apple
