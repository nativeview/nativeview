#pragma once

#import <nv/apple/table_plugin.h>

#include <cstdint>
#include <memory>
#include <optional>

#ifdef __cplusplus
namespace nv::progress::apple {

/// Returns an opt-in `NativeViewComponent` realizing `nv.progress` (`NV_TABLE_PROGRESS_DESC`) with:
/// - Subtag `0` (determinate / timer-interval): `NSProgressIndicator` (AppKit) / `UIProgressView` (UIKit)
/// - Subtag `1` (indeterminate): animated `NSProgressIndicator` (AppKit) / `UIActivityIndicatorView` (UIKit)
///   that pauses animation automatically when hidden or detached from a window
/// - Subtag `2` (visual children present, excluding `display: none`): `NvAppleContainerView` deferral
///
/// Optional `fixed_now_s` pins wall-clock time (Unix seconds) for deterministic timer-interval tests.
std::shared_ptr<nv::apple::NativeViewComponent> make_progress_view_component(
    std::optional<int64_t> fixed_now_s = std::nullopt);

}  // namespace nv::progress::apple
#endif
