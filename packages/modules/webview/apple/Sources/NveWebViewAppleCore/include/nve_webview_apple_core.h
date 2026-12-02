#ifndef NVE_WEBVIEW_APPLE_CORE_H
#define NVE_WEBVIEW_APPLE_CORE_H

#include <TargetConditionals.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __OBJC__
#import <Foundation/Foundation.h>
#if !TARGET_OS_TV && !TARGET_OS_WATCH
#import <WebKit/WebKit.h>
#endif
#endif

#ifdef __cplusplus
extern "C" {
#endif

typedef enum NveAppleWebViewCommandKind {
  NVE_APPLE_WEBVIEW_CMD_NAVIGATE = 1,
  NVE_APPLE_WEBVIEW_CMD_RELOAD = 2,
  NVE_APPLE_WEBVIEW_CMD_GO_BACK = 3,
  NVE_APPLE_WEBVIEW_CMD_GO_FORWARD = 4,
  NVE_APPLE_WEBVIEW_CMD_EVALUATE_SCRIPT = 5,
} NveAppleWebViewCommandKind;

typedef enum NveAppleWebViewEventKind {
  NVE_APPLE_WEBVIEW_EVENT_LOAD_START = 0,
  NVE_APPLE_WEBVIEW_EVENT_LOAD_END = 1,
  NVE_APPLE_WEBVIEW_EVENT_ERROR = 2,
  NVE_APPLE_WEBVIEW_EVENT_MESSAGE = 3,
} NveAppleWebViewEventKind;

enum {
  NVE_APPLE_WEBVIEW_EVENT_MASK_LOAD_START = 1u << 0,
  NVE_APPLE_WEBVIEW_EVENT_MASK_LOAD_END = 1u << 1,
  NVE_APPLE_WEBVIEW_EVENT_MASK_ERROR = 1u << 2,
  NVE_APPLE_WEBVIEW_EVENT_MASK_MESSAGE = 1u << 3,
};

/// Returns `true` if `url` uses a safe scheme (`https://`, `http://`, or exact `about:blank`)
/// with optional leading ASCII spaces and zero ASCII control characters.
bool nve_apple_webview_is_safe_url(const char * _Nullable url, size_t len);

#ifdef __cplusplus
}
#endif

#if defined(__OBJC__) && !TARGET_OS_TV && !TARGET_OS_WATCH
NS_ASSUME_NONNULL_BEGIN

typedef void (^NveAppleWebViewEventHandler)(uint32_t eventId, NSString *text);

/// Canonical Apple (AppKit & UIKit) native `WKWebView` shared by `apple-common` and `swiftui-kit`.
@interface NveAppleWebView : WKWebView
@property (nonatomic, readonly, copy, nullable) NSString *nveLastRequestedUrl;
@property (nonatomic, readonly) BOOL nveAllowsBackForward;
@property (nonatomic, readonly) uint32_t nveEventMask;
@property (nonatomic, readonly) NSUInteger nveNavigationCount;
@property (nonatomic, readonly) NSUInteger nveReloadCount;
@property (nonatomic, readonly) NSUInteger nveGoBackCount;
@property (nonatomic, readonly) NSUInteger nveGoForwardCount;
@property (nonatomic, readonly, copy, nullable) NSString *nveLastEvaluatedScript;

+ (instancetype)makeDefaultWithFrame:(CGRect)frame;
- (void)configureEventMask:(uint32_t)eventMask handler:(nullable NveAppleWebViewEventHandler)handler;
- (void)applyUrlString:(NSString *)url allowsBackForward:(BOOL)allowsBackForward;
- (BOOL)dispatchCommandKind:(NveAppleWebViewCommandKind)kind text:(nullable NSString *)text;
- (void)stopAndCleanup;
@end

NS_ASSUME_NONNULL_END
#endif

#endif /* NVE_WEBVIEW_APPLE_CORE_H */
