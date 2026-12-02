#ifndef NVE_WEBVIEW_APPLE_CORE_INTERNAL_H
#define NVE_WEBVIEW_APPLE_CORE_INTERNAL_H

#import "nve_webview_apple_core.h"
#include "../../../cxx/include/nve/webview/nve_webview_policy.generated.h"

#include <math.h>
#include <stdatomic.h>
#include <stdlib.h>
#include <string.h>

#if !__has_feature(objc_arc)
#error "NveWebViewAppleCore requires ARC (-fobjc-arc)"
#endif

#if !TARGET_OS_TV && !TARGET_OS_WATCH
#if TARGET_OS_IPHONE
#import <UIKit/UIKit.h>
typedef UIView NveWvView;
#else
#import <AppKit/AppKit.h>
typedef NSView NveWvView;
#endif
#endif

#ifdef NVE_WEBVIEW_APPLE_CORE_RUST_BUILD
#define NveWebViewEvalEntry NveWebViewEvalEntryRust
#define NveWebViewAppleProxy NveWebViewAppleProxyRust
#define NveWebViewAppleSession NveWebViewAppleSessionRust
#define NveWebViewAppleRegistryObj NveWebViewAppleRegistryObjRust
#endif

NS_ASSUME_NONNULL_BEGIN

@interface NveWebViewEvalEntry : NSObject
@property (nonatomic, assign) uint64_t requestId;
@property (nonatomic, assign) uint32_t sessionId;
@property (nonatomic, assign) NveWebViewAppleEvalDoneFn doneFn;
@property (nonatomic, assign, nullable) void *doneCtx;
@end

#if !TARGET_OS_TV && !TARGET_OS_WATCH

@class NveWebViewAppleRegistryObj;
@class NveWebViewAppleSession;

@interface NveWebViewAppleProxy : NSObject <WKNavigationDelegate, WKScriptMessageHandler>
@property (nonatomic, weak, nullable) NveWebViewAppleSession *session;
@property (nonatomic, weak, nullable) NveWebViewAppleRegistryObj *registry;
@end

@interface NveWebViewAppleSession : NSObject
@property (nonatomic, assign) uint32_t sessionId;
@property (nonatomic, assign) uint32_t ownerSurfaceId;
@property (nonatomic, assign) uint32_t ownerReloadGen;
@property (nonatomic, assign) BOOL allowsBackForward;
@property (nonatomic, assign) BOOL javascriptEnabled;
@property (nonatomic, strong, nullable) WKWebView *webView;
@property (nonatomic, strong, nullable) WKUserContentController *contentController;
@property (nonatomic, strong, nullable) NveWebViewAppleProxy *proxy;
@property (nonatomic, weak, nullable) NveWvView *mountedContainer;
@property (nonatomic, copy, nullable) NSString *lastRequestedUrl;
@property (nonatomic, assign) BOOL cleanedUp;
- (BOOL)matchesSurfaceId:(uint32_t)sid reloadGen:(uint32_t)gen;
- (void)teardown;
@end

#endif

@interface NveWebViewAppleRegistryObj : NSObject
@property (nonatomic, strong) NSLock *eventLock;
@property (nonatomic, strong) NSLock *evalLock;
@property (nonatomic, assign) NveWebViewAppleEventCallbacks callbacks;
@property (nonatomic, strong) NSMutableDictionary<NSNumber *, NveWebViewEvalEntry *> *pendingEvals;
@property (nonatomic, strong) NSMutableArray<NSNumber *> *cancelTombstones;
#if !TARGET_OS_TV && !TARGET_OS_WATCH
@property (nonatomic, strong) NSMutableDictionary<NSNumber *, NveWebViewAppleSession *> *sessions;
@property (nonatomic, assign) uint32_t nextSessionId;
#endif
- (NveWebViewAppleEventCallbacks)snapshotCallbacks;
- (void)cancelPendingForSession:(uint32_t)sessionId;
- (void)cancelAllPending;
@end

struct NveWebViewAppleRegistry {
  void * _Nullable obj;
  _Atomic uint32_t refs;
  bool is_shared;
};

static inline NveWebViewAppleRegistryObj *nve_wv_reg_obj(NveWebViewAppleRegistry *reg) {
  return (__bridge NveWebViewAppleRegistryObj *)reg->obj;
}

static inline void nve_wv_run_main_sync(dispatch_block_t block) {
  if ([NSThread isMainThread]) {
    block();
  } else {
    dispatch_sync(dispatch_get_main_queue(), block);
  }
}

__attribute__((visibility("hidden")))
NSString * _Nullable nve_wv_nsstring(const char * _Nullable utf8, size_t len);

__attribute__((visibility("hidden")))
NSString * _Nullable nve_wv_trimmed_safe_url(const char * _Nullable utf8, size_t len);

__attribute__((visibility("hidden")))
NSString *nve_wv_stringify_js_result(id _Nullable result);

NS_ASSUME_NONNULL_END

#endif
