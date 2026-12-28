#import "internal.h"
#include "../../../cxx/include/nv/webview/proxy_c.h"

bool nv_wv_is_allowed_guest_url(NSURL * _Nullable url, NSString * _Nullable url_str) {
  if (url_str != nil && [url_str caseInsensitiveCompare:@"about:blank"] == NSOrderedSame) {
    return true;
  }
  NSString *host = url.host ?: @"";
  NSData *hostUtf8 = [host dataUsingEncoding:NSUTF8StringEncoding];
  return hostUtf8 != nil &&
         nv_webview_is_guest_allowed_hostname((const char *)hostUtf8.bytes, hostUtf8.length);
}

NSString * _Nullable nv_wv_nsstring(const char * _Nullable utf8, size_t len) {
  if (len == 0u) return @"";
  if (utf8 == NULL) return nil;
  return [[NSString alloc] initWithBytes:utf8 length:len encoding:NSUTF8StringEncoding];
}

NSString * _Nullable nv_wv_trimmed_safe_url(const char * _Nullable utf8, size_t len) {
  if (!nv_apple_webview_is_safe_url(utf8, len)) return nil;
  size_t off = 0u;
  while (off < len && utf8[off] == ' ') ++off;
  return [[NSString alloc] initWithBytes:utf8 + off length:len - off encoding:NSUTF8StringEncoding];
}

NSString *nv_wv_stringify_js_result(id _Nullable result) {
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

int32_t nv_webview_apple_navigate(
    NvWebViewAppleRegistry *reg, uint32_t surface_id, uint32_t reload_gen,
    uint32_t session_id, const char * _Nullable url, size_t url_len) {
#if !TARGET_OS_TV && !TARGET_OS_WATCH
  NSString *trimmed = nv_wv_trimmed_safe_url(url, url_len);
  if (trimmed == nil) return NV_WEBVIEW_APPLE_INVALID_ARG;
  NSURL *nsUrl = [NSURL URLWithString:trimmed];
  if (nsUrl == nil) return NV_WEBVIEW_APPLE_INVALID_ARG;
  NvWebViewAppleRegistryObj *obj = nv_wv_reg_obj(reg);
  __block int32_t status = NV_WEBVIEW_APPLE_NOT_FOUND;
  nv_wv_run_main_sync(^{
    NvWebViewAppleSession *s = obj.sessions[@(session_id)];
    if (s != nil && [s matchesSurfaceId:surface_id reloadGen:reload_gen]) {
      if (s.isGuestRoute && !nv_wv_is_allowed_guest_url(nsUrl, trimmed)) {
        status = NV_WEBVIEW_APPLE_INVALID_ARG;
        return;
      }
      s.lastRequestedUrl = trimmed;
      s.pendingHtml = nil;
      s.pendingHtmlBaseUrl = nil;
      s.pendingUrl = nsUrl;
      [s flushPendingLoad];
      status = NV_WEBVIEW_APPLE_OK;
    }
  });
  return status;
#else
  (void)reg; (void)surface_id; (void)reload_gen; (void)session_id; (void)url; (void)url_len;
  return NV_WEBVIEW_APPLE_UNSUPPORTED;
#endif
}

int32_t nv_webview_apple_load_html(
    NvWebViewAppleRegistry *reg, uint32_t surface_id, uint32_t reload_gen,
    uint32_t session_id, const char * _Nullable html, size_t html_len,
    const char * _Nullable base_url, size_t base_url_len) {
#if !TARGET_OS_TV && !TARGET_OS_WATCH
  NSString *htmlStr = nv_wv_nsstring(html, html_len);
  if (htmlStr == nil) return NV_WEBVIEW_APPLE_INVALID_ARG;
  NSString *trimmedBase = nil;
  NSURL *nsBase = nil;
  if (base_url_len > 0u) {
    trimmedBase = nv_wv_trimmed_safe_url(base_url, base_url_len);
    if (trimmedBase == nil) return NV_WEBVIEW_APPLE_INVALID_ARG;
    nsBase = [NSURL URLWithString:trimmedBase];
    if (nsBase == nil) return NV_WEBVIEW_APPLE_INVALID_ARG;
  }
  NvWebViewAppleRegistryObj *obj = nv_wv_reg_obj(reg);
  __block int32_t status = NV_WEBVIEW_APPLE_NOT_FOUND;
  nv_wv_run_main_sync(^{
    NvWebViewAppleSession *s = obj.sessions[@(session_id)];
    if (s != nil && [s matchesSurfaceId:surface_id reloadGen:reload_gen]) {
      if (s.isGuestRoute && nsBase != nil && !nv_wv_is_allowed_guest_url(nsBase, trimmedBase)) {
        status = NV_WEBVIEW_APPLE_INVALID_ARG;
        return;
      }
      s.lastRequestedUrl = trimmedBase ?: @"about:blank";
      s.pendingUrl = nil;
      s.pendingHtml = htmlStr;
      s.pendingHtmlBaseUrl = nsBase;
      [s flushPendingLoad];
      status = NV_WEBVIEW_APPLE_OK;
    }
  });
  return status;
#else
  (void)reg; (void)surface_id; (void)reload_gen; (void)session_id;
  (void)html; (void)html_len; (void)base_url; (void)base_url_len;
  return NV_WEBVIEW_APPLE_UNSUPPORTED;
#endif
}

int32_t nv_webview_apple_reload(
    NvWebViewAppleRegistry *reg, uint32_t surface_id, uint32_t reload_gen, uint32_t session_id) {
#if !TARGET_OS_TV && !TARGET_OS_WATCH
  NvWebViewAppleRegistryObj *obj = nv_wv_reg_obj(reg);
  __block int32_t status = NV_WEBVIEW_APPLE_NOT_FOUND;
  nv_wv_run_main_sync(^{
    NvWebViewAppleSession *s = obj.sessions[@(session_id)];
    if (s != nil && [s matchesSurfaceId:surface_id reloadGen:reload_gen]) {
      if (!s.guestRulesPending) [s.webView reload];
      status = NV_WEBVIEW_APPLE_OK;
    }
  });
  return status;
#else
  (void)reg; (void)surface_id; (void)reload_gen; (void)session_id;
  return NV_WEBVIEW_APPLE_UNSUPPORTED;
#endif
}

int32_t nv_webview_apple_stop_loading(
    NvWebViewAppleRegistry *reg, uint32_t surface_id, uint32_t reload_gen, uint32_t session_id) {
#if !TARGET_OS_TV && !TARGET_OS_WATCH
  NvWebViewAppleRegistryObj *obj = nv_wv_reg_obj(reg);
  __block int32_t status = NV_WEBVIEW_APPLE_NOT_FOUND;
  nv_wv_run_main_sync(^{
    NvWebViewAppleSession *s = obj.sessions[@(session_id)];
    if (s != nil && [s matchesSurfaceId:surface_id reloadGen:reload_gen]) {
      [s.webView stopLoading];
      status = NV_WEBVIEW_APPLE_OK;
    }
  });
  return status;
#else
  (void)reg; (void)surface_id; (void)reload_gen; (void)session_id;
  return NV_WEBVIEW_APPLE_UNSUPPORTED;
#endif
}

int32_t nv_webview_apple_go_back(
    NvWebViewAppleRegistry *reg, uint32_t surface_id, uint32_t reload_gen, uint32_t session_id) {
#if !TARGET_OS_TV && !TARGET_OS_WATCH
  NvWebViewAppleRegistryObj *obj = nv_wv_reg_obj(reg);
  __block int32_t status = NV_WEBVIEW_APPLE_NOT_FOUND;
  nv_wv_run_main_sync(^{
    NvWebViewAppleSession *s = obj.sessions[@(session_id)];
    if (s != nil && [s matchesSurfaceId:surface_id reloadGen:reload_gen]) {
      if (!s.allowsBackForward) {
        status = NV_WEBVIEW_APPLE_PERMISSION_DENIED;
      } else {
        if (s.webView.canGoBack) [s.webView goBack];
        status = NV_WEBVIEW_APPLE_OK;
      }
    }
  });
  return status;
#else
  (void)reg; (void)surface_id; (void)reload_gen; (void)session_id;
  return NV_WEBVIEW_APPLE_UNSUPPORTED;
#endif
}

int32_t nv_webview_apple_go_forward(
    NvWebViewAppleRegistry *reg, uint32_t surface_id, uint32_t reload_gen, uint32_t session_id) {
#if !TARGET_OS_TV && !TARGET_OS_WATCH
  NvWebViewAppleRegistryObj *obj = nv_wv_reg_obj(reg);
  __block int32_t status = NV_WEBVIEW_APPLE_NOT_FOUND;
  nv_wv_run_main_sync(^{
    NvWebViewAppleSession *s = obj.sessions[@(session_id)];
    if (s != nil && [s matchesSurfaceId:surface_id reloadGen:reload_gen]) {
      if (!s.allowsBackForward) {
        status = NV_WEBVIEW_APPLE_PERMISSION_DENIED;
      } else {
        if (s.webView.canGoForward) [s.webView goForward];
        status = NV_WEBVIEW_APPLE_OK;
      }
    }
  });
  return status;
#else
  (void)reg; (void)surface_id; (void)reload_gen; (void)session_id;
  return NV_WEBVIEW_APPLE_UNSUPPORTED;
#endif
}

int32_t nv_webview_apple_set_allows_back_forward(
    NvWebViewAppleRegistry *reg, uint32_t surface_id, uint32_t reload_gen,
    uint32_t session_id, bool enabled) {
#if !TARGET_OS_TV && !TARGET_OS_WATCH
  NvWebViewAppleRegistryObj *obj = nv_wv_reg_obj(reg);
  __block int32_t status = NV_WEBVIEW_APPLE_NOT_FOUND;
  nv_wv_run_main_sync(^{
    NvWebViewAppleSession *s = obj.sessions[@(session_id)];
    if (s != nil && [s matchesSurfaceId:surface_id reloadGen:reload_gen]) {
      s.allowsBackForward = enabled ? YES : NO;
      s.webView.allowsBackForwardNavigationGestures = s.allowsBackForward;
      status = NV_WEBVIEW_APPLE_OK;
    }
  });
  return status;
#else
  (void)reg; (void)surface_id; (void)reload_gen; (void)session_id; (void)enabled;
  return NV_WEBVIEW_APPLE_UNSUPPORTED;
#endif
}

int32_t nv_webview_apple_navigation_state(
    NvWebViewAppleRegistry *reg, uint32_t surface_id, uint32_t reload_gen,
    uint32_t session_id, NvWebViewAppleNavState *out_state) {
#if !TARGET_OS_TV && !TARGET_OS_WATCH
  NvWebViewAppleRegistryObj *obj = nv_wv_reg_obj(reg);
  __block int32_t status = NV_WEBVIEW_APPLE_NOT_FOUND;
  __block NvWebViewAppleNavState st = {0u, false, false, false, false};
  nv_wv_run_main_sync(^{
    NvWebViewAppleSession *s = obj.sessions[@(session_id)];
    if (s != nil && [s matchesSurfaceId:surface_id reloadGen:reload_gen]) {
      double p = s.webView.estimatedProgress;
      if (isnan(p) || p < 0.0) p = 0.0;
      if (p > 1.0) p = 1.0;
      st.progress_bps = (uint32_t)llround(p * 10000.0);
      st.can_go_back = s.allowsBackForward && s.webView.canGoBack;
      st.can_go_forward = s.allowsBackForward && s.webView.canGoForward;
      st.is_loading = s.webView.isLoading ? true : false;
      st.attached = (s.mountedContainer != nil);
      status = NV_WEBVIEW_APPLE_OK;
    }
  });
  *out_state = st;
  return status;
#else
  (void)reg; (void)surface_id; (void)reload_gen; (void)session_id;
  memset(out_state, 0, sizeof(*out_state));
  return NV_WEBVIEW_APPLE_UNSUPPORTED;
#endif
}

int32_t nv_webview_apple_current_url(
    NvWebViewAppleRegistry *reg, uint32_t surface_id, uint32_t reload_gen,
    uint32_t session_id, NvWebViewAppleBytesFn sink, void * _Nullable sink_ctx) {
#if !TARGET_OS_TV && !TARGET_OS_WATCH
  NvWebViewAppleRegistryObj *obj = nv_wv_reg_obj(reg);
  __block int32_t status = NV_WEBVIEW_APPLE_NOT_FOUND;
  __block NSString *url = nil;
  nv_wv_run_main_sync(^{
    NvWebViewAppleSession *s = obj.sessions[@(session_id)];
    if (s != nil && [s matchesSurfaceId:surface_id reloadGen:reload_gen]) {
      NSString *live = s.webView.URL.absoluteString;
      url = (live.length > 0u) ? live : (s.lastRequestedUrl ?: @"");
      status = NV_WEBVIEW_APPLE_OK;
    }
  });
  if (status == NV_WEBVIEW_APPLE_OK) {
    NSData *utf8 = [url dataUsingEncoding:NSUTF8StringEncoding];
    sink(sink_ctx, (const char *)utf8.bytes, utf8.length);
  }
  return status;
#else
  (void)reg; (void)surface_id; (void)reload_gen; (void)session_id; (void)sink; (void)sink_ctx;
  return NV_WEBVIEW_APPLE_UNSUPPORTED;
#endif
}

int32_t nv_webview_apple_post_message(
    NvWebViewAppleRegistry *reg, uint32_t surface_id, uint32_t reload_gen,
    uint32_t session_id, const char * _Nullable message, size_t message_len) {
#if !TARGET_OS_TV && !TARGET_OS_WATCH
  if (message_len > (size_t)NV_WEBVIEW_MAX_MESSAGE_BYTES) {
    return NV_WEBVIEW_APPLE_INVALID_ARG;
  }
  NSString *msgStr = nv_wv_nsstring(message, message_len);
  if (msgStr == nil) return NV_WEBVIEW_APPLE_INVALID_ARG;
  NSData *jsonArr = [NSJSONSerialization dataWithJSONObject:@[msgStr] options:0 error:nil];
  if (jsonArr == nil || jsonArr.length < 2u) return NV_WEBVIEW_APPLE_INTERNAL;
  NSString *jsonLit = [[NSString alloc] initWithBytes:((const char *)jsonArr.bytes) + 1u
                                               length:jsonArr.length - 2u
                                             encoding:NSUTF8StringEncoding];
  if (jsonLit == nil) return NV_WEBVIEW_APPLE_INTERNAL;
  NSString *js = [NSString stringWithFormat:
      @"window.dispatchEvent(new MessageEvent('message',{data:%@}));", jsonLit];

  NvWebViewAppleRegistryObj *obj = nv_wv_reg_obj(reg);
  __block int32_t status = NV_WEBVIEW_APPLE_NOT_FOUND;
  nv_wv_run_main_sync(^{
    NvWebViewAppleSession *s = obj.sessions[@(session_id)];
    if (s != nil && [s matchesSurfaceId:surface_id reloadGen:reload_gen]) {
      if (!s.javascriptEnabled) {
        status = NV_WEBVIEW_APPLE_PERMISSION_DENIED;
      } else {
        [s.webView evaluateJavaScript:js completionHandler:nil];
        status = NV_WEBVIEW_APPLE_OK;
      }
    }
  });
  return status;
#else
  (void)reg; (void)surface_id; (void)reload_gen; (void)session_id; (void)message; (void)message_len;
  return NV_WEBVIEW_APPLE_UNSUPPORTED;
#endif
}

void nv_webview_apple_evaluate_script(
    NvWebViewAppleRegistry *reg, uint32_t surface_id, uint32_t reload_gen,
    uint64_t request_id, uint32_t session_id, const char * _Nullable script, size_t script_len,
    NvWebViewAppleEvalDoneFn done_fn, void * _Nullable done_ctx) {
#if !TARGET_OS_TV && !TARGET_OS_WATCH
  NSString *js = nv_wv_nsstring(script, script_len);
  if (js == nil) {
    done_fn(done_ctx, NV_WEBVIEW_APPLE_INVALID_ARG, NULL, 0u);
    return;
  }
  NvWebViewAppleRegistryObj *obj = nv_wv_reg_obj(reg);
  NSNumber *reqKey = @(request_id);
  [obj.evalLock lock];
  NSUInteger tombIdx = [obj.cancelTombstones indexOfObject:reqKey];
  if (tombIdx != NSNotFound) {
    [obj.cancelTombstones removeObjectAtIndex:tombIdx];
    [obj.evalLock unlock];
    done_fn(done_ctx, NV_WEBVIEW_APPLE_CANCELLED, NULL, 0u);
    return;
  }
  NvWebViewEvalEntry *entry = [[NvWebViewEvalEntry alloc] init];
  entry.requestId = request_id;
  entry.sessionId = session_id;
  entry.doneFn = done_fn;
  entry.doneCtx = done_ctx;
  NvWebViewEvalEntry *superseded = obj.pendingEvals[reqKey];
  obj.pendingEvals[reqKey] = entry;
  [obj.evalLock unlock];
  if (superseded != nil && superseded.doneFn != NULL) {
    superseded.doneFn(superseded.doneCtx, NV_WEBVIEW_APPLE_CANCELLED, NULL, 0u);
  }

  dispatch_block_t runEval = ^{
    [obj.evalLock lock];
    const BOOL stillPending = (obj.pendingEvals[reqKey] == entry);
    [obj.evalLock unlock];
    if (!stillPending) return;

    NvWebViewAppleSession *s = obj.sessions[@(session_id)];
    int32_t preErr = NV_WEBVIEW_APPLE_OK;
    if (s == nil || s.cleanedUp || ![s matchesSurfaceId:surface_id reloadGen:reload_gen]) {
      preErr = NV_WEBVIEW_APPLE_NOT_FOUND;
    } else if (!s.javascriptEnabled) {
      preErr = NV_WEBVIEW_APPLE_PERMISSION_DENIED;
    }
    if (preErr != NV_WEBVIEW_APPLE_OK) {
      NvWebViewEvalEntry *removed = nil;
      [obj.evalLock lock];
      if (obj.pendingEvals[reqKey] == entry) {
        removed = entry;
        [obj.pendingEvals removeObjectForKey:reqKey];
      }
      [obj.evalLock unlock];
      if (removed != nil && removed.doneFn != NULL) {
        removed.doneFn(removed.doneCtx, preErr, NULL, 0u);
      }
      return;
    }
    [s.webView evaluateJavaScript:js
                completionHandler:^(id _Nullable result, NSError * _Nullable error) {
                  NvWebViewEvalEntry *removed = nil;
                  [obj.evalLock lock];
                  if (obj.pendingEvals[reqKey] == entry) {
                    removed = entry;
                    [obj.pendingEvals removeObjectForKey:reqKey];
                  }
                  [obj.evalLock unlock];
                  if (removed == nil || removed.doneFn == NULL) return;
                  if (error != nil) {
                    removed.doneFn(removed.doneCtx, NV_WEBVIEW_APPLE_INTERNAL, NULL, 0u);
                    return;
                  }
                  NSString *str = nv_wv_stringify_js_result(result);
                  NSData *utf8 = [str dataUsingEncoding:NSUTF8StringEncoding];
                  removed.doneFn(removed.doneCtx, NV_WEBVIEW_APPLE_OK,
                                 (const char *)utf8.bytes, utf8.length);
                }];
  };
  if ([NSThread isMainThread]) {
    runEval();
  } else {
    dispatch_async(dispatch_get_main_queue(), runEval);
  }
#else
  (void)reg; (void)surface_id; (void)reload_gen; (void)request_id;
  (void)session_id; (void)script; (void)script_len;
  done_fn(done_ctx, NV_WEBVIEW_APPLE_UNSUPPORTED, NULL, 0u);
#endif
}

void nv_webview_apple_cancel(NvWebViewAppleRegistry *reg, uint64_t request_id) {
  NvWebViewAppleRegistryObj *obj = nv_wv_reg_obj(reg);
  NSNumber *reqKey = @(request_id);
  NvWebViewEvalEntry *removed = nil;
  [obj.evalLock lock];
  removed = obj.pendingEvals[reqKey];
  if (removed != nil) {
    [obj.pendingEvals removeObjectForKey:reqKey];
  } else {
    if (obj.cancelTombstones.count >= 64u) [obj.cancelTombstones removeObjectAtIndex:0u];
    [obj.cancelTombstones addObject:reqKey];
  }
  [obj.evalLock unlock];
  if (removed != nil && removed.doneFn != NULL) {
    removed.doneFn(removed.doneCtx, NV_WEBVIEW_APPLE_CANCELLED, NULL, 0u);
  }
}
