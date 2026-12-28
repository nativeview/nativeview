#pragma once
#import "internal.h"
#include "../../../cxx/include/nv/webview/proxy_c.h"
#import <Network/Network.h>
#include <stdio.h>

#if !TARGET_OS_TV && !TARGET_OS_WATCH
static bool nv_wv_install_proxy(WKWebsiteDataStore *store, const NvWebViewProxyParts *route) {
  if (@available(iOS 17.0, macOS 14.0, visionOS 1.0, *)) {
    char port_buf[8];
    char user_buf[NV_WEBVIEW_MAX_DATA_PARTITION_BYTES + 1];
    char pass_buf[NV_WEBVIEW_MAX_DATA_PARTITION_BYTES + 1];
    if (route->user_len > NV_WEBVIEW_MAX_DATA_PARTITION_BYTES ||
        route->password_len > NV_WEBVIEW_MAX_DATA_PARTITION_BYTES) {
      return false;
    }
    snprintf(port_buf, sizeof(port_buf), "%u", (unsigned)route->port);
    memcpy(user_buf, route->user, route->user_len);
    user_buf[route->user_len] = '\0';
    memcpy(pass_buf, route->password, route->password_len);
    pass_buf[route->password_len] = '\0';
    nw_endpoint_t endpoint = nw_endpoint_create_host("127.0.0.1", port_buf);
    if (!endpoint) return false;
    nw_proxy_config_t tunnel = nw_proxy_config_create_http_connect(endpoint, NULL);
    if (!tunnel) return false;
    nw_proxy_config_set_username_and_password(tunnel, user_buf, pass_buf);
    nw_proxy_config_set_failover_allowed(tunnel, false);
    nw_proxy_config_clear_excluded_domains(tunnel);
    store.proxyConfigurations = @[tunnel];
    return true;
  }
  return false;
}

// Guard WebSocket on Apple against loopback / IP-literal targets that Network.framework's
// nw_proxy_config_t can bypass around the HTTP CONNECT proxy.
static NSString *const kNvGuestGuardWebSocketJs =
    @"(function(){'use strict';var g=globalThis;"
    @"var B=function(){throw new DOMException('Blocked Worker in guest session','SecurityError');};"
    @"['Worker','SharedWorker'].forEach(function(k){try{Object.defineProperty(g,k,{value:B,writable:false,configurable:false});}catch(_){}});"
    @"var W=g.WebSocket;if(typeof W!=='function')return;"
    @"function ok(u){try{var url=new URL(String(u),g.location&&g.location.href?g.location.href:'https://invalid/');"
    @"if(url.protocol!=='wss:'&&url.protocol!=='ws:')return false;"
    @"var h=url.hostname.toLowerCase().replace(/\\.+$/,'');"
    @"if(!h||h.indexOf(':')!==-1||h[0]==='['||!/^[a-z0-9.-]+$/.test(h))return false;"
    @"var p=h.split('.');if(p.length<2)return false;"
    @"var t=p[p.length-1];return /^[a-z]/.test(t)&&t!=='localhost';}catch(_){return false;}}"
    @"var G=function WebSocket(u,p){if(!ok(u))throw new DOMException('Blocked WebSocket host','SecurityError');"
    @"return arguments.length>1?new W(u,p):new W(u);};"
    @"G.prototype=W.prototype;"
    @"Object.defineProperty(G,'CONNECTING',{value:0});Object.defineProperty(G,'OPEN',{value:1});"
    @"Object.defineProperty(G,'CLOSING',{value:2});Object.defineProperty(G,'CLOSED',{value:3});"
    @"Object.defineProperty(g,'WebSocket',{value:G,writable:false,configurable:false});})();";

static void nv_wv_install_guest_scripts(WKUserContentController *ucc, bool javascript_enabled) {
  if (!javascript_enabled || ucc == nil) return;
  NSString *src = [@NV_WEBVIEW_DISABLE_WEBRTC_JS stringByAppendingString:kNvGuestGuardWebSocketJs];
  WKUserScript *guard = [[WKUserScript alloc]
      initWithSource:src
       injectionTime:WKUserScriptInjectionTimeAtDocumentStart
    forMainFrameOnly:NO];
  [ucc addUserScript:guard];
}

// Defense-in-depth WKContentRuleList blocking localhost, .localhost, and IP literals
// (WebKit Content Blocker regexes disallow `|` disjunctions, so end-of-host cases are separate rules).
static NSString *const kNvGuestBlockLocalRulesJson =
    @"["
    @"{\"trigger\":{\"url-filter\":\"^[a-zA-Z]+://([^/@]+@)?localhost\\\\.*[:/?#]\"},\"action\":{\"type\":\"block\"}},"
    @"{\"trigger\":{\"url-filter\":\"^[a-zA-Z]+://([^/@]+@)?localhost\\\\.*$\"},\"action\":{\"type\":\"block\"}},"
    @"{\"trigger\":{\"url-filter\":\"^[a-zA-Z]+://([^/@]+@)?[^/:?#]+\\\\.localhost\\\\.*[:/?#]\"},\"action\":{\"type\":\"block\"}},"
    @"{\"trigger\":{\"url-filter\":\"^[a-zA-Z]+://([^/@]+@)?[^/:?#]+\\\\.localhost\\\\.*$\"},\"action\":{\"type\":\"block\"}},"
    @"{\"trigger\":{\"url-filter\":\"^[a-zA-Z]+://([^/@]+@)?\\\\[[^\\\\]]+\\\\]\"},\"action\":{\"type\":\"block\"}},"
    @"{\"trigger\":{\"url-filter\":\"^[a-zA-Z]+://([^/@]+@)?[0-9]+(\\\\.[0-9a-fA-FxX]+)*\\\\.*[:/?#]\"},\"action\":{\"type\":\"block\"}},"
    @"{\"trigger\":{\"url-filter\":\"^[a-zA-Z]+://([^/@]+@)?[0-9]+(\\\\.[0-9a-fA-FxX]+)*\\\\.*$\"},\"action\":{\"type\":\"block\"}},"
    @"{\"trigger\":{\"url-filter\":\"^[a-zA-Z]+://([^/@]+@)?0[xX][0-9a-fA-F]+\\\\.*[:/?#]\"},\"action\":{\"type\":\"block\"}},"
    @"{\"trigger\":{\"url-filter\":\"^[a-zA-Z]+://([^/@]+@)?0[xX][0-9a-fA-F]+\\\\.*$\"},\"action\":{\"type\":\"block\"}},"
    @"{\"trigger\":{\"url-filter\":\"^[a-zA-Z]+://([^/@]+@)?([0-9a-fA-FxX]+\\\\.)+[0-9][0-9a-fA-FxX]*\\\\.*[:/?#]\"},\"action\":{\"type\":\"block\"}},"
    @"{\"trigger\":{\"url-filter\":\"^[a-zA-Z]+://([^/@]+@)?([0-9a-fA-FxX]+\\\\.)+[0-9][0-9a-fA-FxX]*\\\\.*$\"},\"action\":{\"type\":\"block\"}}"
    @"]";

static void nv_wv_attach_guest_content_rules(NvWebViewAppleSession *session) {
  static WKContentRuleList *gCachedRuleList = nil;
  static NSMutableArray<NvWebViewAppleSession *> *gWaiters = nil;
  if (gCachedRuleList != nil) {
    [session.contentController addContentRuleList:gCachedRuleList];
    session.guestRulesPending = NO;
    [session flushPendingLoad];
    return;
  }
  session.guestRulesPending = YES;
  if (gWaiters != nil) {
    [gWaiters addObject:session];
    return;
  }
  gWaiters = [NSMutableArray arrayWithObject:session];
  [[WKContentRuleListStore defaultStore]
      compileContentRuleListForIdentifier:@"nv.guest.block-local.v2"
                   encodedContentRuleList:kNvGuestBlockLocalRulesJson
                        completionHandler:^(WKContentRuleList * _Nullable list, NSError * _Nullable err) {
    (void)err;
    dispatch_block_t finish = ^{
      if (list != nil) gCachedRuleList = list;
      NSArray<NvWebViewAppleSession *> *pending = [gWaiters copy];
      gWaiters = nil;
      for (NvWebViewAppleSession *s in pending) {
        if (s.cleanedUp) continue;
        if (list != nil) {
          [s.contentController addContentRuleList:list];
          s.guestRulesPending = NO;
          [s flushPendingLoad];
        } else {
          // Fail closed: keep guestRulesPending = YES and drop pending navigations if rules failed.
          s.pendingUrl = nil;
          s.pendingHtml = nil;
          s.pendingHtmlBaseUrl = nil;
        }
      }
    };
    if ([NSThread isMainThread]) finish();
    else dispatch_async(dispatch_get_main_queue(), finish);
  }];
}
#endif
