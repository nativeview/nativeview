#pragma once

#import "NveAppleImageCache.h"
#import "NveAppleTablePlugin.h"

#include <memory>

NS_ASSUME_NONNULL_BEGIN

/// Native view for `nve.image` nodes: CoreGraphics-drawn `NSView` on macOS (honoring
/// `nve::media_fit`, tint, sampling interpolation, and rounded clip) and `UIImageView` on UIKit.
@interface NveAppleImageView : NvePlatformImageView
#if TARGET_OS_OSX
@property (nonatomic, strong, nullable) NvePlatformImage *image;
@property (nonatomic, strong, nullable) NSColor *contentTintColor;
#endif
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
