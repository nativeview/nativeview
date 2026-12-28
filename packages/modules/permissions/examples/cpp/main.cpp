#include <nv/permissions/PermissionsHybridSpec.generated.hpp>
#include <future>
#include <iostream>
#include <string>

int main() {
  std::promise<bool> result;
  // #region check
  nv::hybrid::PermissionsClient permissions;
  auto call = permissions.check(nv::hybrid::Permission::Camera, [&](auto state) {
    const bool video = state.has_value() && *state == nv::hybrid::PermissionState::Granted;
    result.set_value(video);
  });
  // #endregion check
  std::cout << result.get_future().get() << "\n";
  return 0;
}
