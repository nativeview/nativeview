#include <nv/share/ShareHybridSpec.generated.hpp>

#include <cassert>
#include <iostream>
#include <memory>
#include <optional>
#include <string>

namespace {

class ExampleShareProvider final : public nv::hybrid::ShareProvider {
 public:
  bool canShare(NvSurfaceToken) override { return true; }
  void share(NvSurfaceToken, uint64_t, const nv::hybrid::SharePayload&,
             std::function<void(int32_t, nv::hybrid::ShareResult)> on_done) override {
    nv::hybrid::ShareResult res{};
    res.outcome = nv::hybrid::ShareOutcome::Completed;
    res.activityType = "example.share";
    on_done(NV_MOD_OK, std::move(res));
  }
};

}  // namespace

int main() {
  nv::host::ServiceRegistry::register_provider(
      nv::hybrid::ShareClient::kServiceId, std::make_shared<ExampleShareProvider>());

  // #region quickstart
  nv::hybrid::ShareClient share;

  auto available = share.can_share();
  nv::hybrid::SharePayload payload{};
  payload.title = "NativeView Docs";
  payload.text = "Cross-platform native UI";
  payload.url = "https://nativeview.dev/docs";

  std::optional<nv::hybrid::ShareOutcome> outcome;
  (void)share.share(payload, [&](auto res) {
    if (res.has_value()) outcome = res->outcome;
  });
  // #endregion quickstart

  assert(available.value() == true);
  assert(outcome == nv::hybrid::ShareOutcome::Completed);
  std::cout << "C++ ShareClient example passed\n";
  return 0;
}
