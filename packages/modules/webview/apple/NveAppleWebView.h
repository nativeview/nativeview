#pragma once

#import <Foundation/Foundation.h>
#import <TargetConditionals.h>

#if !TARGET_OS_TV && !TARGET_OS_WATCH
#import <WebKit/WebKit.h>

#import "NveAppleTablePlugin.h"

#include <cstdint>
#include <memory>
#include <optional>
#include <span>
#include <string>
#include <string_view>

namespace nve::webview::apple {

struct WebViewProps {
  std::string_view url;
  bool allows_back_forward{true};
};

enum class WebViewCommandKind : uint32_t {
  Navigate = 1,
  Reload = 2,
  GoBack = 3,
  GoForward = 4,
  EvaluateScript = 5,
};

struct WebViewCommand {
  WebViewCommandKind kind{WebViewCommandKind::Reload};
  std::string_view text;
};

/// Returns `true` if `url` uses a safe scheme (`https://`, `http://`, or `about:blank`).
/// Rejects `javascript:`, `file:`, `data:`, and all other schemes.
bool is_safe_apple_webview_url(std::string_view url) noexcept;

/// Decodes a compact `NveTableCommand` payload matching `nve_webview::WebViewCommand`.
std::optional<WebViewCommand> decode_webview_command(uint32_t op,
                                                     std::span<const uint8_t> payload) noexcept;

/// Returns a `TablePlugin` binding `nve.web_view` (`NVE_TABLE_WEB_VIEW_DESC`) to
/// `NveAppleWebView` via `nve::host::BoundTable`.
std::shared_ptr<nve::apple::TablePlugin> make_webview_table_plugin();

}  // namespace nve::webview::apple

NS_ASSUME_NONNULL_BEGIN

/// Shared Apple (AppKit & UIKit) native `WKWebView` adapter for `nve.web_view`.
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
- (void)configureEventHost:(nullable NveAppleComponentHost *)host
                    nodeId:(uint32_t)nodeId
                 eventMask:(uint32_t)eventMask;
- (void)applyWebViewProps:(const nve::webview::apple::WebViewProps &)props;
- (BOOL)dispatchWebViewCommand:(const nve::webview::apple::WebViewCommand &)cmd;
- (void)stopAndCleanup;
@end

NS_ASSUME_NONNULL_END
#endif
