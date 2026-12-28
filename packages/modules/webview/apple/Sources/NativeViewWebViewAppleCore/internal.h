#ifndef NV_WEBVIEW_APPLE_CORE_INTERNAL_H
#define NV_WEBVIEW_APPLE_CORE_INTERNAL_H

#import "nv/webview/apple/core.h"
#include "../../../cxx/include/nv/webview/nv_webview_policy.generated.h"

#include <math.h>
#include <stdatomic.h>
#include <stdlib.h>
#include <string.h>

#if !__has_feature(objc_arc)
#error "NativeViewWebViewAppleCore requires ARC (-fobjc-arc)"
#endif

#if !TARGET_OS_TV && !TARGET_OS_WATCH
#if TARGET_OS_IPHONE
#import <UIKit/UIKit.h>
typedef UIView NvWvView;
#else
#import <AppKit/AppKit.h>
typedef NSView NvWvView;
#endif
#endif

#ifdef NV_WEBVIEW_APPLE_CORE_RUST_BUILD
#define NvWebViewEvalEntry NvWebViewEvalEntryRust
#define NvWebViewAppleProxy NvWebViewAppleProxyRust
#define NvWebViewAppleSession NvWebViewAppleSessionRust
#define NvWebViewAppleRegistryObj NvWebViewAppleRegistryObjRust
#endif

NS_ASSUME_NONNULL_BEGIN

@interface NvWebViewEvalEntry : NSObject
@property (nonatomic, assign) uint64_t requestId;
@property (nonatomic, assign) uint32_t sessionId;
@property (nonatomic, assign) NvWebViewAppleEvalDoneFn doneFn;
@property (nonatomic, assign, nullable) void *doneCtx;
@end

#if !TARGET_OS_TV && !TARGET_OS_WATCH

@class NvWebViewAppleRegistryObj;
@class NvWebViewAppleSession;

@interface NvWebViewAppleProxy : NSObject <WKNavigationDelegate, WKScriptMessageHandler, WKUIDelegate>
@property (nonatomic, weak, nullable) NvWebViewAppleSession *session;
@property (nonatomic, weak, nullable) NvWebViewAppleRegistryObj *registry;
@end

@interface NvWebViewAppleSession : NSObject
@property (nonatomic, assign) uint32_t sessionId;
@property (nonatomic, assign) uint32_t ownerSurfaceId;
@property (nonatomic, assign) uint32_t ownerReloadGen;
@property (nonatomic, assign) BOOL allowsBackForward;
@property (nonatomic, assign) BOOL javascriptEnabled;
@property (nonatomic, assign) BOOL ephemeral;
@property (nonatomic, copy, nullable) NSString *dataPartition;
@property (nonatomic, strong, nullable) WKWebView *webView;
@property (nonatomic, strong, nullable) WKUserContentController *contentController;
@property (nonatomic, strong, nullable) NvWebViewAppleProxy *proxy;
@property (nonatomic, weak, nullable) NvWvView *mountedContainer;
@property (nonatomic, copy, nullable) NSString *lastRequestedUrl;
@property (nonatomic, assign) BOOL cleanedUp;
@property (nonatomic, assign) BOOL isGuestRoute;
@property (nonatomic, assign) BOOL guestRulesPending;
@property (nonatomic, strong, nullable) NSURL *pendingUrl;
@property (nonatomic, copy, nullable) NSString *pendingHtml;
@property (nonatomic, strong, nullable) NSURL *pendingHtmlBaseUrl;
- (BOOL)matchesSurfaceId:(uint32_t)sid reloadGen:(uint32_t)gen;
- (void)flushPendingLoad;
- (void)teardown;
@end

#endif

@interface NvWebViewAppleRegistryObj : NSObject
@property (nonatomic, strong) NSLock *evalLock;
/// Read and mutated strictly on the main thread (`WKWebView` delegates + `nv_wv_run_main_sync`).
@property (nonatomic, assign) NvWebViewAppleEventCallbacks callbacks;
@property (nonatomic, strong) NSMutableDictionary<NSNumber *, NvWebViewEvalEntry *> *pendingEvals;
@property (nonatomic, strong) NSMutableArray<NSNumber *> *cancelTombstones;
#if !TARGET_OS_TV && !TARGET_OS_WATCH
@property (nonatomic, strong) NSMutableDictionary<NSNumber *, NvWebViewAppleSession *> *sessions;
@property (nonatomic, assign) uint32_t nextSessionId;
#endif
- (void)cancelPendingForSession:(uint32_t)sessionId;
- (void)cancelAllPending;
@end

struct NvWebViewAppleRegistry {
  void * _Nullable obj;
  _Atomic uint32_t refs;
  bool is_shared;
};

static inline NvWebViewAppleRegistryObj *nv_wv_reg_obj(NvWebViewAppleRegistry *reg) {
  return (__bridge NvWebViewAppleRegistryObj *)reg->obj;
}

static inline void nv_wv_run_main_sync(dispatch_block_t block) {
  if ([NSThread isMainThread]) {
    block();
  } else {
    dispatch_sync(dispatch_get_main_queue(), block);
  }
}

__attribute__((visibility("hidden")))
NSString * _Nullable nv_wv_nsstring(const char * _Nullable utf8, size_t len);

__attribute__((visibility("hidden")))
NSString * _Nullable nv_wv_trimmed_safe_url(const char * _Nullable utf8, size_t len);

__attribute__((visibility("hidden")))
bool nv_wv_is_allowed_guest_url(NSURL * _Nullable url, NSString * _Nullable url_str);

__attribute__((visibility("hidden")))
NSString *nv_wv_stringify_js_result(id _Nullable result);

NS_ASSUME_NONNULL_END

#endif
