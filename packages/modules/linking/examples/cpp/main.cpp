#include <nv/linking/LinkingHybridSpec.generated.hpp>

#include <cassert>
#include <deque>
#include <iostream>
#include <memory>
#include <optional>
#include <string>
#include <vector>

namespace {

class ExampleLinkingProvider final : public nv::hybrid::LinkingProvider {
 public:
  std::vector<std::string> opened;
  std::deque<std::string> pending{"nvdemo://welcome"};

  void openUrl(NvSurfaceToken, std::string_view url) override { opened.emplace_back(url); }
  bool canOpenUrl(NvSurfaceToken, std::string_view url) override {
    return url.starts_with("https://") || url.starts_with("nvdemo://");
  }
  std::optional<std::string> takePendingUrl(NvSurfaceToken) override {
    if (pending.empty()) return std::nullopt;
    auto next = std::move(pending.front());
    pending.pop_front();
    return next;
  }
  bool isAppClip(NvSurfaceToken) override { return false; }
  void presentAppClipOverlay(NvSurfaceToken, nv::hybrid::AppClipOverlayPosition) override {
    throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "not iOS");
  }
  void dismissAppClipOverlay(NvSurfaceToken) override {
    throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "not iOS");
  }
};

}  // namespace

int main() {
  auto provider = std::make_shared<ExampleLinkingProvider>();
  nv::host::ServiceRegistry::register_provider(nv::hybrid::LinkingClient::kServiceId, provider);

  // #region quickstart
  nv::hybrid::LinkingClient linking;

  auto can_open = linking.can_open_url("https://nativeview.dev/docs");
  auto opened = linking.open_url("https://nativeview.dev/docs");
  auto pending = linking.take_pending_url();
  // #endregion quickstart

  assert(can_open.value() == true);
  assert(opened.has_value());
  assert(pending.value() == "nvdemo://welcome");
  assert(provider->opened.size() == 1u);
  std::cout << "C++ LinkingClient example passed: " << *pending.value() << "\n";
  return 0;
}
