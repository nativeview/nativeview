#pragma once

#include <nv/app_scene/AppSceneHybridSpec.generated.hpp>
#include <algorithm>
#include <variant>

namespace nv::app_scene::detail {

/// Translate the generated union into the independent properties used by the OS cores.
struct Progress {
  bool visible;
  bool busy;
  bool failed;
  bool paused;
  uint8_t percent;

  explicit Progress(const nv::hybrid::AppProgress& request) noexcept
      : visible(!std::holds_alternative<nv::hybrid::AppProgress::Clear>(request.value)),
        busy(std::holds_alternative<nv::hybrid::AppProgress::Indeterminate>(request.value)),
        failed(std::holds_alternative<nv::hybrid::AppProgress::Error>(request.value)),
        paused(std::holds_alternative<nv::hybrid::AppProgress::Warning>(request.value)),
        percent(std::visit([](const auto& state) -> uint8_t {
          if constexpr (requires { state.value; }) {
            return (std::min<uint8_t>)(state.value, 100);
          } else {
            return 0;
          }
        }, request.value)) {}
};

}  // namespace nv::app_scene::detail
