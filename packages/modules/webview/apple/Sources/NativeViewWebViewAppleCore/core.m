#import "internal.h"
#import "proxy.h"

#include <CommonCrypto/CommonDigest.h>

static inline unsigned char nv_wv_ascii_lower(unsigned char c) {
  return (c >= 'A' && c <= 'Z') ? (unsigned char)(c + ('a' - 'A')) : c;
}

static bool nv_wv_match_ci(const char *s, size_t n, const char *lit, bool exact) {
  const size_t lit_len = strlen(lit);
  if (exact ? (n != lit_len) : (n <= lit_len)) return false;
  for (size_t i = 0u; i < lit_len; ++i) {
    if (nv_wv_ascii_lower((unsigned char)s[i]) != nv_wv_ascii_lower((unsigned char)lit[i])) {
      return false;
    }
  }
  return true;
}

static bool nv_wv_has_valid_authority(const char *rest, size_t len) {
  size_t auth_len = 0u;
  while (auth_len < len && rest[auth_len] != '/' && rest[auth_len] != '?' &&
         rest[auth_len] != '#') {
    if (rest[auth_len] == ' ') return false;
    ++auth_len;
  }
  return auth_len > 0u;
}

bool nv_apple_webview_is_safe_url(const char * _Nullable url, size_t len) {
  if (url == NULL || len == 0u || len > (size_t)NV_WEBVIEW_MAX_URL_BYTES) return false;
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
  if (nv_wv_match_ci(s, n, "https://", false)) {
    return nv_wv_has_valid_authority(s + 8u, n - 8u);
  }
  if (nv_wv_match_ci(s, n, "http://", false)) {
    return nv_wv_has_valid_authority(s + 7u, n - 7u);
  }
  return nv_wv_match_ci(s, n, "about:blank", true);
}

bool nv_apple_webview_is_valid_data_partition(const char * _Nullable partition, size_t len) {
  return nv_webview_is_valid_partition_part(partition, len);
}

#if !TARGET_OS_TV && !TARGET_OS_WATCH
static NSUUID *nv_wv_partition_uuid(const char *partition, size_t len) {
  static const char kDomainPrefix[] = "nv.webview.partition.v1:";
  CC_SHA256_CTX ctx;
  CC_SHA256_Init(&ctx);
  CC_SHA256_Update(&ctx, kDomainPrefix, (CC_LONG)(sizeof(kDomainPrefix) - 1u));
  CC_SHA256_Update(&ctx, partition, (CC_LONG)len);
  unsigned char digest[CC_SHA256_DIGEST_LENGTH];
  CC_SHA256_Final(digest, &ctx);
  // RFC 9562 version 8 (custom) / variant 1 UUID derived from SHA-256 bytes.
  unsigned char uuid_bytes[16];
  memcpy(uuid_bytes, digest, sizeof(uuid_bytes));
  uuid_bytes[6] = (unsigned char)((uuid_bytes[6] & 0x0Fu) | 0x80u);
  uuid_bytes[8] = (unsigned char)((uuid_bytes[8] & 0x3Fu) | 0x80u);
  return [[NSUUID alloc] initWithUUIDBytes:uuid_bytes];
}
#endif

static size_t nv_wv_clamp_utf8_len(const char *bytes, size_t len, size_t max_bytes) {
  if (len <= max_bytes) return len;
  size_t end = max_bytes;
  while (end > 0u && ((unsigned char)bytes[end] & 0xC0u) == 0x80u) {
    --end;
  }
  return end;
}


@implementation NvWebViewEvalEntry
@end

@implementation NvWebViewAppleRegistryObj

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
  NSMutableArray<NvWebViewEvalEntry *> *toCancel = [NSMutableArray array];
  [self.evalLock lock];
  for (NSNumber *k in [self.pendingEvals allKeys]) {
    NvWebViewEvalEntry *entry = self.pendingEvals[k];
    if (entry.sessionId == sessionId) {
      [toCancel addObject:entry];
      [self.pendingEvals removeObjectForKey:k];
    }
  }
  [self.evalLock unlock];
  for (NvWebViewEvalEntry *entry in toCancel) {
    if (entry.doneFn != NULL) {
      entry.doneFn(entry.doneCtx, NV_WEBVIEW_APPLE_CANCELLED, NULL, 0u);
    }
  }
}

- (void)cancelAllPending {
  NSArray<NvWebViewEvalEntry *> *toCancel = nil;
  [self.evalLock lock];
  toCancel = [self.pendingEvals allValues];
  [self.pendingEvals removeAllObjects];
  [self.cancelTombstones removeAllObjects];
  [self.evalLock unlock];
  for (NvWebViewEvalEntry *entry in toCancel) {
    if (entry.doneFn != NULL) {
      entry.doneFn(entry.doneCtx, NV_WEBVIEW_APPLE_CANCELLED, NULL, 0u);
    }
  }
}

@end

#if !TARGET_OS_TV && !TARGET_OS_WATCH

@implementation NvWebViewAppleSession

- (BOOL)matchesSurfaceId:(uint32_t)sid reloadGen:(uint32_t)gen {
  if (sid == 0u || self.ownerSurfaceId == 0u) return YES;
  return self.ownerSurfaceId == sid && self.ownerReloadGen == gen;
}

- (void)flushPendingLoad {
  if (self.cleanedUp || self.guestRulesPending || self.webView == nil) return;
  if (self.pendingHtml != nil) {
    NSString *html = self.pendingHtml;
    NSURL *base = self.pendingHtmlBaseUrl;
    self.pendingHtml = nil;
    self.pendingHtmlBaseUrl = nil;
    self.pendingUrl = nil;
    [self.webView loadHTMLString:html baseURL:base];
  } else if (self.pendingUrl != nil) {
    NSURL *url = self.pendingUrl;
    self.pendingUrl = nil;
    [self.webView loadRequest:[NSURLRequest requestWithURL:url]];
  }
}

- (void)teardown {
  if (self.cleanedUp) return;
  self.cleanedUp = YES;
  self.pendingUrl = nil;
  self.pendingHtml = nil;
  self.pendingHtmlBaseUrl = nil;
  self.proxy.session = nil;
  self.proxy.registry = nil;
  if (self.contentController != nil) {
    [self.contentController removeScriptMessageHandlerForName:@"nv"];
    self.contentController = nil;
  }
  if (self.webView != nil) {
    self.webView.navigationDelegate = nil;
    self.webView.UIDelegate = nil;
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
    [self.contentController removeScriptMessageHandlerForName:@"nv"];
  }
}

@end

@implementation NvWebViewAppleProxy
- (void)webView:(WKWebView *)webView
    requestMediaCapturePermissionForOrigin:(WKSecurityOrigin *)origin
    initiatedByFrame:(WKFrameInfo *)frame
    type:(WKMediaCaptureType)type
    decisionHandler:(void (^)(WKPermissionDecision))decisionHandler
    API_AVAILABLE(macos(12.0), ios(15.0)) {
  (void)webView; (void)origin; (void)frame; (void)type;
  decisionHandler(WKPermissionDecisionDeny);
}

- (void)webView:(WKWebView *)webView
    decidePolicyForNavigationAction:(WKNavigationAction *)navigationAction
                    decisionHandler:(void (^)(WKNavigationActionPolicy))decisionHandler {
  (void)webView;
  NvWebViewAppleSession *s = self.session;
  if (s != nil && s.guestRulesPending) {
    decisionHandler(WKNavigationActionPolicyCancel);
    return;
  }
  NSURL *reqUrl = navigationAction.request.URL;
  NSString *urlStr = reqUrl.absoluteString ?: @"";
  NSData *utf8 = [urlStr dataUsingEncoding:NSUTF8StringEncoding];
  bool allowed =
      utf8 != nil && nv_apple_webview_is_safe_url((const char *)utf8.bytes, utf8.length);
  if (allowed && s != nil && s.isGuestRoute) {
    allowed = nv_wv_is_allowed_guest_url(reqUrl, urlStr);
  }
  decisionHandler(allowed ? WKNavigationActionPolicyAllow : WKNavigationActionPolicyCancel);
}

- (void)webView:(WKWebView *)webView didStartProvisionalNavigation:(null_unspecified WKNavigation *)navigation {
  (void)navigation;
  NvWebViewAppleSession *s = self.session;
  NvWebViewAppleRegistryObj *reg = self.registry;
  if (s == nil || reg == nil || s.cleanedUp || s.ownerSurfaceId == 0u) return;
  NvWebViewAppleEventCallbacks cb = reg.callbacks;
  if (cb.on_load_start == NULL) return;
  NSString *url = webView.URL.absoluteString ?: s.lastRequestedUrl ?: @"";
  NSData *utf8 = [url dataUsingEncoding:NSUTF8StringEncoding];
  cb.on_load_start(cb.ctx, s.ownerSurfaceId, s.ownerReloadGen, s.sessionId,
                   (const char *)utf8.bytes, utf8.length);
}

- (void)webView:(WKWebView *)webView didFinishNavigation:(null_unspecified WKNavigation *)navigation {
  (void)navigation;
  NvWebViewAppleSession *s = self.session;
  NvWebViewAppleRegistryObj *reg = self.registry;
  if (s == nil || reg == nil || s.cleanedUp || s.ownerSurfaceId == 0u) return;
  NvWebViewAppleEventCallbacks cb = reg.callbacks;
  if (cb.on_load_end == NULL) return;
  NSString *url = webView.URL.absoluteString ?: s.lastRequestedUrl ?: @"";
  NSData *utf8 = [url dataUsingEncoding:NSUTF8StringEncoding];
  const bool canBack = s.allowsBackForward && webView.canGoBack;
  const bool canFwd = s.allowsBackForward && webView.canGoForward;
  cb.on_load_end(cb.ctx, s.ownerSurfaceId, s.ownerReloadGen, s.sessionId,
                 (const char *)utf8.bytes, utf8.length, canBack, canFwd);
}

- (void)_emitError:(NSError *)error fallback:(NSString *)fallback {
  NvWebViewAppleSession *s = self.session;
  NvWebViewAppleRegistryObj *reg = self.registry;
  if (s == nil || reg == nil || s.cleanedUp || s.ownerSurfaceId == 0u) return;
  NvWebViewAppleEventCallbacks cb = reg.callbacks;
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
  NvWebViewAppleSession *s = self.session;
  NvWebViewAppleRegistryObj *reg = self.registry;
  if (s == nil || reg == nil || s.cleanedUp || s.ownerSurfaceId == 0u) return;
  NvWebViewAppleEventCallbacks cb = reg.callbacks;
  if (cb.on_message == NULL) return;
  NSString *body = nv_wv_stringify_js_result(message.body);
  NSData *utf8 = [body dataUsingEncoding:NSUTF8StringEncoding];
  const char *bytes = (const char *)utf8.bytes;
  const size_t clamped =
      nv_wv_clamp_utf8_len(bytes ? bytes : "", utf8.length, (size_t)NV_WEBVIEW_MAX_MESSAGE_BYTES);
  cb.on_message(cb.ctx, s.ownerSurfaceId, s.ownerReloadGen, s.sessionId, bytes, clamped);
}

@end

#endif

NvWebViewAppleRegistry *nv_webview_apple_registry_shared(void) {
  static NvWebViewAppleRegistry shared;
  static dispatch_once_t onceToken;
  dispatch_once(&onceToken, ^{
    NvWebViewAppleRegistryObj *obj = [[NvWebViewAppleRegistryObj alloc] init];
    shared.obj = (__bridge_retained void *)obj;
    atomic_init(&shared.refs, 1u);
    shared.is_shared = true;
  });
  return &shared;
}

NvWebViewAppleRegistry *nv_webview_apple_registry_create(void) {
  NvWebViewAppleRegistry *reg = (NvWebViewAppleRegistry *)calloc(1u, sizeof(NvWebViewAppleRegistry));
  NvWebViewAppleRegistryObj *obj = [[NvWebViewAppleRegistryObj alloc] init];
  reg->obj = (__bridge_retained void *)obj;
  atomic_init(&reg->refs, 1u);
  reg->is_shared = false;
  return reg;
}

void nv_webview_apple_registry_retain(NvWebViewAppleRegistry * _Nullable reg) {
  if (reg == NULL || reg->is_shared) return;
  atomic_fetch_add_explicit(&reg->refs, 1u, memory_order_relaxed);
}

static void nv_wv_teardown_registry_obj(NvWebViewAppleRegistryObj *obj) {
  [obj cancelAllPending];
  nv_wv_run_main_sync(^{
    NvWebViewAppleEventCallbacks empty;
    memset(&empty, 0, sizeof(empty));
    obj.callbacks = empty;
#if !TARGET_OS_TV && !TARGET_OS_WATCH
    for (NvWebViewAppleSession *s in [obj.sessions allValues]) {
      [s teardown];
    }
    [obj.sessions removeAllObjects];
#endif
  });
}

void nv_webview_apple_registry_release(NvWebViewAppleRegistry * _Nullable reg) {
  if (reg == NULL || reg->is_shared) return;
  if (atomic_fetch_sub_explicit(&reg->refs, 1u, memory_order_acq_rel) != 1u) return;
  NvWebViewAppleRegistryObj *obj = (__bridge_transfer NvWebViewAppleRegistryObj *)reg->obj;
  reg->obj = NULL;
  nv_wv_teardown_registry_obj(obj);
  free(reg);
}

void nv_webview_apple_registry_destroy(NvWebViewAppleRegistry * _Nullable reg) {
  if (reg == NULL || reg->is_shared) return;
  NvWebViewAppleRegistryObj *obj = nv_wv_reg_obj(reg);
  nv_wv_teardown_registry_obj(obj);
  nv_webview_apple_registry_release(reg);
}

void nv_webview_apple_set_event_callbacks(
    NvWebViewAppleRegistry *reg, NvWebViewAppleEventCallbacks callbacks) {
  NvWebViewAppleRegistryObj *obj = nv_wv_reg_obj(reg);
  nv_wv_run_main_sync(^{
    obj.callbacks = callbacks;
  });
}

void nv_webview_apple_clear_callbacks(
    NvWebViewAppleRegistry *reg, void * _Nullable expected_ctx) {
  NvWebViewAppleRegistryObj *obj = nv_wv_reg_obj(reg);
  nv_wv_run_main_sync(^{
    if (expected_ctx == NULL || obj.callbacks.ctx == expected_ctx) {
      NvWebViewAppleEventCallbacks empty;
      memset(&empty, 0, sizeof(empty));
      obj.callbacks = empty;
    }
  });
}

NvWebViewAppleCapabilities nv_webview_apple_capabilities(void) {
#if !TARGET_OS_TV && !TARGET_OS_WATCH
  NvWebViewAppleCapabilities caps = {true, true, true, true, true};
  return caps;
#else
  NvWebViewAppleCapabilities caps = {false, false, false, false, false};
  return caps;
#endif
}

int32_t nv_webview_apple_create_session(
    NvWebViewAppleRegistry *reg, uint32_t surface_id, uint32_t reload_gen,
    const char * _Nullable initial_url, size_t initial_url_len,
    bool allows_back_forward, bool javascript_enabled,
    const char * _Nullable user_agent, size_t user_agent_len,
    bool has_data_partition, const char * _Nullable data_partition, size_t data_partition_len,
    bool ephemeral, uint32_t *out_session_id) {
#if !TARGET_OS_TV && !TARGET_OS_WATCH
  NSString *trimmedUrl = nil;
  NSURL *nsUrl = nil;
  if (initial_url_len > 0u) {
    trimmedUrl = nv_wv_trimmed_safe_url(initial_url, initial_url_len);
    if (trimmedUrl == nil) return NV_WEBVIEW_APPLE_INVALID_ARG;
    nsUrl = [NSURL URLWithString:trimmedUrl];
    if (nsUrl == nil) return NV_WEBVIEW_APPLE_INVALID_ARG;
  }
  NSString *uaStr = nil;
  if (user_agent_len > 0u) {
    uaStr = nv_wv_nsstring(user_agent, user_agent_len);
    if (uaStr == nil) return NV_WEBVIEW_APPLE_INVALID_ARG;
  }
  NSString *partitionStr = nil;
  NSUUID *partitionUuid = nil;
  NvWebViewProxyParts routeParts;
  memset(&routeParts, 0, sizeof(routeParts));
  bool hasRoute = false;
  if (has_data_partition) {
    if (!data_partition || data_partition_len > NV_WEBVIEW_MAX_DATA_PARTITION_BYTES) {
      return NV_WEBVIEW_APPLE_INVALID_ARG;
    }
    if (ephemeral && data_partition_len >= 7u && memcmp(data_partition, "http://", 7u) == 0) {
      if (!nv_webview_parse_proxy_uri(data_partition, data_partition_len, &routeParts)) {
        return NV_WEBVIEW_APPLE_INVALID_ARG;
      }
      hasRoute = true;
      partitionStr = nv_wv_nsstring(routeParts.partition, routeParts.partition_len);
      if (partitionStr == nil) return NV_WEBVIEW_APPLE_INVALID_ARG;
    } else {
      if (!nv_apple_webview_is_valid_data_partition(data_partition, data_partition_len)) {
        return NV_WEBVIEW_APPLE_INVALID_ARG;
      }
      partitionStr = nv_wv_nsstring(data_partition, data_partition_len);
      if (partitionStr == nil) return NV_WEBVIEW_APPLE_INVALID_ARG;
      partitionUuid = nv_wv_partition_uuid(data_partition, data_partition_len);
    }
  }
  if (hasRoute && nsUrl != nil && !nv_wv_is_allowed_guest_url(nsUrl, trimmedUrl)) {
    return NV_WEBVIEW_APPLE_INVALID_ARG;
  }
  NvWebViewAppleRegistryObj *obj = nv_wv_reg_obj(reg);
  __block uint32_t createdId = 0u;
  nv_wv_run_main_sync(^{
    uint32_t sid = obj.nextSessionId;
    while (sid == 0u || obj.sessions[@(sid)] != nil) {
      sid = (sid == UINT32_MAX) ? 1u : (sid + 1u);
    }
    obj.nextSessionId = (sid == UINT32_MAX) ? 1u : (sid + 1u);

    WKWebViewConfiguration *cfg = [[WKWebViewConfiguration alloc] init];
    if (ephemeral) {
      cfg.websiteDataStore = [WKWebsiteDataStore nonPersistentDataStore];
    } else if (partitionUuid != nil) {
      if (@available(iOS 17.0, macOS 14.0, visionOS 1.0, *)) {
        cfg.websiteDataStore = [WKWebsiteDataStore dataStoreForIdentifier:partitionUuid];
      } else {
        // Never fall back to defaultDataStore, which would leak cookies across partitions.
        cfg.websiteDataStore = [WKWebsiteDataStore nonPersistentDataStore];
      }
    }
    if (hasRoute && !nv_wv_install_proxy(cfg.websiteDataStore, &routeParts)) return;
    cfg.defaultWebpagePreferences.allowsContentJavaScript = javascript_enabled ? YES : NO;
    NvWebViewAppleProxy *proxy = [[NvWebViewAppleProxy alloc] init];
    [cfg.userContentController addScriptMessageHandler:proxy name:@"nv"];
    if (hasRoute) nv_wv_install_guest_scripts(cfg.userContentController, javascript_enabled);

    WKWebView *wv = [[WKWebView alloc] initWithFrame:CGRectZero configuration:cfg];
    wv.allowsBackForwardNavigationGestures = allows_back_forward ? YES : NO;
    if (uaStr != nil) wv.customUserAgent = uaStr;
    wv.navigationDelegate = proxy;
    if (hasRoute) wv.UIDelegate = proxy;

    NvWebViewAppleSession *session = [[NvWebViewAppleSession alloc] init];
    session.sessionId = sid;
    session.ownerSurfaceId = surface_id;
    session.ownerReloadGen = (surface_id == 0u) ? 0u : reload_gen;
    session.allowsBackForward = allows_back_forward ? YES : NO;
    session.javascriptEnabled = javascript_enabled ? YES : NO;
    session.ephemeral = ephemeral ? YES : NO;
    session.isGuestRoute = hasRoute ? YES : NO;
    session.dataPartition = partitionStr;
    session.webView = wv;
    session.contentController = cfg.userContentController;
    session.proxy = proxy;
    proxy.session = session;
    proxy.registry = obj;
    obj.sessions[@(sid)] = session;

    if (nsUrl != nil) {
      session.lastRequestedUrl = trimmedUrl;
      session.pendingUrl = nsUrl;
    }
    if (hasRoute) {
      nv_wv_attach_guest_content_rules(session);
    } else {
      [session flushPendingLoad];
    }
    createdId = sid;
  });
  if (createdId == 0u) {
    *out_session_id = 0u;
    return NV_WEBVIEW_APPLE_UNSUPPORTED;
  }
  *out_session_id = createdId;
  return NV_WEBVIEW_APPLE_OK;
#else
  (void)reg; (void)surface_id; (void)reload_gen; (void)initial_url; (void)initial_url_len;
  (void)allows_back_forward; (void)javascript_enabled; (void)user_agent; (void)user_agent_len;
  (void)has_data_partition; (void)data_partition; (void)data_partition_len; (void)ephemeral;
  *out_session_id = 0u;
  return NV_WEBVIEW_APPLE_UNSUPPORTED;
#endif
}

int32_t nv_webview_apple_close_session(
    NvWebViewAppleRegistry *reg, uint32_t surface_id, uint32_t reload_gen, uint32_t session_id) {
#if !TARGET_OS_TV && !TARGET_OS_WATCH
  NvWebViewAppleRegistryObj *obj = nv_wv_reg_obj(reg);
  __block int32_t status = NV_WEBVIEW_APPLE_NOT_FOUND;
  nv_wv_run_main_sync(^{
    NvWebViewAppleSession *s = obj.sessions[@(session_id)];
    if (s != nil && [s matchesSurfaceId:surface_id reloadGen:reload_gen]) {
      [obj.sessions removeObjectForKey:@(session_id)];
      [s teardown];
      status = NV_WEBVIEW_APPLE_OK;
    }
  });
  if (status == NV_WEBVIEW_APPLE_OK) {
    [obj cancelPendingForSession:session_id];
  }
  return status;
#else
  (void)reg; (void)surface_id; (void)reload_gen; (void)session_id;
  return NV_WEBVIEW_APPLE_UNSUPPORTED;
#endif
}

void nv_webview_apple_on_surface_teardown(
    NvWebViewAppleRegistry *reg, uint32_t surface_id, uint32_t reload_gen) {
#if !TARGET_OS_TV && !TARGET_OS_WATCH
  if (surface_id == 0u) return;
  NvWebViewAppleRegistryObj *obj = nv_wv_reg_obj(reg);
  NSMutableArray<NSNumber *> *closedIds = [NSMutableArray array];
  nv_wv_run_main_sync(^{
    for (NSNumber *key in [obj.sessions allKeys]) {
      NvWebViewAppleSession *s = obj.sessions[key];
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

size_t nv_webview_apple_session_count(NvWebViewAppleRegistry *reg) {
#if !TARGET_OS_TV && !TARGET_OS_WATCH
  NvWebViewAppleRegistryObj *obj = nv_wv_reg_obj(reg);
  __block size_t count = 0u;
  nv_wv_run_main_sync(^{
    count = obj.sessions.count;
  });
  return count;
#else
  (void)reg;
  return 0u;
#endif
}

#if !TARGET_OS_TV && !TARGET_OS_WATCH

bool nv_webview_apple_attach_view(
    NvWebViewAppleRegistry *reg, uint32_t session_id, id containerView, bool scrollEnabled) {
  if (session_id == 0u || containerView == nil || ![containerView isKindOfClass:[NvWvView class]]) {
    return false;
  }
  NvWvView *container = (NvWvView *)containerView;
  NvWebViewAppleRegistryObj *obj = nv_wv_reg_obj(reg);
  __block bool attached = false;
  nv_wv_run_main_sync(^{
    NvWebViewAppleSession *s = obj.sessions[@(session_id)];
    if (s == nil || s.cleanedUp || s.webView == nil) return;
    if (s.mountedContainer != nil && s.mountedContainer != container) {
      if (s.mountedContainer.window != nil) return;
      [s.webView removeFromSuperview];
      s.mountedContainer = nil;
    }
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

void nv_webview_apple_detach_view(
    NvWebViewAppleRegistry *reg, uint32_t session_id, id containerView) {
  if (session_id == 0u || containerView == nil) return;
  NvWebViewAppleRegistryObj *obj = nv_wv_reg_obj(reg);
  nv_wv_run_main_sync(^{
    NvWebViewAppleSession *s = obj.sessions[@(session_id)];
    if (s == nil || s.mountedContainer != containerView) return;
    [s.webView removeFromSuperview];
    s.mountedContainer = nil;
  });
}

WKWebView * _Nullable nv_webview_apple_session_webview(
    NvWebViewAppleRegistry *reg, uint32_t session_id) {
  NvWebViewAppleRegistryObj *obj = nv_wv_reg_obj(reg);
  __block WKWebView *wv = nil;
  nv_wv_run_main_sync(^{
    NvWebViewAppleSession *s = obj.sessions[@(session_id)];
    if (s != nil && !s.cleanedUp) wv = s.webView;
  });
  return wv;
}

#endif
