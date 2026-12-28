#include <nv/app_lifecycle/AppLifecycleHybridSpec.generated.hpp>

int main() {
  // #region state
  nv::hybrid::AppLifecycleClient lifecycle;
  if (auto snap = lifecycle.state(); snap.has_value()) {
    (void)snap->state;
  }
  // #endregion state
  return 0;
}
