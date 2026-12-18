#include <nv/splash/SplashHybridSpec.generated.hpp>

#include <cassert>
#include <iostream>
#include <memory>

namespace {

using nv::hybrid::SplashClient;
using nv::hybrid::SplashExit;
using nv::hybrid::SplashExitKind;
using nv::hybrid::SplashMetrics;
using nv::hybrid::SplashProvider;
using nv::hybrid::SplashState;

class DemoSplashProvider final : public SplashProvider {
 public:
  void preventAutoHide(NvSurfaceToken) override { prevented = true; }
  void hide(NvSurfaceToken, const SplashExit&) override { st = SplashState::Hidden; }
  SplashState state(NvSurfaceToken) override { return st; }
  SplashMetrics metrics(NvSurfaceToken) override {
    SplashMetrics m{};
    m.visible = (st != SplashState::Hidden);
    m.viewportWidth = 800.0f;
    m.viewportHeight = 600.0f;
    return m;
  }

  bool prevented = false;
  SplashState st = SplashState::Visible;
};

SplashState run_quickstart() {
  // #region quickstart
  SplashClient splash;
  (void)splash.prevent_auto_hide();
  auto metrics = splash.metrics();
  if (metrics && metrics->visible) {
    (void)splash.hide(SplashExit{SplashExitKind::Fade, 240u, 1000u});
  }
  auto state = splash.state();
  // #endregion quickstart
  assert(state.has_value());
  return *state;
}

}  // namespace

int main() {
  auto provider = std::make_shared<DemoSplashProvider>();
  nv::host::ServiceRegistry::register_provider(SplashClient::kServiceId, provider);
  const auto state = run_quickstart();
  assert(provider->prevented);
  assert(state == SplashState::Hidden);
  nv::host::ServiceRegistry::unregister_provider(SplashClient::kServiceId);
  std::cout << "C++ SplashClient example passed\n";
  return 0;
}
