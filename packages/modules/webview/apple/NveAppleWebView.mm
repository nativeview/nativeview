#import "NveAppleWebView.h"

#if !TARGET_OS_TV && !TARGET_OS_WATCH

#import "NveAppleComponentHost.h"

#include <nve/host/bound_table.hpp>
#include <nve/webview/nve_webview_tables.generated.h>

#include <cctype>
#include <string>

namespace nve::webview::apple {

namespace {

constexpr uint32_t kWebViewEventLoadStart = 0u;
constexpr uint32_t kWebViewEventLoadEnd = 1u;
constexpr uint32_t kWebViewEventError = 2u;
constexpr uint32_t kWebViewEventMessage = 3u;

std::string normalize_url_for_scheme_check(std::string_view url) {
  std::string norm;
  norm.reserve(url.size());
  for (char ch : url) {
    const unsigned char u = static_cast<unsigned char>(ch);
    if (u <= 0x20u || u == 0x7Fu) continue;
    norm.push_back(static_cast<char>(std::tolower(u)));
  }
  return norm;
}

bool is_valid_utf8(std::span<const uint8_t> bytes) noexcept {
  size_t i = 0u;
  while (i < bytes.size()) {
    const uint8_t b0 = bytes[i];
    if (b0 < 0x80u) {
      ++i;
    } else if ((b0 & 0xE0u) == 0xC0u) {
      if (i + 1u >= bytes.size()) return false;
      const uint8_t b1 = bytes[i + 1u];
      if ((b1 & 0xC0u) != 0x80u) return false;
      const uint32_t cp = ((b0 & 0x1Fu) << 6u) | (b1 & 0x3Fu);
      if (cp < 0x80u) return false;
      i += 2u;
    } else if ((b0 & 0xF0u) == 0xE0u) {
      if (i + 2u >= bytes.size()) return false;
      const uint8_t b1 = bytes[i + 1u];
      const uint8_t b2 = bytes[i + 2u];
      if ((b1 & 0xC0u) != 0x80u || (b2 & 0xC0u) != 0x80u) return false;
      const uint32_t cp = ((b0 & 0x0Fu) << 12u) | ((b1 & 0x3Fu) << 6u) | (b2 & 0x3Fu);
      if (cp < 0x800u || (cp >= 0xD800u && cp <= 0xDFFFu)) return false;
      i += 3u;
    } else if ((b0 & 0xF8u) == 0xF0u) {
      if (i + 3u >= bytes.size()) return false;
      const uint8_t b1 = bytes[i + 1u];
      const uint8_t b2 = bytes[i + 2u];
      const uint8_t b3 = bytes[i + 3u];
      if ((b1 & 0xC0u) != 0x80u || (b2 & 0xC0u) != 0x80u || (b3 & 0xC0u) != 0x80u) return false;
      const uint32_t cp =
          ((b0 & 0x07u) << 18u) | ((b1 & 0x3Fu) << 12u) | ((b2 & 0x3Fu) << 6u) | (b3 & 0x3Fu);
      if (cp < 0x10000u || cp > 0x10FFFFu) return false;
      i += 4u;
    } else {
      return false;
    }
  }
  return true;
}

NSString *_Nonnull nsstring_from_sv(std::string_view sv) {
  if (sv.empty()) return @"";
  NSString *str = [[NSString alloc] initWithBytes:sv.data()
                                           length:sv.size()
                                         encoding:NSUTF8StringEncoding];
  return str ?: @"";
}

}  // namespace

bool is_safe_apple_webview_url(std::string_view url) noexcept {
  const std::string norm = normalize_url_for_scheme_check(url);
  if (norm.empty()) return false;
  return norm.starts_with("https://") || norm.starts_with("http://") || norm == "about:blank";
}

std::optional<WebViewCommand> decode_webview_command(uint32_t op,
                                                     std::span<const uint8_t> payload) noexcept {
  WebViewCommand cmd{};
  switch (op) {
    case static_cast<uint32_t>(WebViewCommandKind::Navigate):
      if (!is_valid_utf8(payload)) return std::nullopt;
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
      if (!is_valid_utf8(payload)) return std::nullopt;
      cmd.kind = WebViewCommandKind::EvaluateScript;
      cmd.text = std::string_view(reinterpret_cast<const char *>(payload.data()), payload.size());
      return cmd;
    default:
      return std::nullopt;
  }
}

}  // namespace nve::webview::apple

NS_ASSUME_NONNULL_BEGIN

@interface NveAppleWebView ()
@property (nonatomic, readwrite, copy, nullable) NSString *nveLastRequestedUrl;
@property (nonatomic, readwrite) BOOL nveAllowsBackForward;
@property (nonatomic, readwrite) uint32_t nveEventMask;
@property (nonatomic, readwrite) NSUInteger nveNavigationCount;
@property (nonatomic, readwrite) NSUInteger nveReloadCount;
@property (nonatomic, readwrite) NSUInteger nveGoBackCount;
@property (nonatomic, readwrite) NSUInteger nveGoForwardCount;
@property (nonatomic, readwrite, copy, nullable) NSString *nveLastEvaluatedScript;
- (void)_emitStringEvent:(uint32_t)eventId maskBit:(uint32_t)maskBit text:(nullable NSString *)text;
@end

/// Weak proxy breaking the `WKUserContentController -> handler -> WKWebView` retain cycle.
@interface NveAppleWebViewProxy : NSObject <WKNavigationDelegate, WKScriptMessageHandler>
@property (nonatomic, weak, nullable) NveAppleWebView *owner;
@end

@implementation NveAppleWebViewProxy

- (void)webView:(WKWebView *)webView
    decidePolicyForNavigationAction:(WKNavigationAction *)navigationAction
                    decisionHandler:(void (^)(WKNavigationActionPolicy))decisionHandler {
  (void)webView;
  NSString *urlStr = navigationAction.request.URL.absoluteString ?: @"";
  const bool allowed = nve::webview::apple::is_safe_apple_webview_url(urlStr.UTF8String ?: "");
  decisionHandler(allowed ? WKNavigationActionPolicyAllow : WKNavigationActionPolicyCancel);
}

- (void)webView:(WKWebView *)webView didStartProvisionalNavigation:(null_unspecified WKNavigation *)navigation {
  (void)navigation;
  [self.owner _emitStringEvent:nve::webview::apple::kWebViewEventLoadStart
                       maskBit:NVE_WEB_VIEW_EVENT_SET_LOAD_START
                          text:webView.URL.absoluteString ?: self.owner.nveLastRequestedUrl];
}

- (void)webView:(WKWebView *)webView didFinishNavigation:(null_unspecified WKNavigation *)navigation {
  (void)navigation;
  [self.owner _emitStringEvent:nve::webview::apple::kWebViewEventLoadEnd
                       maskBit:NVE_WEB_VIEW_EVENT_SET_LOAD_END
                          text:webView.URL.absoluteString ?: self.owner.nveLastRequestedUrl];
}

- (void)webView:(WKWebView *)webView
    didFailProvisionalNavigation:(null_unspecified WKNavigation *)navigation
                       withError:(NSError *)error {
  (void)webView;
  (void)navigation;
  [self.owner _emitStringEvent:nve::webview::apple::kWebViewEventError
                       maskBit:NVE_WEB_VIEW_EVENT_SET_ERROR
                          text:error.localizedDescription ?: @"WebView provisional navigation failed"];
}

- (void)webView:(WKWebView *)webView
    didFailNavigation:(null_unspecified WKNavigation *)navigation
            withError:(NSError *)error {
  (void)webView;
  (void)navigation;
  [self.owner _emitStringEvent:nve::webview::apple::kWebViewEventError
                       maskBit:NVE_WEB_VIEW_EVENT_SET_ERROR
                          text:error.localizedDescription ?: @"WebView navigation failed"];
}

- (void)userContentController:(WKUserContentController *)userContentController
      didReceiveScriptMessage:(WKScriptMessage *)message {
  (void)userContentController;
  NSString *bodyStr = nil;
  if ([message.body isKindOfClass:[NSString class]]) {
    bodyStr = (NSString *)message.body;
  } else if (message.body != nil) {
    bodyStr = [message.body description];
  }
  [self.owner _emitStringEvent:nve::webview::apple::kWebViewEventMessage
                       maskBit:NVE_WEB_VIEW_EVENT_SET_MESSAGE
                          text:bodyStr ?: @""];
}

@end

@implementation NveAppleWebView {
  __weak NveAppleComponentHost *_eventHost;
  uint32_t _nodeId;
  NveAppleWebViewProxy *_Nullable _proxy;
  BOOL _messageHandlerInstalled;
}

+ (instancetype)makeDefaultWithFrame:(CGRect)frame {
  WKWebViewConfiguration *cfg = [[WKWebViewConfiguration alloc] init];
  NveAppleWebViewProxy *proxy = [[NveAppleWebViewProxy alloc] init];
  [cfg.userContentController addScriptMessageHandler:proxy name:@"nve"];
  NveAppleWebView *view = [[self alloc] initWithFrame:frame configuration:cfg];
  proxy.owner = view;
  view->_proxy = proxy;
  view->_messageHandlerInstalled = YES;
  view.navigationDelegate = proxy;
  return view;
}

- (instancetype)initWithFrame:(CGRect)frame configuration:(WKWebViewConfiguration *)configuration {
  self = [super initWithFrame:frame configuration:configuration];
  if (self) {
    _nveAllowsBackForward = YES;
    self.allowsBackForwardNavigationGestures = YES;
  }
  return self;
}

- (void)dealloc {
  [self stopAndCleanup];
}

- (void)_emitStringEvent:(uint32_t)eventId maskBit:(uint32_t)maskBit text:(nullable NSString *)text {
  if ((_nveEventMask & maskBit) == 0u || _nodeId == 0u) return;
  NveAppleComponentHost *host = _eventHost;
  if (host == nil) return;
  NSData *utf8 = [(text ?: @"") dataUsingEncoding:NSUTF8StringEncoding];
  [host dispatchTableEvent:eventId
                  forTable:NVE_TABLE_WEB_VIEW_KEY
                    nodeId:_nodeId
                     flags:NVE_EVENT_FLAG_UTF8_BYTES
                   payload:nullptr
              payloadCount:0u
                     bytes:utf8];
}

- (void)configureEventHost:(nullable NveAppleComponentHost *)host
                    nodeId:(uint32_t)nodeId
                 eventMask:(uint32_t)eventMask {
  _eventHost = host;
  _nodeId = nodeId;
  _nveEventMask = eventMask;
}

- (BOOL)_loadSafeUrl:(std::string_view)url {
  if (!nve::webview::apple::is_safe_apple_webview_url(url)) {
    return NO;
  }
  NSString *nsStr = nve::webview::apple::nsstring_from_sv(url);
  NSURL *nsUrl = [NSURL URLWithString:nsStr];
  if (nsUrl == nil) return NO;
  _nveLastRequestedUrl = [nsStr copy];
  ++_nveNavigationCount;
  [self loadRequest:[NSURLRequest requestWithURL:nsUrl]];
  return YES;
}

- (void)applyWebViewProps:(const nve::webview::apple::WebViewProps &)props {
  _nveAllowsBackForward = props.allows_back_forward ? YES : NO;
  self.allowsBackForwardNavigationGestures = _nveAllowsBackForward;
  NSString *nextUrl = nve::webview::apple::nsstring_from_sv(props.url);
  if (_nveLastRequestedUrl == nil || ![_nveLastRequestedUrl isEqualToString:nextUrl]) {
    (void)[self _loadSafeUrl:props.url];
  }
}

- (BOOL)dispatchWebViewCommand:(const nve::webview::apple::WebViewCommand &)cmd {
  using Kind = nve::webview::apple::WebViewCommandKind;
  switch (cmd.kind) {
    case Kind::Navigate:
      return [self _loadSafeUrl:cmd.text];
    case Kind::Reload:
      ++_nveReloadCount;
      [self reload];
      return YES;
    case Kind::GoBack:
      if (!_nveAllowsBackForward) return NO;
      ++_nveGoBackCount;
      if (self.canGoBack) [self goBack];
      return YES;
    case Kind::GoForward:
      if (!_nveAllowsBackForward) return NO;
      ++_nveGoForwardCount;
      if (self.canGoForward) [self goForward];
      return YES;
    case Kind::EvaluateScript: {
      NSString *js = nve::webview::apple::nsstring_from_sv(cmd.text);
      _nveLastEvaluatedScript = [js copy];
      [self evaluateJavaScript:js completionHandler:nil];
      return YES;
    }
  }
  return NO;
}

- (void)stopAndCleanup {
  self.navigationDelegate = nil;
  if (_messageHandlerInstalled) {
    [self.configuration.userContentController removeScriptMessageHandlerForName:@"nve"];
    _messageHandlerInstalled = NO;
  }
  _proxy.owner = nil;
  _proxy = nil;
  _eventHost = nil;
  _nodeId = 0u;
  _nveEventMask = 0u;
  [self stopLoading];
}

@end

NS_ASSUME_NONNULL_END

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
