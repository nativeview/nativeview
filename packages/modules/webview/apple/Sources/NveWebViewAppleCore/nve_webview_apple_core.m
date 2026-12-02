#import "nve_webview_apple_core_internal.h"

static inline unsigned char nve_wv_ascii_lower(unsigned char c) {
  return (c >= 'A' && c <= 'Z') ? (unsigned char)(c + ('a' - 'A')) : c;
}

static bool nve_wv_match_ci(const char *s, size_t n, const char *lit, bool exact) {
  const size_t lit_len = strlen(lit);
  if (exact ? (n != lit_len) : (n <= lit_len)) return false;
  for (size_t i = 0u; i < lit_len; ++i) {
    if (nve_wv_ascii_lower((unsigned char)s[i]) != nve_wv_ascii_lower((unsigned char)lit[i])) {
      return false;
    }
  }
  return true;
}

static bool nve_wv_has_valid_authority(const char *rest, size_t len) {
  size_t auth_len = 0u;
  while (auth_len < len && rest[auth_len] != '/' && rest[auth_len] != '?' &&
         rest[auth_len] != '#') {
    if (rest[auth_len] == ' ') return false;
    ++auth_len;
  }
  return auth_len > 0u;
}

bool nve_apple_webview_is_safe_url(const char * _Nullable url, size_t len) {
  if (url == NULL || len == 0u || len > (size_t)NVE_WEBVIEW_MAX_URL_BYTES) return false;
  size_t off = 0u;
  while (off < len && url[off] == ' ') ++off;
  const size_t n = len - off;
  if (n == 0u) return false;
  const char *s = url + off;
  for (size_t i = 0u; i < n; ++i) {
    const unsigned char c = (unsigned char)s[i];
    if (c < 0x20u || c == 0x7Fu) return false;
  }
  if (n >= 2u && s[0] == '/' && s[1] == '/') return false;
  if (nve_wv_match_ci(s, n, "https://", false)) {
    return nve_wv_has_valid_authority(s + 8u, n - 8u);
  }
  if (nve_wv_match_ci(s, n, "http://", false)) {
    return nve_wv_has_valid_authority(s + 7u, n - 7u);
  }
  return nve_wv_match_ci(s, n, "about:blank", true);
}

static size_t nve_wv_clamp_utf8_len(const char *bytes, size_t len, size_t max_bytes) {
  if (len <= max_bytes) return len;
  size_t end = max_bytes;
  while (end > 0u && ((unsigned char)bytes[end] & 0xC0u) == 0x80u) {
    --end;
  }
  return end;
}

NSString * _Nullable nve_wv_nsstring(const char * _Nullable utf8, size_t len) {
  if (len == 0u) return @"";
  if (utf8 == NULL) return nil;
  return [[NSString alloc] initWithBytes:utf8 length:len encoding:NSUTF8StringEncoding];
}

NSString * _Nullable nve_wv_trimmed_safe_url(const char * _Nullable utf8, size_t len) {
  if (!nve_apple_webview_is_safe_url(utf8, len)) return nil;
  size_t off = 0u;
  while (off < len && utf8[off] == ' ') ++off;
  return [[NSString alloc] initWithBytes:utf8 + off length:len - off encoding:NSUTF8StringEncoding];
}

NSString *nve_wv_stringify_js_result(id _Nullable result) {
  if (result == nil) return @"undefined";
  if (result == [NSNull null]) return @"null";
  if ([result isKindOfClass:[NSString class]]) return (NSString *)result;
  if ([result isKindOfClass:[NSNumber class]]) {
    NSNumber *num = (NSNumber *)result;
    if (CFGetTypeID((__bridge CFTypeRef)num) == CFBooleanGetTypeID()) {
      return num.boolValue ? @"true" : @"false";
    }
    return num.stringValue;
  }
  if ([NSJSONSerialization isValidJSONObject:result]) {
    NSData *json = [NSJSONSerialization dataWithJSONObject:result options:0 error:nil];
    if (json != nil) {
      NSString *str = [[NSString alloc] initWithData:json encoding:NSUTF8StringEncoding];
      if (str != nil) return str;
    }
  }
  return [result description] ?: @"";
}

@implementation NveWebViewEvalEntry
@end

@implementation NveWebViewAppleRegistryObj

- (instancetype)init {
  self = [super init];
  if (self) {
    _evalLock = [[NSLock alloc] init];
    memset(&_callbacks, 0, sizeof(_callbacks));
    _pendingEvals = [NSMutableDictionary dictionary];
    _cancelTombstones = [NSMutableArray array];
#if !TARGET_OS_TV && !TARGET_OS_WATCH
    _sessions = [NSMutableDictionary dictionary];
    _nextSessionId = 1u;
#endif
  }
  return self;
}

- (void)cancelPendingForSession:(uint32_t)sessionId {
  NSMutableArray<NveWebViewEvalEntry *> *toCancel = [NSMutableArray array];
  [self.evalLock lock];
  for (NSNumber *k in [self.pendingEvals allKeys]) {
    NveWebViewEvalEntry *entry = self.pendingEvals[k];
    if (entry.sessionId == sessionId) {
      [toCancel addObject:entry];
      [self.pendingEvals removeObjectForKey:k];
    }
  }
  [self.evalLock unlock];
  for (NveWebViewEvalEntry *entry in toCancel) {
    if (entry.doneFn != NULL) {
      entry.doneFn(entry.doneCtx, NVE_WEBVIEW_APPLE_CANCELLED, NULL, 0u);
    }
  }
}

- (void)cancelAllPending {
  NSArray<NveWebViewEvalEntry *> *toCancel = nil;
  [self.evalLock lock];
  toCancel = [self.pendingEvals allValues];
  [self.pendingEvals removeAllObjects];
  [self.cancelTombstones removeAllObjects];
  [self.evalLock unlock];
  for (NveWebViewEvalEntry *entry in toCancel) {
    if (entry.doneFn != NULL) {
      entry.doneFn(entry.doneCtx, NVE_WEBVIEW_APPLE_CANCELLED, NULL, 0u);
    }
  }
}

@end

#if !TARGET_OS_TV && !TARGET_OS_WATCH

@implementation NveWebViewAppleSession

- (BOOL)matchesSurfaceId:(uint32_t)sid reloadGen:(uint32_t)gen {
  if (sid == 0u || self.ownerSurfaceId == 0u) return YES;
  return self.ownerSurfaceId == sid && self.ownerReloadGen == gen;
}

- (void)teardown {
  if (self.cleanedUp) return;
  self.cleanedUp = YES;
  self.proxy.session = nil;
  self.proxy.registry = nil;
  if (self.contentController != nil) {
    [self.contentController removeScriptMessageHandlerForName:@"nve"];
    self.contentController = nil;
  }
  if (self.webView != nil) {
    self.webView.navigationDelegate = nil;
    [self.webView stopLoading];
    [self.webView removeFromSuperview];
    self.webView = nil;
  }
  self.mountedContainer = nil;
  self.proxy = nil;
}

- (void)dealloc {
  if (!self.cleanedUp) {
    self.proxy.session = nil;
    self.proxy.registry = nil;
    [self.contentController removeScriptMessageHandlerForName:@"nve"];
  }
}

@end

@implementation NveWebViewAppleProxy

- (void)webView:(WKWebView *)webView
    decidePolicyForNavigationAction:(WKNavigationAction *)navigationAction
                    decisionHandler:(void (^)(WKNavigationActionPolicy))decisionHandler {
  (void)webView;
  NSString *urlStr = navigationAction.request.URL.absoluteString ?: @"";
  NSData *utf8 = [urlStr dataUsingEncoding:NSUTF8StringEncoding];
  const bool allowed =
      utf8 != nil && nve_apple_webview_is_safe_url((const char *)utf8.bytes, utf8.length);
  decisionHandler(allowed ? WKNavigationActionPolicyAllow : WKNavigationActionPolicyCancel);
}

- (void)webView:(WKWebView *)webView didStartProvisionalNavigation:(null_unspecified WKNavigation *)navigation {
  (void)navigation;
  NveWebViewAppleSession *s = self.session;
  NveWebViewAppleRegistryObj *reg = self.registry;
  if (s == nil || reg == nil || s.cleanedUp || s.ownerSurfaceId == 0u) return;
  NveWebViewAppleEventCallbacks cb = reg.callbacks;
  if (cb.on_load_start == NULL) return;
  NSString *url = webView.URL.absoluteString ?: s.lastRequestedUrl ?: @"";
  NSData *utf8 = [url dataUsingEncoding:NSUTF8StringEncoding];
  cb.on_load_start(cb.ctx, s.ownerSurfaceId, s.ownerReloadGen, s.sessionId,
                   (const char *)utf8.bytes, utf8.length);
}

- (void)webView:(WKWebView *)webView didFinishNavigation:(null_unspecified WKNavigation *)navigation {
  (void)navigation;
  NveWebViewAppleSession *s = self.session;
  NveWebViewAppleRegistryObj *reg = self.registry;
  if (s == nil || reg == nil || s.cleanedUp || s.ownerSurfaceId == 0u) return;
  NveWebViewAppleEventCallbacks cb = reg.callbacks;
  if (cb.on_load_end == NULL) return;
  NSString *url = webView.URL.absoluteString ?: s.lastRequestedUrl ?: @"";
  NSData *utf8 = [url dataUsingEncoding:NSUTF8StringEncoding];
  const bool canBack = s.allowsBackForward && webView.canGoBack;
  const bool canFwd = s.allowsBackForward && webView.canGoForward;
  cb.on_load_end(cb.ctx, s.ownerSurfaceId, s.ownerReloadGen, s.sessionId,
                 (const char *)utf8.bytes, utf8.length, canBack, canFwd);
}

- (void)_emitError:(NSError *)error fallback:(NSString *)fallback {
  NveWebViewAppleSession *s = self.session;
  NveWebViewAppleRegistryObj *reg = self.registry;
  if (s == nil || reg == nil || s.cleanedUp || s.ownerSurfaceId == 0u) return;
  NveWebViewAppleEventCallbacks cb = reg.callbacks;
  if (cb.on_error == NULL) return;
  NSString *msg = error.localizedDescription ?: fallback;
  NSData *utf8 = [msg dataUsingEncoding:NSUTF8StringEncoding];
  cb.on_error(cb.ctx, s.ownerSurfaceId, s.ownerReloadGen, s.sessionId,
              (int32_t)error.code, (const char *)utf8.bytes, utf8.length);
}

- (void)webView:(WKWebView *)webView
    didFailProvisionalNavigation:(null_unspecified WKNavigation *)navigation
                       withError:(NSError *)error {
  (void)webView; (void)navigation;
  [self _emitError:error fallback:@"WebView provisional navigation failed"];
}

- (void)webView:(WKWebView *)webView
    didFailNavigation:(null_unspecified WKNavigation *)navigation
            withError:(NSError *)error {
  (void)webView; (void)navigation;
  [self _emitError:error fallback:@"WebView navigation failed"];
}

- (void)userContentController:(WKUserContentController *)userContentController
      didReceiveScriptMessage:(WKScriptMessage *)message {
  (void)userContentController;
  NveWebViewAppleSession *s = self.session;
  NveWebViewAppleRegistryObj *reg = self.registry;
  if (s == nil || reg == nil || s.cleanedUp || s.ownerSurfaceId == 0u) return;
  NveWebViewAppleEventCallbacks cb = reg.callbacks;
  if (cb.on_message == NULL) return;
  NSString *body = nve_wv_stringify_js_result(message.body);
  NSData *utf8 = [body dataUsingEncoding:NSUTF8StringEncoding];
  const char *bytes = (const char *)utf8.bytes;
  const size_t clamped =
      nve_wv_clamp_utf8_len(bytes ? bytes : "", utf8.length, (size_t)NVE_WEBVIEW_MAX_MESSAGE_BYTES);
  cb.on_message(cb.ctx, s.ownerSurfaceId, s.ownerReloadGen, s.sessionId, bytes, clamped);
}

@end

#endif

NveWebViewAppleRegistry *nve_webview_apple_registry_shared(void) {
  static NveWebViewAppleRegistry shared;
  static dispatch_once_t onceToken;
  dispatch_once(&onceToken, ^{
    NveWebViewAppleRegistryObj *obj = [[NveWebViewAppleRegistryObj alloc] init];
    shared.obj = (__bridge_retained void *)obj;
    atomic_init(&shared.refs, 1u);
    shared.is_shared = true;
  });
  return &shared;
}

NveWebViewAppleRegistry *nve_webview_apple_registry_create(void) {
  NveWebViewAppleRegistry *reg = (NveWebViewAppleRegistry *)calloc(1u, sizeof(NveWebViewAppleRegistry));
  NveWebViewAppleRegistryObj *obj = [[NveWebViewAppleRegistryObj alloc] init];
  reg->obj = (__bridge_retained void *)obj;
  atomic_init(&reg->refs, 1u);
  reg->is_shared = false;
  return reg;
}

void nve_webview_apple_registry_retain(NveWebViewAppleRegistry * _Nullable reg) {
  if (reg == NULL || reg->is_shared) return;
  atomic_fetch_add_explicit(&reg->refs, 1u, memory_order_relaxed);
}

static void nve_wv_teardown_registry_obj(NveWebViewAppleRegistryObj *obj) {
  [obj cancelAllPending];
  nve_wv_run_main_sync(^{
    NveWebViewAppleEventCallbacks empty;
    memset(&empty, 0, sizeof(empty));
    obj.callbacks = empty;
#if !TARGET_OS_TV && !TARGET_OS_WATCH
    for (NveWebViewAppleSession *s in [obj.sessions allValues]) {
      [s teardown];
    }
    [obj.sessions removeAllObjects];
#endif
  });
}

void nve_webview_apple_registry_release(NveWebViewAppleRegistry * _Nullable reg) {
  if (reg == NULL || reg->is_shared) return;
  if (atomic_fetch_sub_explicit(&reg->refs, 1u, memory_order_acq_rel) != 1u) return;
  NveWebViewAppleRegistryObj *obj = (__bridge_transfer NveWebViewAppleRegistryObj *)reg->obj;
  reg->obj = NULL;
  nve_wv_teardown_registry_obj(obj);
  free(reg);
}

void nve_webview_apple_registry_destroy(NveWebViewAppleRegistry * _Nullable reg) {
  if (reg == NULL || reg->is_shared) return;
  NveWebViewAppleRegistryObj *obj = nve_wv_reg_obj(reg);
  nve_wv_teardown_registry_obj(obj);
  nve_webview_apple_registry_release(reg);
}

void nve_webview_apple_set_event_callbacks(
    NveWebViewAppleRegistry *reg, NveWebViewAppleEventCallbacks callbacks) {
  NveWebViewAppleRegistryObj *obj = nve_wv_reg_obj(reg);
  nve_wv_run_main_sync(^{
    obj.callbacks = callbacks;
  });
}

void nve_webview_apple_clear_callbacks(
    NveWebViewAppleRegistry *reg, void * _Nullable expected_ctx) {
  NveWebViewAppleRegistryObj *obj = nve_wv_reg_obj(reg);
  nve_wv_run_main_sync(^{
    if (expected_ctx == NULL || obj.callbacks.ctx == expected_ctx) {
      NveWebViewAppleEventCallbacks empty;
      memset(&empty, 0, sizeof(empty));
      obj.callbacks = empty;
    }
  });
}

NveWebViewAppleCapabilities nve_webview_apple_capabilities(void) {
#if !TARGET_OS_TV && !TARGET_OS_WATCH
  NveWebViewAppleCapabilities caps = {true, true, true, true, true};
  return caps;
#else
  NveWebViewAppleCapabilities caps = {false, false, false, false, false};
  return caps;
#endif
}

int32_t nve_webview_apple_create_session(
    NveWebViewAppleRegistry *reg, uint32_t surface_id, uint32_t reload_gen,
    const char * _Nullable initial_url, size_t initial_url_len,
    bool allows_back_forward, bool javascript_enabled,
    const char * _Nullable user_agent, size_t user_agent_len, uint32_t *out_session_id) {
#if !TARGET_OS_TV && !TARGET_OS_WATCH
  NSString *trimmedUrl = nil;
  NSURL *nsUrl = nil;
  if (initial_url_len > 0u) {
    trimmedUrl = nve_wv_trimmed_safe_url(initial_url, initial_url_len);
    if (trimmedUrl == nil) return NVE_WEBVIEW_APPLE_INVALID_ARG;
    nsUrl = [NSURL URLWithString:trimmedUrl];
    if (nsUrl == nil) return NVE_WEBVIEW_APPLE_INVALID_ARG;
  }
  NSString *uaStr = nil;
  if (user_agent_len > 0u) {
    uaStr = nve_wv_nsstring(user_agent, user_agent_len);
    if (uaStr == nil) return NVE_WEBVIEW_APPLE_INVALID_ARG;
  }
  NveWebViewAppleRegistryObj *obj = nve_wv_reg_obj(reg);
  __block uint32_t createdId = 0u;
  nve_wv_run_main_sync(^{
    uint32_t sid = obj.nextSessionId;
    while (sid == 0u || obj.sessions[@(sid)] != nil) {
      sid = (sid == UINT32_MAX) ? 1u : (sid + 1u);
    }
    obj.nextSessionId = (sid == UINT32_MAX) ? 1u : (sid + 1u);

    WKWebViewConfiguration *cfg = [[WKWebViewConfiguration alloc] init];
    cfg.defaultWebpagePreferences.allowsContentJavaScript = javascript_enabled ? YES : NO;
    NveWebViewAppleProxy *proxy = [[NveWebViewAppleProxy alloc] init];
    [cfg.userContentController addScriptMessageHandler:proxy name:@"nve"];

    WKWebView *wv = [[WKWebView alloc] initWithFrame:CGRectZero configuration:cfg];
    wv.allowsBackForwardNavigationGestures = allows_back_forward ? YES : NO;
    if (uaStr != nil) wv.customUserAgent = uaStr;
    wv.navigationDelegate = proxy;

    NveWebViewAppleSession *session = [[NveWebViewAppleSession alloc] init];
    session.sessionId = sid;
    session.ownerSurfaceId = surface_id;
    session.ownerReloadGen = (surface_id == 0u) ? 0u : reload_gen;
    session.allowsBackForward = allows_back_forward ? YES : NO;
    session.javascriptEnabled = javascript_enabled ? YES : NO;
    session.webView = wv;
    session.contentController = cfg.userContentController;
    session.proxy = proxy;
    proxy.session = session;
    proxy.registry = obj;
    obj.sessions[@(sid)] = session;

    if (nsUrl != nil) {
      session.lastRequestedUrl = trimmedUrl;
      [wv loadRequest:[NSURLRequest requestWithURL:nsUrl]];
    }
    createdId = sid;
  });
  *out_session_id = createdId;
  return NVE_WEBVIEW_APPLE_OK;
#else
  (void)reg; (void)surface_id; (void)reload_gen; (void)initial_url; (void)initial_url_len;
  (void)allows_back_forward; (void)javascript_enabled; (void)user_agent; (void)user_agent_len;
  *out_session_id = 0u;
  return NVE_WEBVIEW_APPLE_UNSUPPORTED;
#endif
}

int32_t nve_webview_apple_close_session(
    NveWebViewAppleRegistry *reg, uint32_t surface_id, uint32_t reload_gen, uint32_t session_id) {
#if !TARGET_OS_TV && !TARGET_OS_WATCH
  NveWebViewAppleRegistryObj *obj = nve_wv_reg_obj(reg);
  __block int32_t status = NVE_WEBVIEW_APPLE_NOT_FOUND;
  nve_wv_run_main_sync(^{
    NveWebViewAppleSession *s = obj.sessions[@(session_id)];
    if (s != nil && [s matchesSurfaceId:surface_id reloadGen:reload_gen]) {
      [obj.sessions removeObjectForKey:@(session_id)];
      [s teardown];
      status = NVE_WEBVIEW_APPLE_OK;
    }
  });
  if (status == NVE_WEBVIEW_APPLE_OK) {
    [obj cancelPendingForSession:session_id];
  }
  return status;
#else
  (void)reg; (void)surface_id; (void)reload_gen; (void)session_id;
  return NVE_WEBVIEW_APPLE_UNSUPPORTED;
#endif
}

void nve_webview_apple_on_surface_teardown(
    NveWebViewAppleRegistry *reg, uint32_t surface_id, uint32_t reload_gen) {
#if !TARGET_OS_TV && !TARGET_OS_WATCH
  if (surface_id == 0u) return;
  NveWebViewAppleRegistryObj *obj = nve_wv_reg_obj(reg);
  NSMutableArray<NSNumber *> *closedIds = [NSMutableArray array];
  nve_wv_run_main_sync(^{
    for (NSNumber *key in [obj.sessions allKeys]) {
      NveWebViewAppleSession *s = obj.sessions[key];
      if (s.ownerSurfaceId == surface_id && s.ownerReloadGen == reload_gen) {
        [closedIds addObject:key];
        [obj.sessions removeObjectForKey:key];
        [s teardown];
      }
    }
  });
  for (NSNumber *sid in closedIds) {
    [obj cancelPendingForSession:sid.unsignedIntValue];
  }
#else
  (void)reg; (void)surface_id; (void)reload_gen;
#endif
}

size_t nve_webview_apple_session_count(NveWebViewAppleRegistry *reg) {
#if !TARGET_OS_TV && !TARGET_OS_WATCH
  NveWebViewAppleRegistryObj *obj = nve_wv_reg_obj(reg);
  __block size_t count = 0u;
  nve_wv_run_main_sync(^{
    count = obj.sessions.count;
  });
  return count;
#else
  (void)reg;
  return 0u;
#endif
}

#if !TARGET_OS_TV && !TARGET_OS_WATCH

bool nve_webview_apple_attach_view(
    NveWebViewAppleRegistry *reg, uint32_t session_id, id containerView, bool scrollEnabled) {
  if (session_id == 0u || containerView == nil || ![containerView isKindOfClass:[NveWvView class]]) {
    return false;
  }
  NveWvView *container = (NveWvView *)containerView;
  NveWebViewAppleRegistryObj *obj = nve_wv_reg_obj(reg);
  __block bool attached = false;
  nve_wv_run_main_sync(^{
    NveWebViewAppleSession *s = obj.sessions[@(session_id)];
    if (s == nil || s.cleanedUp || s.webView == nil) return;
    if (s.mountedContainer != nil && s.mountedContainer != container) return;
    s.mountedContainer = container;
    WKWebView *wv = s.webView;
    wv.frame = container.bounds;
#if TARGET_OS_IPHONE
    wv.autoresizingMask = UIViewAutoresizingFlexibleWidth | UIViewAutoresizingFlexibleHeight;
    wv.scrollView.scrollEnabled = scrollEnabled ? YES : NO;
#else
    (void)scrollEnabled;
    wv.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
#endif
    if (wv.superview != container) {
      [wv removeFromSuperview];
      [container addSubview:wv];
    }
    attached = true;
  });
  return attached;
}

void nve_webview_apple_detach_view(
    NveWebViewAppleRegistry *reg, uint32_t session_id, id containerView) {
  if (session_id == 0u || containerView == nil) return;
  NveWebViewAppleRegistryObj *obj = nve_wv_reg_obj(reg);
  nve_wv_run_main_sync(^{
    NveWebViewAppleSession *s = obj.sessions[@(session_id)];
    if (s == nil || s.mountedContainer != containerView) return;
    [s.webView removeFromSuperview];
    s.mountedContainer = nil;
  });
}

WKWebView * _Nullable nve_webview_apple_session_webview(
    NveWebViewAppleRegistry *reg, uint32_t session_id) {
  NveWebViewAppleRegistryObj *obj = nve_wv_reg_obj(reg);
  __block WKWebView *wv = nil;
  nve_wv_run_main_sync(^{
    NveWebViewAppleSession *s = obj.sessions[@(session_id)];
    if (s != nil && !s.cleanedUp) wv = s.webView;
  });
  return wv;
}

#endif
