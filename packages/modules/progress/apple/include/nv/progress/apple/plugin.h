#pragma once

#import <nv/apple/table_plugin.h>
#include <nv/progress/nv_progress_tables.generated.h>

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
bool measure_progress_leaf(const NvLeafMeasureInput &input, float &out_w, float &out_h) noexcept;

}  // namespace nv::progress::apple
NV_APPLE_DEFINE_LAZY_PLUGIN(nv::progress::apple::make_progress_view_component, NV_TABLE_PROGRESS_KEY,
                            &nv::apple::leaf_measure_c_thunk<&nv::progress::apple::measure_progress_leaf>)
#endif
