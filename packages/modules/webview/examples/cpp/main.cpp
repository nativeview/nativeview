#include <nv/webview/WebviewHybridSpec.generated.hpp>

#include <cassert>
#include <iostream>
#include <memory>
#include <string>

namespace {

class ExampleWebViewProvider final : public nv::hybrid::WebViewProvider {
 public:
  std::string url = "about:blank";

  nv::hybrid::WebViewCapabilities capabilities(NvSurfaceToken) override {
    return nv::hybrid::WebViewCapabilities{true, true, true, true, true, 0u, 0u, 0u};
  }
  uint32_t createSession(NvSurfaceToken, const nv::hybrid::WebViewConfig& cfg) override {
    url = cfg.initialUrl.empty() ? "about:blank" : cfg.initialUrl;
    return 1u;
  }
  void closeSession(NvSurfaceToken, uint32_t) override {}
  void navigate(NvSurfaceToken, uint32_t, std::string_view next) override { url = std::string(next); }
  void loadHtml(NvSurfaceToken, uint32_t, std::string_view, const std::optional<std::string>&) override {}
  void reload(NvSurfaceToken, uint32_t) override {}
  void stopLoading(NvSurfaceToken, uint32_t) override {}
  void goBack(NvSurfaceToken, uint32_t) override {}
  void goForward(NvSurfaceToken, uint32_t) override {}
  void setAllowsBackForward(NvSurfaceToken, uint32_t, bool) override {}
  nv::hybrid::WebViewNavigationState navigationState(NvSurfaceToken, uint32_t) override {
    return nv::hybrid::WebViewNavigationState{10000u, false, false, false, true};
  }
  std::string currentUrl(NvSurfaceToken, uint32_t) override { return url; }
  void postMessage(NvSurfaceToken, uint32_t, std::string_view) override {}
  void evaluateScript(NvSurfaceToken, uint64_t, uint32_t, std::string_view script,
                      std::function<void(int32_t, std::string)> on_done) override {
    on_done(NV_MOD_OK, std::string("eval:") + std::string(script));
  }
};

}  // namespace

int main() {
  auto provider = std::make_shared<ExampleWebViewProvider>();
  nv::host::ServiceRegistry::register_provider(nv::hybrid::WebViewClient::kServiceId, provider);

  // #region quickstart
  nv::hybrid::WebViewClient webview;

  nv::hybrid::WebViewConfig cfg{};
  cfg.initialUrl = "https://example.com/";
  cfg.allowsBackForward = true;
  cfg.javascriptEnabled = true;

  auto sid = webview.create_session(cfg);
  std::string current;
  if (sid.has_value()) {
    (void)webview.navigate(*sid, "https://example.com/docs");
    auto u = webview.current_url(*sid);
    if (u.has_value()) current = *u;
    (void)webview.close_session(*sid);
  }
  // #endregion quickstart

  assert(current == "https://example.com/docs");
  nv::host::ServiceRegistry::unregister_provider(nv::hybrid::WebViewClient::kServiceId);
  std::cout << "C++ WebViewClient example passed: url=" << current << "\n";
  return 0;
}
