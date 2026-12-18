#include <cassert>
#include <future>
#include <iostream>
#include <memory>

#include <nv/web_auth/WebAuthHybridSpec.generated.hpp>

using namespace nv::hybrid;

class DemoWebAuthProvider final : public WebAuthProvider {
 public:
  bool canAuthenticate(NvSurfaceToken) override { return true; }
  void authenticate(
      NvSurfaceToken,
      uint64_t,
      const WebAuthRequest& req,
      std::function<void(int32_t, WebAuthResult)> on_done) override {
    WebAuthResult res{};
    res.outcome = WebAuthOutcome::Completed;
    res.callbackUrl = req.callbackScheme + "://callback?code=demo-code&state=s1";
    on_done(NV_MOD_OK, std::move(res));
  }
  void cancelSession(NvSurfaceToken) override {}
};

int main() {
  auto provider = std::make_shared<DemoWebAuthProvider>();
  nv::host::ServiceRegistry::register_provider(WebAuthClient::kServiceId, provider);

  std::promise<nv::host::Expected<WebAuthResult, DirectError>> done;
  auto fut = done.get_future();

  // #region quickstart
  nv::hybrid::WebAuthClient auth;
  auto available = auth.can_authenticate();
  nv::hybrid::WebAuthRequest request{};
  request.url = "https://idp.example.com/authorize?state=s1";
  request.callbackScheme = "myapp";
  request.ephemeralSession = true;
  auto call = auth.authenticate(request, [&](auto result) {
    done.set_value(std::move(result));
  });
  // #endregion quickstart

  assert(available.has_value() && *available);
  auto res = fut.get();
  assert(res.has_value() && res->outcome == WebAuthOutcome::Completed);
  assert(res->callbackUrl.has_value() && *res->callbackUrl == "myapp://callback?code=demo-code&state=s1");

  nv::host::ServiceRegistry::unregister_provider(WebAuthClient::kServiceId);
  std::cout << "C++ WebAuthClient example passed: " << *res->callbackUrl << "\n";
  return 0;
}
