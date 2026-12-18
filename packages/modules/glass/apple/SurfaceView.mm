#import <nv/glass/apple/surface_view.h>

#if !TARGET_OS_WATCH

#include <nv/host/bound_table.hpp>

#include <cmath>

static_assert(NV_APPLE_GLASS_VARIANT_REGULAR == NV_GLASS_VARIANT_REGULAR, "Glass variant mismatch");
static_assert(NV_APPLE_GLASS_VARIANT_CLEAR == NV_GLASS_VARIANT_CLEAR, "Glass variant mismatch");
static_assert(NV_APPLE_GLASS_VARIANT_TINTED == NV_GLASS_VARIANT_TINTED, "Glass variant mismatch");
static_assert(NV_APPLE_GLASS_VARIANT_CONTAINER == NV_GLASS_VARIANT_CONTAINER, "Glass variant mismatch");

namespace nv::glass::apple {

namespace {

class GlassTablePlugin final : public nv::apple::NativeViewComponent {
 public:
  uint64_t table_key() const noexcept override { return NV_TABLE_GLASS_KEY; }
  bool needs_view_data() const noexcept override { return true; }
  bool uses_host_press_recognizer() const noexcept override { return true; }

  void bind(const nv::host::SceneReader &scene) noexcept override {
    table_.bind(scene, NV_TABLE_GLASS_DESC);
  }

  NvPlatformView *_Nullable create_view(const nv::apple::TablePluginContext &ctx) override {
    const nv::host::RowRef row = table_.at(ctx.node_index);
    const uint32_t rawVariant = row.present() ? row.bits(NV_TABLE_GLASS_VARIANT) : NV_GLASS_VARIANT_REGULAR;
    const BOOL isContainer = (rawVariant == NV_GLASS_VARIANT_CONTAINER) ? YES : NO;
    return [[NvAppleGlassSurfaceView alloc] initWithFrame:CGRectZero isContainer:isContainer];
  }

  void update_view(NvPlatformView *_Nonnull view, const nv::apple::TablePluginContext &ctx) override {
    if (![view isKindOfClass:[NvAppleGlassSurfaceView class]]) return;
    const nv::host::RowRef row = table_.at(ctx.node_index);
    const uint32_t rawVariant = row.bits(NV_TABLE_GLASS_VARIANT);
    const uint32_t flags = row.bits(NV_TABLE_GLASS_GLASS_FLAGS);
    const auto tint = row.opt_color(NV_TABLE_GLASS_TINT);
    const float refraction = row.f32(NV_TABLE_GLASS_REFRACTION);
    const float specular = row.f32(NV_TABLE_GLASS_SPECULAR);
    const float overrideRadius = row.f32(NV_TABLE_GLASS_CORNER_RADIUS);
    const float mergeSpacing = row.f32(NV_TABLE_GLASS_MERGE_SPACING);

    const float baseOpacity = ctx.view_data != nullptr ? ctx.view_data->style.opacity : 1.0f;
    const BOOL visible = (ctx.view_data == nullptr || ctx.view_data->style.visible) ? YES : NO;
    const CGFloat visualRadius =
        ctx.view_data != nullptr ? static_cast<CGFloat>(ctx.view_data->style.border_radius) : 0.0;
    const CGFloat radius =
        (std::isfinite(overrideRadius) && overrideRadius >= 0.0f) ? static_cast<CGFloat>(overrideRadius) : visualRadius;
    const BOOL visualContinuous =
        (ctx.view_data != nullptr && ctx.view_data->style.corner_curve == NV_CORNER_CURVE_CONTINUOUS) ? YES : NO;
    const BOOL continuous =
        (visualContinuous || ((flags & NV_GLASS_FLAG_CONTINUOUS_CORNERS) != 0u)) ? YES : NO;

    NvAppleGlassSurfaceView *glassView = (NvAppleGlassSurfaceView *)view;
    [glassView applyGlassVariantRaw:rawVariant
                              flags:flags
                            hasTint:tint.has_value() ? YES : NO
                           tintRgba:tint ? tint->packed : 0u
                         refraction:refraction
                           specular:specular
                       mergeSpacing:static_cast<CGFloat>(mergeSpacing)
                        baseOpacity:baseOpacity
                            visible:visible
                       cornerRadius:radius
                  continuousCorners:continuous];
  }

  NvPlatformView *_Nullable child_container(NvPlatformView *_Nonnull view) const override {
    if ([view isKindOfClass:[NvAppleGlassSurfaceView class]]) {
      return ((NvAppleGlassSurfaceView *)view).nvChildContainer;
    }
    return view;
  }

 private:
  nv::host::BoundTable table_;
};

}  // namespace

std::shared_ptr<nv::apple::NativeViewComponent> make_glass_table_plugin() {
  return std::make_shared<GlassTablePlugin>();
}

}  // namespace nv::glass::apple

#endif
