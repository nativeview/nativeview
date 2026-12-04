#pragma once

#import "nve_blur_apple_core.h"

#if !TARGET_OS_WATCH
#import "NveAppleTablePlugin.h"
#endif

#include <cstdint>
#include <memory>
#include <optional>

namespace nve::blur::apple {

enum class BlurMaterial : uint32_t {
  UltraThin = NVE_APPLE_BLUR_MATERIAL_ULTRA_THIN,
  Thin = NVE_APPLE_BLUR_MATERIAL_THIN,
  Regular = NVE_APPLE_BLUR_MATERIAL_REGULAR,
  Thick = NVE_APPLE_BLUR_MATERIAL_THICK,
  Chrome = NVE_APPLE_BLUR_MATERIAL_CHROME,
  SystemMaterial = NVE_APPLE_BLUR_MATERIAL_SYSTEM_MATERIAL,
};

struct BlurSurfaceProps {
  BlurMaterial material{BlurMaterial::Regular};
  float intensity{1.0f};
  std::optional<uint32_t> tint_rgba;
};

#if !TARGET_OS_WATCH
/// Returns a `NativeViewComponent` binding `nve.blur_surface` (`NVE_TABLE_BLUR_SURFACE_DESC`) to
/// `NveAppleBlurSurfaceView` via `nve::host::BoundTable`.
std::shared_ptr<nve::apple::NativeViewComponent> make_blur_table_plugin();
#endif

}  // namespace nve::blur::apple

#if !TARGET_OS_WATCH
NS_ASSUME_NONNULL_BEGIN

@interface NveAppleBlurSurfaceView (NveCxxBridge)
@property (nonatomic, readonly) nve::blur::apple::BlurMaterial nveBlurMaterial;
- (void)applyBlurProps:(const nve::blur::apple::BlurSurfaceProps &)props;
- (void)applyBlurProps:(const nve::blur::apple::BlurSurfaceProps &)props
           baseOpacity:(float)baseOpacity
               visible:(BOOL)visible;
@end

NS_ASSUME_NONNULL_END
#endif
