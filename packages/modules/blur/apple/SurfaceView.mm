#import <nv/blur/apple/surface_view.h>

#if !TARGET_OS_WATCH

#include <nv/blur/nv_blur_tables.generated.h>
#include <nv/host/bound_table.hpp>

static_assert(NV_APPLE_BLUR_MATERIAL_ULTRA_THIN == NV_BLUR_MATERIAL_ULTRA_THIN, "Blur material enum mismatch");
static_assert(NV_APPLE_BLUR_MATERIAL_THIN == NV_BLUR_MATERIAL_THIN, "Blur material enum mismatch");
static_assert(NV_APPLE_BLUR_MATERIAL_REGULAR == NV_BLUR_MATERIAL_REGULAR, "Blur material enum mismatch");
static_assert(NV_APPLE_BLUR_MATERIAL_THICK == NV_BLUR_MATERIAL_THICK, "Blur material enum mismatch");
static_assert(NV_APPLE_BLUR_MATERIAL_CHROME == NV_BLUR_MATERIAL_CHROME, "Blur material enum mismatch");
static_assert(NV_APPLE_BLUR_MATERIAL_SYSTEM_MATERIAL == NV_BLUR_MATERIAL_SYSTEM_MATERIAL,
              "Blur material enum mismatch");

@implementation NvAppleBlurSurfaceView (NvCxxBridge)

- (nv::blur::apple::BlurMaterial)nvBlurMaterial {
  return static_cast<nv::blur::apple::BlurMaterial>(self.nvBlurMaterialRaw);
}

- (void)applyBlurProps:(const nv::blur::apple::BlurSurfaceProps &)props {
  [self applyBlurProps:props baseOpacity:1.0f visible:YES];
}

- (void)applyBlurProps:(const nv::blur::apple::BlurSurfaceProps &)props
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

namespace nv::blur::apple {

namespace {

class BlurTablePlugin final : public nv::apple::NativeViewComponent {
 public:
  uint64_t table_key() const noexcept override { return NV_TABLE_BLUR_SURFACE_KEY; }
  bool needs_view_data() const noexcept override { return true; }

  void bind(const nv::host::SceneReader &scene) noexcept override {
    table_.bind(scene, NV_TABLE_BLUR_SURFACE_DESC);
  }

  NvPlatformView *_Nullable create_view(const nv::apple::TablePluginContext &ctx) override {
    (void)ctx;
    return [[NvAppleBlurSurfaceView alloc] initWithFrame:CGRectZero];
  }

  void update_view(NvPlatformView *_Nonnull view, const nv::apple::TablePluginContext &ctx) override {
    if (![view isKindOfClass:[NvAppleBlurSurfaceView class]]) return;
    const nv::host::RowRef row = table_.at(ctx.node_index);
    const uint32_t rawMat = row.bits(NV_TABLE_BLUR_SURFACE_MATERIAL);
    const float intensity = row.f32(NV_TABLE_BLUR_SURFACE_INTENSITY);
    const auto tint = row.opt_color(NV_TABLE_BLUR_SURFACE_TINT);
    const float baseOpacity = ctx.view_data != nullptr ? ctx.view_data->style.opacity : 1.0f;
    const BOOL visible = (ctx.view_data == nullptr || ctx.view_data->style.visible) ? YES : NO;
    const CGFloat radius =
        ctx.view_data != nullptr ? static_cast<CGFloat>(ctx.view_data->style.border_radius) : 0.0;
    const BOOL continuous =
        (ctx.view_data != nullptr && ctx.view_data->style.corner_curve == NV_CORNER_CURVE_CONTINUOUS) ? YES : NO;
    NvAppleBlurSurfaceView *blurView = (NvAppleBlurSurfaceView *)view;
#if !TARGET_OS_OSX
    if (ctx.view_data != nullptr && ctx.view_data->style.clips_children) {
      blurView.clipsToBounds = YES;
    }
#endif
    [blurView applyBlurMaterialRaw:rawMat
                         intensity:intensity
                           hasTint:tint.has_value() ? YES : NO
                          tintRgba:tint ? tint->packed : 0u
                       baseOpacity:baseOpacity
                           visible:visible
                      cornerRadius:radius
                 continuousCorners:continuous];
  }

  NvPlatformView *_Nullable child_container(NvPlatformView *_Nonnull view) const override {
#if TARGET_OS_OSX
    return view;
#else
    if ([view isKindOfClass:[NvAppleBlurSurfaceView class]]) {
      return ((NvAppleBlurSurfaceView *)view).contentView;
    }
    return view;
#endif
  }

 private:
  nv::host::BoundTable table_;
};

}  // namespace

std::shared_ptr<nv::apple::NativeViewComponent> make_blur_table_plugin() {
  return std::make_shared<BlurTablePlugin>();
}

}  // namespace nv::blur::apple

#endif
