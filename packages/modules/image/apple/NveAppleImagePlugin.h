#pragma once

#import "NveAppleImageCache.h"
#import "NveAppleTablePlugin.h"

#include <memory>

NS_ASSUME_NONNULL_BEGIN

/// `UIImageView` / `NSImageView` for `nve.image` nodes (macOS passes clicks through unless it has
/// gesture recognizers).
@interface NveAppleImageView : NvePlatformImageView
@end

NS_ASSUME_NONNULL_END

#ifdef __cplusplus
namespace nve::image::apple {

/// Returns an opt-in `NativeViewComponent` realizing `nve.image` (`NVE_TABLE_IMAGE_DESC`) with
/// `NveAppleImageView`, off-main thumbnail decoding via `NveAppleImageCache`, tint, `ImageFit`,
/// accessibility alt/role fallback, and OS memory-pressure trimming.
std::shared_ptr<nve::apple::NativeViewComponent> make_image_view_component();

}  // namespace nve::image::apple
#endif
