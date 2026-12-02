#import "nve_webview_apple_core_internal.h"

int32_t nve_webview_apple_navigate(
    NveWebViewAppleRegistry *reg, uint32_t surface_id, uint32_t reload_gen,
    uint32_t session_id, const char * _Nullable url, size_t url_len) {
#if !TARGET_OS_TV && !TARGET_OS_WATCH
  NSString *trimmed = nve_wv_trimmed_safe_url(url, url_len);
  if (trimmed == nil) return NVE_WEBVIEW_APPLE_INVALID_ARG;
  NSURL *nsUrl = [NSURL URLWithString:trimmed];
  if (nsUrl == nil) return NVE_WEBVIEW_APPLE_INVALID_ARG;
  NveWebViewAppleRegistryObj *obj = nve_wv_reg_obj(reg);
  __block int32_t status = NVE_WEBVIEW_APPLE_NOT_FOUND;
  nve_wv_run_main_sync(^{
    NveWebViewAppleSession *s = obj.sessions[@(session_id)];
    if (s != nil && [s matchesSurfaceId:surface_id reloadGen:reload_gen]) {
      s.lastRequestedUrl = trimmed;
      [s.webView loadRequest:[NSURLRequest requestWithURL:nsUrl]];
      status = NVE_WEBVIEW_APPLE_OK;
    }
  });
  return status;
#else
  (void)reg; (void)surface_id; (void)reload_gen; (void)session_id; (void)url; (void)url_len;
  return NVE_WEBVIEW_APPLE_UNSUPPORTED;
#endif
}

int32_t nve_webview_apple_load_html(
    NveWebViewAppleRegistry *reg, uint32_t surface_id, uint32_t reload_gen,
    uint32_t session_id, const char * _Nullable html, size_t html_len,
    const char * _Nullable base_url, size_t base_url_len) {
#if !TARGET_OS_TV && !TARGET_OS_WATCH
  NSString *htmlStr = nve_wv_nsstring(html, html_len);
  if (htmlStr == nil) return NVE_WEBVIEW_APPLE_INVALID_ARG;
  NSString *trimmedBase = nil;
  NSURL *nsBase = nil;
  if (base_url_len > 0u) {
    trimmedBase = nve_wv_trimmed_safe_url(base_url, base_url_len);
    if (trimmedBase == nil) return NVE_WEBVIEW_APPLE_INVALID_ARG;
    nsBase = [NSURL URLWithString:trimmedBase];
    if (nsBase == nil) return NVE_WEBVIEW_APPLE_INVALID_ARG;
  }
  NveWebViewAppleRegistryObj *obj = nve_wv_reg_obj(reg);
  __block int32_t status = NVE_WEBVIEW_APPLE_NOT_FOUND;
  nve_wv_run_main_sync(^{
    NveWebViewAppleSession *s = obj.sessions[@(session_id)];
    if (s != nil && [s matchesSurfaceId:surface_id reloadGen:reload_gen]) {
      s.lastRequestedUrl = trimmedBase ?: @"about:blank";
      [s.webView loadHTMLString:htmlStr baseURL:nsBase];
      status = NVE_WEBVIEW_APPLE_OK;
    }
  });
  return status;
#else
  (void)reg; (void)surface_id; (void)reload_gen; (void)session_id;
  (void)html; (void)html_len; (void)base_url; (void)base_url_len;
  return NVE_WEBVIEW_APPLE_UNSUPPORTED;
#endif
}

int32_t nve_webview_apple_reload(
    NveWebViewAppleRegistry *reg, uint32_t surface_id, uint32_t reload_gen, uint32_t session_id) {
#if !TARGET_OS_TV && !TARGET_OS_WATCH
  NveWebViewAppleRegistryObj *obj = nve_wv_reg_obj(reg);
  __block int32_t status = NVE_WEBVIEW_APPLE_NOT_FOUND;
  nve_wv_run_main_sync(^{
    NveWebViewAppleSession *s = obj.sessions[@(session_id)];
    if (s != nil && [s matchesSurfaceId:surface_id reloadGen:reload_gen]) {
      [s.webView reload];
      status = NVE_WEBVIEW_APPLE_OK;
    }
  });
  return status;
#else
  (void)reg; (void)surface_id; (void)reload_gen; (void)session_id;
  return NVE_WEBVIEW_APPLE_UNSUPPORTED;
#endif
}

int32_t nve_webview_apple_stop_loading(
    NveWebViewAppleRegistry *reg, uint32_t surface_id, uint32_t reload_gen, uint32_t session_id) {
#if !TARGET_OS_TV && !TARGET_OS_WATCH
  NveWebViewAppleRegistryObj *obj = nve_wv_reg_obj(reg);
  __block int32_t status = NVE_WEBVIEW_APPLE_NOT_FOUND;
  nve_wv_run_main_sync(^{
    NveWebViewAppleSession *s = obj.sessions[@(session_id)];
    if (s != nil && [s matchesSurfaceId:surface_id reloadGen:reload_gen]) {
      [s.webView stopLoading];
      status = NVE_WEBVIEW_APPLE_OK;
    }
  });
  return status;
#else
  (void)reg; (void)surface_id; (void)reload_gen; (void)session_id;
  return NVE_WEBVIEW_APPLE_UNSUPPORTED;
#endif
}

int32_t nve_webview_apple_go_back(
    NveWebViewAppleRegistry *reg, uint32_t surface_id, uint32_t reload_gen, uint32_t session_id) {
#if !TARGET_OS_TV && !TARGET_OS_WATCH
  NveWebViewAppleRegistryObj *obj = nve_wv_reg_obj(reg);
  __block int32_t status = NVE_WEBVIEW_APPLE_NOT_FOUND;
  nve_wv_run_main_sync(^{
    NveWebViewAppleSession *s = obj.sessions[@(session_id)];
    if (s != nil && [s matchesSurfaceId:surface_id reloadGen:reload_gen]) {
      if (!s.allowsBackForward) {
        status = NVE_WEBVIEW_APPLE_PERMISSION_DENIED;
      } else {
        if (s.webView.canGoBack) [s.webView goBack];
        status = NVE_WEBVIEW_APPLE_OK;
      }
    }
  });
  return status;
#else
  (void)reg; (void)surface_id; (void)reload_gen; (void)session_id;
  return NVE_WEBVIEW_APPLE_UNSUPPORTED;
#endif
}

int32_t nve_webview_apple_go_forward(
    NveWebViewAppleRegistry *reg, uint32_t surface_id, uint32_t reload_gen, uint32_t session_id) {
#if !TARGET_OS_TV && !TARGET_OS_WATCH
  NveWebViewAppleRegistryObj *obj = nve_wv_reg_obj(reg);
  __block int32_t status = NVE_WEBVIEW_APPLE_NOT_FOUND;
  nve_wv_run_main_sync(^{
    NveWebViewAppleSession *s = obj.sessions[@(session_id)];
    if (s != nil && [s matchesSurfaceId:surface_id reloadGen:reload_gen]) {
      if (!s.allowsBackForward) {
        status = NVE_WEBVIEW_APPLE_PERMISSION_DENIED;
      } else {
        if (s.webView.canGoForward) [s.webView goForward];
        status = NVE_WEBVIEW_APPLE_OK;
      }
    }
  });
  return status;
#else
  (void)reg; (void)surface_id; (void)reload_gen; (void)session_id;
  return NVE_WEBVIEW_APPLE_UNSUPPORTED;
#endif
}

int32_t nve_webview_apple_set_allows_back_forward(
    NveWebViewAppleRegistry *reg, uint32_t surface_id, uint32_t reload_gen,
    uint32_t session_id, bool enabled) {
#if !TARGET_OS_TV && !TARGET_OS_WATCH
  NveWebViewAppleRegistryObj *obj = nve_wv_reg_obj(reg);
  __block int32_t status = NVE_WEBVIEW_APPLE_NOT_FOUND;
  nve_wv_run_main_sync(^{
    NveWebViewAppleSession *s = obj.sessions[@(session_id)];
    if (s != nil && [s matchesSurfaceId:surface_id reloadGen:reload_gen]) {
      s.allowsBackForward = enabled ? YES : NO;
      s.webView.allowsBackForwardNavigationGestures = s.allowsBackForward;
      status = NVE_WEBVIEW_APPLE_OK;
    }
  });
  return status;
#else
  (void)reg; (void)surface_id; (void)reload_gen; (void)session_id; (void)enabled;
  return NVE_WEBVIEW_APPLE_UNSUPPORTED;
#endif
}

int32_t nve_webview_apple_navigation_state(
    NveWebViewAppleRegistry *reg, uint32_t surface_id, uint32_t reload_gen,
    uint32_t session_id, NveWebViewAppleNavState *out_state) {
#if !TARGET_OS_TV && !TARGET_OS_WATCH
  NveWebViewAppleRegistryObj *obj = nve_wv_reg_obj(reg);
  __block int32_t status = NVE_WEBVIEW_APPLE_NOT_FOUND;
  __block NveWebViewAppleNavState st = {0u, false, false, false, false};
  nve_wv_run_main_sync(^{
    NveWebViewAppleSession *s = obj.sessions[@(session_id)];
    if (s != nil && [s matchesSurfaceId:surface_id reloadGen:reload_gen]) {
      double p = s.webView.estimatedProgress;
      if (isnan(p) || p < 0.0) p = 0.0;
      if (p > 1.0) p = 1.0;
      st.progress_bps = (uint32_t)llround(p * 10000.0);
      st.can_go_back = s.allowsBackForward && s.webView.canGoBack;
      st.can_go_forward = s.allowsBackForward && s.webView.canGoForward;
      st.is_loading = s.webView.isLoading ? true : false;
      st.attached = (s.mountedContainer != nil);
      status = NVE_WEBVIEW_APPLE_OK;
    }
  });
  *out_state = st;
  return status;
#else
  (void)reg; (void)surface_id; (void)reload_gen; (void)session_id;
  memset(out_state, 0, sizeof(*out_state));
  return NVE_WEBVIEW_APPLE_UNSUPPORTED;
#endif
}

int32_t nve_webview_apple_current_url(
    NveWebViewAppleRegistry *reg, uint32_t surface_id, uint32_t reload_gen,
    uint32_t session_id, NveWebViewAppleBytesFn sink, void * _Nullable sink_ctx) {
#if !TARGET_OS_TV && !TARGET_OS_WATCH
  NveWebViewAppleRegistryObj *obj = nve_wv_reg_obj(reg);
  __block int32_t status = NVE_WEBVIEW_APPLE_NOT_FOUND;
  __block NSString *url = nil;
  nve_wv_run_main_sync(^{
    NveWebViewAppleSession *s = obj.sessions[@(session_id)];
    if (s != nil && [s matchesSurfaceId:surface_id reloadGen:reload_gen]) {
      NSString *live = s.webView.URL.absoluteString;
      url = (live.length > 0u) ? live : (s.lastRequestedUrl ?: @"");
      status = NVE_WEBVIEW_APPLE_OK;
    }
  });
  if (status == NVE_WEBVIEW_APPLE_OK) {
    NSData *utf8 = [url dataUsingEncoding:NSUTF8StringEncoding];
    sink(sink_ctx, (const char *)utf8.bytes, utf8.length);
  }
  return status;
#else
  (void)reg; (void)surface_id; (void)reload_gen; (void)session_id; (void)sink; (void)sink_ctx;
  return NVE_WEBVIEW_APPLE_UNSUPPORTED;
#endif
}

int32_t nve_webview_apple_post_message(
    NveWebViewAppleRegistry *reg, uint32_t surface_id, uint32_t reload_gen,
    uint32_t session_id, const char * _Nullable message, size_t message_len) {
#if !TARGET_OS_TV && !TARGET_OS_WATCH
  if (message_len > (size_t)NVE_WEBVIEW_MAX_MESSAGE_BYTES) {
    return NVE_WEBVIEW_APPLE_INVALID_ARG;
  }
  NSString *msgStr = nve_wv_nsstring(message, message_len);
  if (msgStr == nil) return NVE_WEBVIEW_APPLE_INVALID_ARG;
  NSData *jsonArr = [NSJSONSerialization dataWithJSONObject:@[msgStr] options:0 error:nil];
  if (jsonArr == nil || jsonArr.length < 2u) return NVE_WEBVIEW_APPLE_INTERNAL;
  NSString *jsonLit = [[NSString alloc] initWithBytes:((const char *)jsonArr.bytes) + 1u
                                               length:jsonArr.length - 2u
                                             encoding:NSUTF8StringEncoding];
  if (jsonLit == nil) return NVE_WEBVIEW_APPLE_INTERNAL;
  NSString *js = [NSString stringWithFormat:
      @"window.dispatchEvent(new MessageEvent('message',{data:%@}));", jsonLit];

  NveWebViewAppleRegistryObj *obj = nve_wv_reg_obj(reg);
  __block int32_t status = NVE_WEBVIEW_APPLE_NOT_FOUND;
  nve_wv_run_main_sync(^{
    NveWebViewAppleSession *s = obj.sessions[@(session_id)];
    if (s != nil && [s matchesSurfaceId:surface_id reloadGen:reload_gen]) {
      if (!s.javascriptEnabled) {
        status = NVE_WEBVIEW_APPLE_PERMISSION_DENIED;
      } else {
        [s.webView evaluateJavaScript:js completionHandler:nil];
        status = NVE_WEBVIEW_APPLE_OK;
      }
    }
  });
  return status;
#else
  (void)reg; (void)surface_id; (void)reload_gen; (void)session_id; (void)message; (void)message_len;
  return NVE_WEBVIEW_APPLE_UNSUPPORTED;
#endif
}

void nve_webview_apple_evaluate_script(
    NveWebViewAppleRegistry *reg, uint32_t surface_id, uint32_t reload_gen,
    uint64_t request_id, uint32_t session_id, const char * _Nullable script, size_t script_len,
    NveWebViewAppleEvalDoneFn done_fn, void * _Nullable done_ctx) {
#if !TARGET_OS_TV && !TARGET_OS_WATCH
  NSString *js = nve_wv_nsstring(script, script_len);
  if (js == nil) {
    done_fn(done_ctx, NVE_WEBVIEW_APPLE_INVALID_ARG, NULL, 0u);
    return;
  }
  NveWebViewAppleRegistryObj *obj = nve_wv_reg_obj(reg);
  NSNumber *reqKey = @(request_id);
  [obj.evalLock lock];
  NSUInteger tombIdx = [obj.cancelTombstones indexOfObject:reqKey];
  if (tombIdx != NSNotFound) {
    [obj.cancelTombstones removeObjectAtIndex:tombIdx];
    [obj.evalLock unlock];
    done_fn(done_ctx, NVE_WEBVIEW_APPLE_CANCELLED, NULL, 0u);
    return;
  }
  NveWebViewEvalEntry *entry = [[NveWebViewEvalEntry alloc] init];
  entry.requestId = request_id;
  entry.sessionId = session_id;
  entry.doneFn = done_fn;
  entry.doneCtx = done_ctx;
  NveWebViewEvalEntry *superseded = obj.pendingEvals[reqKey];
  obj.pendingEvals[reqKey] = entry;
  [obj.evalLock unlock];
  if (superseded != nil && superseded.doneFn != NULL) {
    superseded.doneFn(superseded.doneCtx, NVE_WEBVIEW_APPLE_CANCELLED, NULL, 0u);
  }

  dispatch_block_t runEval = ^{
    [obj.evalLock lock];
    const BOOL stillPending = (obj.pendingEvals[reqKey] == entry);
    [obj.evalLock unlock];
    if (!stillPending) return;

    NveWebViewAppleSession *s = obj.sessions[@(session_id)];
    int32_t preErr = NVE_WEBVIEW_APPLE_OK;
    if (s == nil || s.cleanedUp || ![s matchesSurfaceId:surface_id reloadGen:reload_gen]) {
      preErr = NVE_WEBVIEW_APPLE_NOT_FOUND;
    } else if (!s.javascriptEnabled) {
      preErr = NVE_WEBVIEW_APPLE_PERMISSION_DENIED;
    }
    if (preErr != NVE_WEBVIEW_APPLE_OK) {
      NveWebViewEvalEntry *removed = nil;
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
                  NveWebViewEvalEntry *removed = nil;
                  [obj.evalLock lock];
                  if (obj.pendingEvals[reqKey] == entry) {
                    removed = entry;
                    [obj.pendingEvals removeObjectForKey:reqKey];
                  }
                  [obj.evalLock unlock];
                  if (removed == nil || removed.doneFn == NULL) return;
                  if (error != nil) {
                    removed.doneFn(removed.doneCtx, NVE_WEBVIEW_APPLE_INTERNAL, NULL, 0u);
                    return;
                  }
                  NSString *str = nve_wv_stringify_js_result(result);
                  NSData *utf8 = [str dataUsingEncoding:NSUTF8StringEncoding];
                  removed.doneFn(removed.doneCtx, NVE_WEBVIEW_APPLE_OK,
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
  done_fn(done_ctx, NVE_WEBVIEW_APPLE_UNSUPPORTED, NULL, 0u);
#endif
}

void nve_webview_apple_cancel(NveWebViewAppleRegistry *reg, uint64_t request_id) {
  NveWebViewAppleRegistryObj *obj = nve_wv_reg_obj(reg);
  NSNumber *reqKey = @(request_id);
  NveWebViewEvalEntry *removed = nil;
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
    removed.doneFn(removed.doneCtx, NVE_WEBVIEW_APPLE_CANCELLED, NULL, 0u);
  }
}
