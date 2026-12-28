#pragma once

#include <nv/permissions/PermissionsHybridSpec.generated.hpp>
#include <nv/os_modules/direct_module_bundle.hpp>
#include <algorithm>
#include <optional>
#include <string>
#include <string_view>
#include <utility>
#include <memory>
#include <mutex>

namespace nv::permissions {
using Answer = std::function<void(int32_t, hybrid::PermissionState)>;
using Settings = std::function<void(int32_t, bool)>;

std::unique_ptr<hybrid::PermissionsProvider> make_linux_host(NvDirectEventSink sink = {});
std::unique_ptr<hybrid::PermissionsProvider> make_windows_host(NvDirectEventSink sink = {});
}  // namespace nv::permissions
