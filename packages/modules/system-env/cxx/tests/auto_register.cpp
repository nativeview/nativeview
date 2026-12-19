#include <nv/system_env/SystemEnvHybridSpec.generated.hpp>

#include <atomic>
#include <cassert>
#include <cstdio>
#include <string>

int main() {
  // Fresh C++ app linking only `nv::system_env` (zero manual registration).
  nv::host::ServiceRegistry::restore_defaults();
  nv::hybrid::SystemEnvClient env{};

  const auto theme = env.get_theme();
  const auto locale = env.get_locale();
  assert(theme.has_value() && locale.has_value());
  assert(theme->scaleFactorX100 >= 50u);
  assert(!locale->tag.empty());

  std::atomic<int> theme_events{0};
  auto sub = env.on_theme_changed([&](const nv::hybrid::SystemEnvThemeChangedEvent& ev) {
    assert(ev.snapshot.scaleFactorX100 >= 50u);
    theme_events.fetch_add(1);
  });
  assert(sub.has_value());
  assert(theme_events.load() >= 1);

  // Unconfigured error parity on both methods and event subscriptions.
  nv::host::ServiceRegistry::clear();
  nv::hybrid::SystemEnvClient unconfigured{};
  const auto method_res = unconfigured.get_theme();
  assert(!method_res.has_value());
  assert(method_res.error().code() == NV_MOD_UNSUPPORTED);
  assert(std::string(method_res.error().what()).find("nv::system_env") != std::string::npos);

  const auto event_res =
      unconfigured.on_theme_changed([](const nv::hybrid::SystemEnvThemeChangedEvent&) {});
  assert(!event_res.has_value());
  assert(event_res.error().code() == NV_MOD_UNSUPPORTED);
  assert(std::string(event_res.error().what()).find("nv::system_env") != std::string::npos);

  nv::host::ServiceRegistry::restore_defaults();
  std::printf("C++ SystemEnvClient() auto-register test passed (locale=%s, events=%d)\n",
      locale->tag.c_str(), theme_events.load());
  return 0;
}
