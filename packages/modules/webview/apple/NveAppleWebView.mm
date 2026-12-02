#import "NveAppleWebView.h"

#if !TARGET_OS_TV && !TARGET_OS_WATCH

#import "NveAppleComponentHost.h"

#include <nve/host/bound_table.hpp>
#include <nve/host/utf8.h>
#include <nve/webview/nve_webview_tables.generated.h>

static_assert(NVE_APPLE_WEBVIEW_EVENT_MASK_LOAD_START == NVE_WEB_VIEW_EVENT_SET_LOAD_START, "WebView mask mismatch");
static_assert(NVE_APPLE_WEBVIEW_EVENT_MASK_LOAD_END == NVE_WEB_VIEW_EVENT_SET_LOAD_END, "WebView mask mismatch");
static_assert(NVE_APPLE_WEBVIEW_EVENT_MASK_ERROR == NVE_WEB_VIEW_EVENT_SET_ERROR, "WebView mask mismatch");
static_assert(NVE_APPLE_WEBVIEW_EVENT_MASK_MESSAGE == NVE_WEB_VIEW_EVENT_SET_MESSAGE, "WebView mask mismatch");

namespace nve::webview::apple {

bool is_safe_apple_webview_url(std::string_view url) noexcept {
  return nve_apple_webview_is_safe_url(url.data(), url.size());
}

std::optional<WebViewCommand> decode_webview_command(uint32_t op,
                                                     std::span<const uint8_t> payload) noexcept {
  WebViewCommand cmd{};
  switch (op) {
    case static_cast<uint32_t>(WebViewCommandKind::Navigate):
      if (!nve_utf8_valid(payload.data(), payload.size())) return std::nullopt;
      cmd.kind = WebViewCommandKind::Navigate;
      cmd.text = std::string_view(reinterpret_cast<const char *>(payload.data()), payload.size());
      return cmd;
    case static_cast<uint32_t>(WebViewCommandKind::Reload):
      if (!payload.empty()) return std::nullopt;
      cmd.kind = WebViewCommandKind::Reload;
      return cmd;
    case static_cast<uint32_t>(WebViewCommandKind::GoBack):
      if (!payload.empty()) return std::nullopt;
      cmd.kind = WebViewCommandKind::GoBack;
      return cmd;
    case static_cast<uint32_t>(WebViewCommandKind::GoForward):
      if (!payload.empty()) return std::nullopt;
      cmd.kind = WebViewCommandKind::GoForward;
      return cmd;
    case static_cast<uint32_t>(WebViewCommandKind::EvaluateScript):
      if (!nve_utf8_valid(payload.data(), payload.size())) return std::nullopt;
      cmd.kind = WebViewCommandKind::EvaluateScript;
      cmd.text = std::string_view(reinterpret_cast<const char *>(payload.data()), payload.size());
      return cmd;
    default:
      return std::nullopt;
  }
}

}  // namespace nve::webview::apple

@implementation NveAppleWebView (NveCxxBridge)

- (void)configureEventHost:(nullable NveAppleComponentHost *)host
                    nodeId:(uint32_t)nodeId
                 eventMask:(uint32_t)eventMask {
  if (host == nil || nodeId == 0u || eventMask == 0u) {
    [self configureEventMask:eventMask handler:nil];
    return;
  }
  __weak NveAppleComponentHost *weakHost = host;
  [self configureEventMask:eventMask
                   handler:^(uint32_t eventId, NSString *text) {
                     NveAppleComponentHost *strongHost = weakHost;
                     if (strongHost == nil) return;
                     NSData *utf8 = [text dataUsingEncoding:NSUTF8StringEncoding];
                     [strongHost dispatchTableEvent:eventId
                                           forTable:NVE_TABLE_WEB_VIEW_KEY
                                             nodeId:nodeId
                                              flags:NVE_EVENT_FLAG_UTF8_BYTES
                                            payload:nullptr
                                       payloadCount:0u
                                              bytes:utf8];
                   }];
}

- (void)applyWebViewProps:(const nve::webview::apple::WebViewProps &)props {
  [self applyUrlString:nve::apple::nsstring_from_utf8_or_empty(props.url)
      allowsBackForward:props.allows_back_forward ? YES : NO];
}

- (BOOL)dispatchWebViewCommand:(const nve::webview::apple::WebViewCommand &)cmd {
  return [self dispatchCommandKind:static_cast<NveAppleWebViewCommandKind>(cmd.kind)
                              text:nve::apple::nsstring_from_utf8_or_empty(cmd.text)];
}

@end

namespace nve::webview::apple {

namespace {

class WebViewTablePlugin final : public nve::apple::TablePlugin {
 public:
  uint64_t table_key() const noexcept override { return NVE_TABLE_WEB_VIEW_KEY; }

  void bind(const nve::host::SceneReader &scene) noexcept override {
    table_.bind(scene, NVE_TABLE_WEB_VIEW_DESC);
  }

  bool matches(uint32_t node_index) const noexcept override { return table_.has(node_index); }

  NvePlatformView *_Nullable create_view(const nve::apple::TablePluginContext &ctx) override {
    (void)ctx;
    return [NveAppleWebView makeDefaultWithFrame:CGRectZero];
  }

  void update_view(NvePlatformView *_Nonnull view, const nve::apple::TablePluginContext &ctx) override {
    if (![view isKindOfClass:[NveAppleWebView class]]) return;
    NveAppleWebView *webView = (NveAppleWebView *)view;
    const nve::host::RowRef row = table_.at(ctx.node_index);
    const uint32_t eventMask = row.events(NVE_TABLE_WEB_VIEW_EVENTS_WORD);
    [webView configureEventHost:ctx.host nodeId:ctx.node_id eventMask:eventMask];
    WebViewProps props{};
    props.url = row.str(NVE_TABLE_WEB_VIEW_URL, *ctx.scene);
    props.allows_back_forward = row.boolean(NVE_TABLE_WEB_VIEW_ALLOWS_BACK_FORWARD);
    [webView applyWebViewProps:props];
  }

  bool handle_command(NvePlatformView *_Nonnull view,
                      uint32_t op,
                      std::span<const uint8_t> payload,
                      const nve::apple::TablePluginContext &ctx) override {
    (void)ctx;
    if (![view isKindOfClass:[NveAppleWebView class]]) return false;
    const std::optional<WebViewCommand> cmd = decode_webview_command(op, payload);
    if (!cmd) return false;
    return [(NveAppleWebView *)view dispatchWebViewCommand:*cmd] ? true : false;
  }

  void destroy_view(NvePlatformView *_Nonnull view, uint32_t node_id) override {
    (void)node_id;
    if ([view isKindOfClass:[NveAppleWebView class]]) {
      [(NveAppleWebView *)view stopAndCleanup];
    }
  }

 private:
  nve::host::BoundTable table_;
};

}  // namespace

std::shared_ptr<nve::apple::TablePlugin> make_webview_table_plugin() {
  return std::make_shared<WebViewTablePlugin>();
}

}  // namespace nve::webview::apple

#endif
