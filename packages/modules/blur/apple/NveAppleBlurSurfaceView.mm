#import "NveAppleBlurSurfaceView.h"

#if !TARGET_OS_WATCH

#include <nve/blur/nve_blur_tables.generated.h>
#include <nve/host/bound_table.hpp>

static_assert(NVE_APPLE_BLUR_MATERIAL_ULTRA_THIN == NVE_BLUR_MATERIAL_ULTRA_THIN, "Blur material enum mismatch");
static_assert(NVE_APPLE_BLUR_MATERIAL_THIN == NVE_BLUR_MATERIAL_THIN, "Blur material enum mismatch");
static_assert(NVE_APPLE_BLUR_MATERIAL_REGULAR == NVE_BLUR_MATERIAL_REGULAR, "Blur material enum mismatch");
static_assert(NVE_APPLE_BLUR_MATERIAL_THICK == NVE_BLUR_MATERIAL_THICK, "Blur material enum mismatch");
static_assert(NVE_APPLE_BLUR_MATERIAL_CHROME == NVE_BLUR_MATERIAL_CHROME, "Blur material enum mismatch");
static_assert(NVE_APPLE_BLUR_MATERIAL_SYSTEM_MATERIAL == NVE_BLUR_MATERIAL_SYSTEM_MATERIAL,
              "Blur material enum mismatch");

@implementation NveAppleBlurSurfaceView (NveCxxBridge)

- (nve::blur::apple::BlurMaterial)nveBlurMaterial {
  return static_cast<nve::blur::apple::BlurMaterial>(self.nveBlurMaterialRaw);
}

- (void)applyBlurProps:(const nve::blur::apple::BlurSurfaceProps &)props {
  [self applyBlurProps:props baseOpacity:1.0f visible:YES];
}

- (void)applyBlurProps:(const nve::blur::apple::BlurSurfaceProps &)props
           baseOpacity:(float)baseOpacity
               visible:(BOOL)visible {
  [self applyBlurMaterialRaw:static_cast<uint32_t>(props.material)
                   intensity:props.intensity
                     hasTint:props.tint_rgba.has_value() ? YES : NO
                    tintRgba:props.tint_rgba.value_or(0u)
                 baseOpacity:baseOpacity
                     visible:visible];
}

@end

namespace nve::blur::apple {

namespace {

class BlurTablePlugin final : public nve::apple::TablePlugin {
 public:
  uint64_t table_key() const noexcept override { return NVE_TABLE_BLUR_SURFACE_KEY; }

  void bind(const nve::host::SceneReader &scene) noexcept override {
    table_.bind(scene, NVE_TABLE_BLUR_SURFACE_DESC);
  }

  bool matches(uint32_t node_index) const noexcept override { return table_.has(node_index); }

  NvePlatformView *_Nullable create_view(const nve::apple::TablePluginContext &ctx) override {
    (void)ctx;
    return [[NveAppleBlurSurfaceView alloc] initWithFrame:CGRectZero];
  }

  void update_view(NvePlatformView *_Nonnull view, const nve::apple::TablePluginContext &ctx) override {
    if (![view isKindOfClass:[NveAppleBlurSurfaceView class]]) return;
    const nve::host::RowRef row = table_.at(ctx.node_index);
    const uint32_t rawMat = row.bits(NVE_TABLE_BLUR_SURFACE_MATERIAL);
    const float intensity = row.f32(NVE_TABLE_BLUR_SURFACE_INTENSITY);
    const auto tint = row.opt_color(NVE_TABLE_BLUR_SURFACE_TINT);
    const float baseOpacity = ctx.view_data != nullptr ? ctx.view_data->style.opacity : 1.0f;
    const BOOL visible = (ctx.view_data == nullptr || ctx.view_data->style.visible) ? YES : NO;
    [(NveAppleBlurSurfaceView *)view applyBlurMaterialRaw:rawMat
                                                intensity:intensity
                                                  hasTint:tint.has_value() ? YES : NO
                                                 tintRgba:tint ? tint->packed : 0u
                                              baseOpacity:baseOpacity
                                                  visible:visible];
  }

  NvePlatformView *_Nullable child_container(NvePlatformView *_Nonnull view) const override {
#if TARGET_OS_OSX
    return view;
#else
    if ([view isKindOfClass:[NveAppleBlurSurfaceView class]]) {
      return ((NveAppleBlurSurfaceView *)view).contentView;
    }
    return view;
#endif
  }

 private:
  nve::host::BoundTable table_;
};

}  // namespace

std::shared_ptr<nve::apple::TablePlugin> make_blur_table_plugin() {
  return std::make_shared<BlurTablePlugin>();
}

}  // namespace nve::blur::apple

#endif
