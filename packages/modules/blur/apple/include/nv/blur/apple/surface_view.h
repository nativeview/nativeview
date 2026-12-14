#pragma once

#import "nv/blur/apple/core.h"

#if !TARGET_OS_WATCH
#import <nv/apple/table_plugin.h>
#include <nv/blur/nv_blur_tables.generated.h>
#endif

#include <cstdint>
#include <memory>
#include <optional>

namespace nv::blur::apple {

enum class BlurMaterial : uint32_t {
  UltraThin = NV_APPLE_BLUR_MATERIAL_ULTRA_THIN,
  Thin = NV_APPLE_BLUR_MATERIAL_THIN,
  Regular = NV_APPLE_BLUR_MATERIAL_REGULAR,
  Thick = NV_APPLE_BLUR_MATERIAL_THICK,
  Chrome = NV_APPLE_BLUR_MATERIAL_CHROME,
  SystemMaterial = NV_APPLE_BLUR_MATERIAL_SYSTEM_MATERIAL,
};

struct BlurSurfaceProps {
  BlurMaterial material{BlurMaterial::Regular};
  float intensity{1.0f};
  std::optional<uint32_t> tint_rgba;
};

#if !TARGET_OS_WATCH
/// Returns a `NativeViewComponent` binding `nv.blur_surface` (`NV_TABLE_BLUR_SURFACE_DESC`) to
/// `NvAppleBlurSurfaceView` via `nv::host::BoundTable`.
std::shared_ptr<nv::apple::NativeViewComponent> make_blur_table_plugin();
#endif

}  // namespace nv::blur::apple

#if !TARGET_OS_WATCH
NV_APPLE_DEFINE_LAZY_PLUGIN(nv::blur::apple::make_blur_table_plugin, NV_TABLE_BLUR_SURFACE_KEY, nullptr)
#endif

#if !TARGET_OS_WATCH
NS_ASSUME_NONNULL_BEGIN

@interface NvAppleBlurSurfaceView (NvCxxBridge)
@property (nonatomic, readonly) nv::blur::apple::BlurMaterial nvBlurMaterial;
- (void)applyBlurProps:(const nv::blur::apple::BlurSurfaceProps &)props;
- (void)applyBlurProps:(const nv::blur::apple::BlurSurfaceProps &)props
           baseOpacity:(float)baseOpacity
               visible:(BOOL)visible;
@end

NS_ASSUME_NONNULL_END
#endif
