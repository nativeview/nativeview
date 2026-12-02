#import "NveAppleWebView.h"

#if !TARGET_OS_TV && !TARGET_OS_WATCH

#include <nve/host/bound_table.hpp>
#include <nve/webview/nve_webview_tables.generated.h>

static_assert(NVE_TABLE_WEB_VIEW_EVENTS_WORD == 0xFFu,
              "WebView table must carry zero table events (events live on Direct-FFI 0x001B)");

namespace nve::webview::apple {

bool is_safe_apple_webview_url(std::string_view url) noexcept {
  return nve_apple_webview_is_safe_url(url.data(), url.size());
}

}  // namespace nve::webview::apple

@implementation NveAppleWebViewContainer {
  NveWebViewAppleRegistry* _registry;
  uint32_t _nveSessionId;
  BOOL _nveScrollEnabled;
  BOOL _nveAttached;
}

- (instancetype)initWithFrame:(CGRect)frame registry:(NveWebViewAppleRegistry*)registry {
  self = [super initWithFrame:frame];
  if (self) {
    _registry = registry != nullptr ? registry : nve_webview_apple_registry_shared();
    nve_webview_apple_registry_retain(_registry);
    _nveSessionId = 0u;
    _nveScrollEnabled = YES;
    _nveAttached = NO;
  }
  return self;
}

- (void)dealloc {
  [self detachSession];
  nve_webview_apple_registry_release(_registry);
  _registry = nullptr;
}

- (void)applySessionId:(uint32_t)sessionId scrollEnabled:(BOOL)scrollEnabled {
  _nveScrollEnabled = scrollEnabled ? YES : NO;
  if (_nveSessionId != 0u && _nveSessionId != sessionId) {
    nve_webview_apple_detach_view(_registry, _nveSessionId, self);
    _nveAttached = NO;
  }
  _nveSessionId = sessionId;
  if (sessionId == 0u) {
    _nveAttached = NO;
    return;
  }
  _nveAttached = nve_webview_apple_attach_view(_registry, sessionId, self, _nveScrollEnabled)
                     ? YES
                     : NO;
}

- (void)detachSession {
  if (_nveSessionId != 0u) {
    nve_webview_apple_detach_view(_registry, _nveSessionId, self);
    _nveSessionId = 0u;
  }
  _nveAttached = NO;
}

@end

namespace nve::webview::apple {

namespace {

class WebViewTablePlugin final : public nve::apple::TablePlugin {
 public:
  explicit WebViewTablePlugin(NveWebViewAppleRegistry* registry) noexcept
      : registry_(registry != nullptr ? registry : nve_webview_apple_registry_shared()) {
    nve_webview_apple_registry_retain(registry_);
  }

  ~WebViewTablePlugin() override {
    nve_webview_apple_registry_release(registry_);
    registry_ = nullptr;
  }

  uint64_t table_key() const noexcept override { return NVE_TABLE_WEB_VIEW_KEY; }

  void bind(const nve::host::SceneReader& scene) noexcept override {
    table_.bind(scene, NVE_TABLE_WEB_VIEW_DESC);
  }

  bool matches(uint32_t node_index) const noexcept override { return table_.has(node_index); }

  NvePlatformView* _Nullable create_view(const nve::apple::TablePluginContext& ctx) override {
    (void)ctx;
    return [[NveAppleWebViewContainer alloc] initWithFrame:CGRectZero registry:registry_];
  }

  void update_view(NvePlatformView* _Nonnull view,
                   const nve::apple::TablePluginContext& ctx) override {
    if (![view isKindOfClass:[NveAppleWebViewContainer class]]) return;
    const nve::host::RowRef row = table_.at(ctx.node_index);
    const uint32_t sessionId = row.bits(NVE_TABLE_WEB_VIEW_SESSION_ID);
    const bool scrollEnabled = row.boolean(NVE_TABLE_WEB_VIEW_SCROLLABLE);
    [(NveAppleWebViewContainer*)view applySessionId:sessionId
                                      scrollEnabled:scrollEnabled ? YES : NO];
  }

  void destroy_view(NvePlatformView* _Nonnull view, uint32_t node_id) override {
    (void)node_id;
    if ([view isKindOfClass:[NveAppleWebViewContainer class]]) {
      [(NveAppleWebViewContainer*)view detachSession];
    }
  }

 private:
  NveWebViewAppleRegistry* registry_;
  nve::host::BoundTable table_;
};

}  // namespace

std::shared_ptr<nve::apple::TablePlugin> make_webview_table_plugin(
    NveWebViewAppleRegistry* _Nullable registry) {
  return std::make_shared<WebViewTablePlugin>(registry);
}

}  // namespace nve::webview::apple

#endif
