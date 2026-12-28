#include <nv/app_lifecycle/provider.hpp>

#include <iostream>

namespace {
int fail(const char* expr) {
  std::cerr << "nv_app_lifecycle_cxx_test failed: " << expr << "\n";
  return 1;
}
}  // namespace

#define NV_CHECK(expr) \
  do {                 \
    if (!(expr)) return fail(#expr); \
  } while (0)

int main() {
  nv::hybrid::LifecycleCapabilities caps{};
  caps.supportsVisibility = true;
  caps.supportsPageTransition = true;
  caps.supportsBeforeUnload = true;
  caps.supportsBackgroundTasks = false;
  caps.supportsBfcache = false;

  nv::app_lifecycle::LifecycleCache host({}, caps);
  const auto initial = host.state({});
  NV_CHECK(initial.state == nv::hybrid::AppState::Active);
  NV_CHECK(initial.visibility == nv::hybrid::VisibilityState::Visible);
  NV_CHECK(!initial.hasUnloadGuard);

  const uint64_t g1 = host.registerUnloadGuard({}, "Unsaved changes");
  NV_CHECK(g1 != 0);
  NV_CHECK(host.has_active_unload_guards());
  NV_CHECK(host.state({}).activeGuardCount == 1);
  NV_CHECK(host.primary_unload_reason() == "Unsaved changes");

  NV_CHECK(host.unregisterUnloadGuard({}, g1));
  NV_CHECK(!host.unregisterUnloadGuard({}, g1));
  NV_CHECK(!host.has_active_unload_guards());
  NV_CHECK(host.state({}).activeGuardCount == 0);

  nv::hybrid::BackgroundTaskRequest req{};
  req.taskId = "com.nativeview.test";
  req.kind = nv::hybrid::BackgroundTaskKind::AppRefresh;
  NV_CHECK(!host.scheduleBackgroundTask({}, req));
  NV_CHECK(!host.cancelBackgroundTask({}, "com.nativeview.test"));

  std::cout << "nv_app_lifecycle_cxx_test passed\n";
  return 0;
}
