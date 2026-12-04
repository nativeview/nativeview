#pragma once

#import "nve_webview_apple_core.h"

#if !TARGET_OS_TV && !TARGET_OS_WATCH
#import "NveAppleTablePlugin.h"

#include <cstdint>
#include <memory>
#include <string_view>

namespace nve::webview::apple {

/// Returns `true` if `url` uses a safe scheme (`https://<host>`, `http://<host>`, or exact
/// `about:blank`). Rejects `javascript:`, `file:`, `data:`, `vbscript:`, `//`, and control bytes.
bool is_safe_apple_webview_url(std::string_view url) noexcept;

/// Returns a slim `NativeViewComponent` binding `nve.web_view` (`NVE_TABLE_WEB_VIEW_DESC`, 0 commands,
/// 0 table events) to `NveAppleWebViewContainer`, attaching the Direct-FFI session's `WKWebView`
/// by `session_id` with a strict 1-to-1 mount lock.
///
/// When `registry` is `nullptr`, uses `nve_webview_apple_registry_shared()`.
std::shared_ptr<nve::apple::NativeViewComponent> make_webview_table_plugin(
    NveWebViewAppleRegistry* _Nullable registry = nullptr);

}  // namespace nve::webview::apple

NS_ASSUME_NONNULL_BEGIN

/// Thin container `NSView`/`UIView` hosting a Direct-FFI `NveWebViewAppleSession`'s `WKWebView`.
@interface NveAppleWebViewContainer : NvePlatformView
@property (nonatomic, readonly) uint32_t nveSessionId;
@property (nonatomic, readonly) BOOL nveScrollEnabled;
@property (nonatomic, readonly) BOOL nveAttached;

- (instancetype)initWithFrame:(CGRect)frame registry:(NveWebViewAppleRegistry*)registry;
- (void)applySessionId:(uint32_t)sessionId scrollEnabled:(BOOL)scrollEnabled;
- (void)detachSession;
@end

NS_ASSUME_NONNULL_END
#endif
