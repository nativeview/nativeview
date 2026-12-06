#import <nv/webview/apple/view.h>

#if !TARGET_OS_TV && !TARGET_OS_WATCH

#include <nv/host/bound_table.hpp>
#include <nv/webview/nv_webview_tables.generated.h>

static_assert(NV_TABLE_WEB_VIEW_EVENTS_WORD == 0xFFu,
              "WebView table must carry zero table events (events live on Direct-FFI 0x001B)");

namespace nv::webview::apple {

bool is_safe_apple_webview_url(std::string_view url) noexcept {
  return nv_apple_webview_is_safe_url(url.data(), url.size());
}

}  // namespace nv::webview::apple

@implementation NvAppleWebViewContainer {
  NvWebViewAppleRegistry* _registry;
  uint32_t _nvSessionId;
  BOOL _nvScrollEnabled;
  BOOL _nvAttached;
}

- (instancetype)initWithFrame:(CGRect)frame registry:(NvWebViewAppleRegistry*)registry {
  self = [super initWithFrame:frame];
  if (self) {
    _registry = registry != nullptr ? registry : nv_webview_apple_registry_shared();
    nv_webview_apple_registry_retain(_registry);
    _nvSessionId = 0u;
    _nvScrollEnabled = YES;
    _nvAttached = NO;
  }
  return self;
}

- (void)dealloc {
  [self detachSession];
  nv_webview_apple_registry_release(_registry);
  _registry = nullptr;
}

- (void)applySessionId:(uint32_t)sessionId scrollEnabled:(BOOL)scrollEnabled {
  _nvScrollEnabled = scrollEnabled ? YES : NO;
  if (_nvSessionId != 0u && _nvSessionId != sessionId) {
    nv_webview_apple_detach_view(_registry, _nvSessionId, self);
    _nvAttached = NO;
  }
  _nvSessionId = sessionId;
  if (sessionId == 0u) {
    _nvAttached = NO;
    return;
  }
  _nvAttached = nv_webview_apple_attach_view(_registry, sessionId, self, _nvScrollEnabled)
                     ? YES
                     : NO;
}

- (void)detachSession {
  if (_nvSessionId != 0u) {
    nv_webview_apple_detach_view(_registry, _nvSessionId, self);
    _nvSessionId = 0u;
  }
  _nvAttached = NO;
}

@end

namespace nv::webview::apple {

namespace {

class WebViewTablePlugin final : public nv::apple::NativeViewComponent {
 public:
  explicit WebViewTablePlugin(NvWebViewAppleRegistry* registry) noexcept
      : registry_(registry != nullptr ? registry : nv_webview_apple_registry_shared()) {
    nv_webview_apple_registry_retain(registry_);
  }

  ~WebViewTablePlugin() override {
    nv_webview_apple_registry_release(registry_);
    registry_ = nullptr;
  }

  uint64_t table_key() const noexcept override { return NV_TABLE_WEB_VIEW_KEY; }

  void bind(const nv::host::SceneReader& scene) noexcept override {
    table_.bind(scene, NV_TABLE_WEB_VIEW_DESC);
  }

  NvPlatformView* _Nullable create_view(const nv::apple::TablePluginContext& ctx) override {
    (void)ctx;
    return [[NvAppleWebViewContainer alloc] initWithFrame:CGRectZero registry:registry_];
  }

  void update_view(NvPlatformView* _Nonnull view,
                   const nv::apple::TablePluginContext& ctx) override {
    if (![view isKindOfClass:[NvAppleWebViewContainer class]]) return;
    const nv::host::RowRef row = table_.at(ctx.node_index);
    const uint32_t sessionId = row.bits(NV_TABLE_WEB_VIEW_SESSION_ID);
    const bool scrollEnabled = row.boolean(NV_TABLE_WEB_VIEW_SCROLLABLE);
    [(NvAppleWebViewContainer*)view applySessionId:sessionId
                                      scrollEnabled:scrollEnabled ? YES : NO];
  }

  void destroy_view(NvPlatformView* _Nonnull view, uint32_t node_id) override {
    (void)node_id;
    if ([view isKindOfClass:[NvAppleWebViewContainer class]]) {
      [(NvAppleWebViewContainer*)view detachSession];
    }
  }

 private:
  NvWebViewAppleRegistry* registry_;
  nv::host::BoundTable table_;
};

}  // namespace

std::shared_ptr<nv::apple::NativeViewComponent> make_webview_table_plugin(
    NvWebViewAppleRegistry* _Nullable registry) {
  return std::make_shared<WebViewTablePlugin>(registry);
}

}  // namespace nv::webview::apple

#endif
