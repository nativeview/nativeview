#pragma once

#import <nv/image/apple/cache.h>
#import <nv/apple/table_plugin.h>
#include <nv/image/nv_image_tables.generated.h>

#include <memory>

NS_ASSUME_NONNULL_BEGIN

/// Native view for `nv.image` nodes: CoreGraphics-drawn `NSView` on macOS (honoring
/// `nv::media_fit`, tint, sampling interpolation, and rounded clip) and `UIImageView` on UIKit.
@interface NvAppleImageView : NvPlatformImageView
#if TARGET_OS_OSX
@property (nonatomic, strong, nullable) NvPlatformImage *image;
@property (nonatomic, strong, nullable) NSColor *contentTintColor;
#endif
@end

NS_ASSUME_NONNULL_END

#ifdef __cplusplus
namespace nv::image::apple {

/// Returns an opt-in `NativeViewComponent` realizing `nv.image` (`NV_TABLE_IMAGE_DESC`) with
/// `NvAppleImageView`, off-main thumbnail decoding via `NvAppleImageCache`, tint, `ImageFit`,
/// accessibility alt/role fallback, and OS memory-pressure trimming.
std::shared_ptr<nv::apple::NativeViewComponent> make_image_view_component();

}  // namespace nv::image::apple
NV_APPLE_DEFINE_LAZY_PLUGIN(nv::image::apple::make_image_view_component, NV_TABLE_IMAGE_KEY, nullptr)
#endif
