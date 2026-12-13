#pragma once

#import "nv/webview/apple/core.h"

#if !TARGET_OS_TV && !TARGET_OS_WATCH
#import <nv/apple/table_plugin.h>
#include <nv/webview/nv_webview_tables.generated.h>

#include <cstdint>
#include <memory>
#include <string_view>

namespace nv::webview::apple {

/// Returns `true` if `url` uses a safe scheme (`https://<host>`, `http://<host>`, or exact
/// `about:blank`). Rejects `javascript:`, `file:`, `data:`, `vbscript:`, `//`, and control bytes.
bool is_safe_apple_webview_url(std::string_view url) noexcept;

/// Returns a slim `NativeViewComponent` binding `nv.web_view` (`NV_TABLE_WEB_VIEW_DESC`, 0 commands,
/// 0 table events) to `NvAppleWebViewContainer`, attaching the Direct-FFI session's `WKWebView`
/// by `session_id` with a strict 1-to-1 mount lock.
///
/// When `registry` is `nullptr`, uses `nv_webview_apple_registry_shared()`.
std::shared_ptr<nv::apple::NativeViewComponent> make_webview_table_plugin(
    NvWebViewAppleRegistry* _Nullable registry = nullptr);

}  // namespace nv::webview::apple
NV_APPLE_DEFINE_LAZY_PLUGIN(nv::webview::apple::make_webview_table_plugin, NV_TABLE_WEB_VIEW_KEY, nullptr)

NS_ASSUME_NONNULL_BEGIN

/// Thin container `NSView`/`UIView` hosting a Direct-FFI `NvWebViewAppleSession`'s `WKWebView`.
@interface NvAppleWebViewContainer : NvPlatformView
@property (nonatomic, readonly) uint32_t nvSessionId;
@property (nonatomic, readonly) BOOL nvScrollEnabled;
@property (nonatomic, readonly) BOOL nvAttached;

- (instancetype)initWithFrame:(CGRect)frame registry:(NvWebViewAppleRegistry*)registry;
- (void)applySessionId:(uint32_t)sessionId scrollEnabled:(BOOL)scrollEnabled;
- (void)detachSession;
@end

NS_ASSUME_NONNULL_END
#endif
