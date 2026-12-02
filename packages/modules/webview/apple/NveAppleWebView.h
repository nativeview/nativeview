#pragma once

#import "nve_webview_apple_core.h"

#if !TARGET_OS_TV && !TARGET_OS_WATCH
#import "NveAppleTablePlugin.h"

#include <cstdint>
#include <memory>
#include <optional>
#include <span>
#include <string_view>

namespace nve::webview::apple {

struct WebViewProps {
  std::string_view url;
  bool allows_back_forward{true};
};

enum class WebViewCommandKind : uint32_t {
  Navigate = NVE_APPLE_WEBVIEW_CMD_NAVIGATE,
  Reload = NVE_APPLE_WEBVIEW_CMD_RELOAD,
  GoBack = NVE_APPLE_WEBVIEW_CMD_GO_BACK,
  GoForward = NVE_APPLE_WEBVIEW_CMD_GO_FORWARD,
  EvaluateScript = NVE_APPLE_WEBVIEW_CMD_EVALUATE_SCRIPT,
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

@interface NveAppleWebView (NveCxxBridge)
- (void)configureEventHost:(nullable NveAppleComponentHost *)host
                    nodeId:(uint32_t)nodeId
                 eventMask:(uint32_t)eventMask;
- (void)applyWebViewProps:(const nve::webview::apple::WebViewProps &)props;
- (BOOL)dispatchWebViewCommand:(const nve::webview::apple::WebViewCommand &)cmd;
@end

NS_ASSUME_NONNULL_END
#endif
