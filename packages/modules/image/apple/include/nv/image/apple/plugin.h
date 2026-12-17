#pragma once

#import <nv/image/apple/cache.h>
#import <nv/apple/table_plugin.h>
#include <nv/image/nv_image_tables.generated.h>

#include <memory>

NS_ASSUME_NONNULL_BEGIN

/// Native view for `nv.image` nodes: draws `image` framed by `nv::media_fit` (fit, position,
/// view box), tinted by `contentTintColor`, with the row's sampling and rounded clip — through
/// CoreGraphics on macOS and `CALayer` contents on UIKit.
@interface NvAppleImageView : NvPlatformImageView
@property (nonatomic, strong, nullable) NvPlatformImage *image;
@property (nonatomic, strong, nullable) NvPlatformColor *contentTintColor;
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
