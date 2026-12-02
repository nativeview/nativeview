#import "nve_webview_apple_core.h"

#include <ctype.h>
#include <string.h>

#if !__has_feature(objc_arc)
#error "nve_webview_apple_core.m requires ARC (-fobjc-arc)"
#endif

static bool nve_wv_match_ci(const char *s, size_t n, const char *lit, bool exact) {
  const size_t lit_len = strlen(lit);
  if (exact ? (n != lit_len) : (n < lit_len)) return false;
  for (size_t i = 0u; i < lit_len; ++i) {
    if (tolower((unsigned char)s[i]) != tolower((unsigned char)lit[i])) return false;
  }
  return true;
}

bool nve_apple_webview_is_safe_url(const char * _Nullable url, size_t len) {
  if (url == NULL || len == 0u) return false;
  size_t off = 0u;
  while (off < len && url[off] == ' ') ++off;
  if (off == len) return false;
  const char *s = url + off;
  const size_t n = len - off;
  for (size_t i = 0u; i < n; ++i) {
    const unsigned char c = (unsigned char)s[i];
    if (c < 0x20u || c == 0x7Fu) return false;
  }
  return nve_wv_match_ci(s, n, "https://", false) ||
         nve_wv_match_ci(s, n, "http://", false) ||
         nve_wv_match_ci(s, n, "about:blank", true);
}

#if !TARGET_OS_TV && !TARGET_OS_WATCH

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
- (void)_emitEvent:(uint32_t)eventId maskBit:(uint32_t)maskBit text:(nullable NSString *)text;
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
  const char *utf8 = urlStr.UTF8String ?: "";
  const bool allowed = nve_apple_webview_is_safe_url(utf8, strlen(utf8));
  decisionHandler(allowed ? WKNavigationActionPolicyAllow : WKNavigationActionPolicyCancel);
}

- (void)webView:(WKWebView *)webView didStartProvisionalNavigation:(null_unspecified WKNavigation *)navigation {
  (void)navigation;
  [self.owner _emitEvent:NVE_APPLE_WEBVIEW_EVENT_LOAD_START
                 maskBit:NVE_APPLE_WEBVIEW_EVENT_MASK_LOAD_START
                    text:webView.URL.absoluteString ?: self.owner.nveLastRequestedUrl];
}

- (void)webView:(WKWebView *)webView didFinishNavigation:(null_unspecified WKNavigation *)navigation {
  (void)navigation;
  [self.owner _emitEvent:NVE_APPLE_WEBVIEW_EVENT_LOAD_END
                 maskBit:NVE_APPLE_WEBVIEW_EVENT_MASK_LOAD_END
                    text:webView.URL.absoluteString ?: self.owner.nveLastRequestedUrl];
}

- (void)webView:(WKWebView *)webView
    didFailProvisionalNavigation:(null_unspecified WKNavigation *)navigation
                       withError:(NSError *)error {
  (void)webView;
  (void)navigation;
  [self.owner _emitEvent:NVE_APPLE_WEBVIEW_EVENT_ERROR
                 maskBit:NVE_APPLE_WEBVIEW_EVENT_MASK_ERROR
                    text:error.localizedDescription ?: @"WebView provisional navigation failed"];
}

- (void)webView:(WKWebView *)webView
    didFailNavigation:(null_unspecified WKNavigation *)navigation
            withError:(NSError *)error {
  (void)webView;
  (void)navigation;
  [self.owner _emitEvent:NVE_APPLE_WEBVIEW_EVENT_ERROR
                 maskBit:NVE_APPLE_WEBVIEW_EVENT_MASK_ERROR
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
  [self.owner _emitEvent:NVE_APPLE_WEBVIEW_EVENT_MESSAGE
                 maskBit:NVE_APPLE_WEBVIEW_EVENT_MASK_MESSAGE
                    text:bodyStr ?: @""];
}

@end

@implementation NveAppleWebView {
  NveAppleWebViewEventHandler _Nullable _eventHandler;
  NveAppleWebViewProxy *_Nullable _proxy;
  WKUserContentController *_Nullable _contentController;
  NSString *_Nullable _lastPropUrl;
  BOOL _messageHandlerInstalled;
  BOOL _cleanedUp;
}

+ (instancetype)makeDefaultWithFrame:(CGRect)frame {
  WKWebViewConfiguration *cfg = [[WKWebViewConfiguration alloc] init];
  NveAppleWebViewProxy *proxy = [[NveAppleWebViewProxy alloc] init];
  [cfg.userContentController addScriptMessageHandler:proxy name:@"nve"];
  NveAppleWebView *view = [[self alloc] initWithFrame:frame configuration:cfg];
  proxy.owner = view;
  view->_proxy = proxy;
  view->_contentController = cfg.userContentController;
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
  [self _teardownWithStopLoading:NO];
}

- (void)_emitEvent:(uint32_t)eventId maskBit:(uint32_t)maskBit text:(nullable NSString *)text {
  if ((_nveEventMask & maskBit) == 0u) return;
  NveAppleWebViewEventHandler handler = _eventHandler;
  if (handler == nil) return;
  handler(eventId, text ?: @"");
}

- (void)configureEventMask:(uint32_t)eventMask handler:(nullable NveAppleWebViewEventHandler)handler {
  _nveEventMask = eventMask;
  _eventHandler = [handler copy];
}

- (BOOL)_loadSafeUrlString:(nullable NSString *)raw {
  NSString *str = raw ?: @"";
  NSData *utf8Data = [str dataUsingEncoding:NSUTF8StringEncoding];
  if (utf8Data == nil || utf8Data.length == 0u) return NO;
  const char *bytes = (const char *)utf8Data.bytes;
  size_t len = utf8Data.length;
  size_t off = 0u;
  while (off < len && bytes[off] == ' ') ++off;
  if (!nve_apple_webview_is_safe_url(bytes + off, len - off)) return NO;
  NSString *trimmed = off == 0u ? str : [[NSString alloc] initWithBytes:bytes + off length:len - off encoding:NSUTF8StringEncoding];
  if (trimmed == nil) return NO;
  NSURL *nsUrl = [NSURL URLWithString:trimmed];
  if (nsUrl == nil) return NO;
  NSString *scheme = nsUrl.scheme;
  const BOOL schemeOk =
      (scheme != nil &&
       ([scheme caseInsensitiveCompare:@"https"] == NSOrderedSame ||
        [scheme caseInsensitiveCompare:@"http"] == NSOrderedSame ||
        ([scheme caseInsensitiveCompare:@"about"] == NSOrderedSame &&
         [nsUrl.resourceSpecifier caseInsensitiveCompare:@"blank"] == NSOrderedSame)));
  if (!schemeOk) return NO;
  _nveLastRequestedUrl = [trimmed copy];
  ++_nveNavigationCount;
  [self loadRequest:[NSURLRequest requestWithURL:nsUrl]];
  return YES;
}

- (void)applyUrlString:(NSString *)url allowsBackForward:(BOOL)allowsBackForward {
  _nveAllowsBackForward = allowsBackForward ? YES : NO;
  self.allowsBackForwardNavigationGestures = _nveAllowsBackForward;
  NSString *nextUrl = url ?: @"";
  if (_lastPropUrl == nil || ![_lastPropUrl isEqualToString:nextUrl]) {
    _lastPropUrl = [nextUrl copy];
    (void)[self _loadSafeUrlString:nextUrl];
  }
}

- (BOOL)dispatchCommandKind:(NveAppleWebViewCommandKind)kind text:(nullable NSString *)text {
  switch (kind) {
    case NVE_APPLE_WEBVIEW_CMD_NAVIGATE:
      return [self _loadSafeUrlString:text];
    case NVE_APPLE_WEBVIEW_CMD_RELOAD:
      ++_nveReloadCount;
      [self reload];
      return YES;
    case NVE_APPLE_WEBVIEW_CMD_GO_BACK:
      if (!_nveAllowsBackForward) return NO;
      ++_nveGoBackCount;
      if (self.canGoBack) [self goBack];
      return YES;
    case NVE_APPLE_WEBVIEW_CMD_GO_FORWARD:
      if (!_nveAllowsBackForward) return NO;
      ++_nveGoForwardCount;
      if (self.canGoForward) [self goForward];
      return YES;
    case NVE_APPLE_WEBVIEW_CMD_EVALUATE_SCRIPT: {
      NSString *js = text ?: @"";
      _nveLastEvaluatedScript = [js copy];
      [self evaluateJavaScript:js completionHandler:nil];
      return YES;
    }
  }
  return NO;
}

- (void)_teardownWithStopLoading:(BOOL)shouldStopLoading {
  if (_cleanedUp) return;
  _cleanedUp = YES;
  _proxy.owner = nil;
  if (_messageHandlerInstalled) {
    [_contentController removeScriptMessageHandlerForName:@"nve"];
    _messageHandlerInstalled = NO;
  }
  if (shouldStopLoading) {
    self.navigationDelegate = nil;
    [self stopLoading];
  }
  _contentController = nil;
  _proxy = nil;
  _eventHandler = nil;
  _nveEventMask = 0u;
}

- (void)stopAndCleanup {
  [self _teardownWithStopLoading:YES];
}

@end

NS_ASSUME_NONNULL_END

#endif
