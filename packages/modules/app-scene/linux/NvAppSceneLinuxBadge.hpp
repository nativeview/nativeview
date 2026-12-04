// Shared C++20 helper calling `nv_as_linux_set_app_badge` from Linux/GTK/Qt app-scene leaves.
#pragma once

#include <optional>
#include <string>
#include <string_view>

#include <linux/nv_app_scene_linux_core.h>
#include <nv/app_scene/app_scene_common.hpp>

namespace nv::app_scene {

inline void apply_linux_launcher_badge(const std::string& app_uri,
                                       const std::optional<std::string>& label) {
  detail::validate_badge(label);
  const int32_t rc = nv_as_linux_set_app_badge(
      app_uri.c_str(),
      label.has_value() ? reinterpret_cast<const uint8_t*>(label->data()) : nullptr,
      label.has_value() ? label->size() : 0u,
      label.has_value() ? 1u : 0u);
  if (rc != NV_AS_LINUX_OK) {
    throw nv::host::DirectError(rc, "Linux launcher badge unavailable");
  }
}

}  // namespace nv::app_scene
