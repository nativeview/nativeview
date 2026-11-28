#import "NveAppleBlurSurfaceView.h"

#if !TARGET_OS_WATCH

#include <nve/blur/nve_blur_tables.generated.h>
#include <nve/host/bound_table.hpp>

#include <algorithm>
#include <cmath>

namespace nve::blur::apple {

NveBlurPlatformColor *_Nonnull color_from_rgba(uint32_t rgba) {
  const CGFloat r = static_cast<CGFloat>(rgba & 0xFFu) / 255.0;
  const CGFloat g = static_cast<CGFloat>((rgba >> 8u) & 0xFFu) / 255.0;
  const CGFloat b = static_cast<CGFloat>((rgba >> 16u) & 0xFFu) / 255.0;
  const CGFloat a = static_cast<CGFloat>((rgba >> 24u) & 0xFFu) / 255.0;
#if TARGET_OS_OSX
  return [NSColor colorWithSRGBRed:r green:g blue:b alpha:a];
#else
  return [UIColor colorWithRed:r green:g blue:b alpha:a];
#endif
}

namespace {

#if TARGET_OS_OSX
NSVisualEffectMaterial map_macos_blur_material(BlurMaterial mat) noexcept {
  switch (mat) {
    case BlurMaterial::UltraThin:
      return NSVisualEffectMaterialUnderPageBackground;
    case BlurMaterial::Thin:
      return NSVisualEffectMaterialPopover;
    case BlurMaterial::Regular:
      return NSVisualEffectMaterialSidebar;
    case BlurMaterial::Thick:
      return NSVisualEffectMaterialHeaderView;
    case BlurMaterial::Chrome:
      return NSVisualEffectMaterialTitlebar;
    case BlurMaterial::SystemMaterial:
      return NSVisualEffectMaterialContentBackground;
  }
  return NSVisualEffectMaterialSidebar;
}
#else
UIBlurEffectStyle map_ios_blur_style(BlurMaterial mat) noexcept {
  switch (mat) {
    case BlurMaterial::UltraThin:
      return UIBlurEffectStyleSystemUltraThinMaterial;
    case BlurMaterial::Thin:
      return UIBlurEffectStyleSystemThinMaterial;
    case BlurMaterial::Regular:
      return UIBlurEffectStyleSystemMaterial;
    case BlurMaterial::Thick:
      return UIBlurEffectStyleSystemThickMaterial;
    case BlurMaterial::Chrome:
      return UIBlurEffectStyleSystemChromeMaterial;
    case BlurMaterial::SystemMaterial:
      return UIBlurEffectStyleSystemMaterial;
  }
  return UIBlurEffectStyleSystemMaterial;
}
#endif

}  // namespace

}  // namespace nve::blur::apple

NS_ASSUME_NONNULL_BEGIN

#if TARGET_OS_OSX
/// Click-through tint overlay subview for AppKit `NSVisualEffectView`.
@interface NveAppleBlurTintOverlayView : NSView
@end

@implementation NveAppleBlurTintOverlayView
- (BOOL)isFlipped {
  return YES;
}
- (nullable NSView *)hitTest:(NSPoint)point {
  (void)point;
  return nil;
}
@end
#endif

@interface NveAppleBlurSurfaceView ()
@property (nonatomic, readwrite) nve::blur::apple::BlurMaterial nveBlurMaterial;
@property (nonatomic, readwrite) float nveBlurIntensity;
@property (nonatomic, readwrite) float nveEffectiveAlpha;
@property (nonatomic, readwrite) BOOL nveHasTint;
@property (nonatomic, readwrite) uint32_t nveTintRgba;
@end

@implementation NveAppleBlurSurfaceView {
#if TARGET_OS_OSX
  NveAppleBlurTintOverlayView *_tintOverlay;
#endif
}

- (instancetype)initWithFrame:(CGRect)frame {
#if TARGET_OS_OSX
  self = [super initWithFrame:frame];
  if (self) {
    self.wantsLayer = YES;
    self.blendingMode = NSVisualEffectBlendingModeWithinWindow;
    self.state = NSVisualEffectStateActive;
    self.material = NSVisualEffectMaterialSidebar;
    _tintOverlay = [[NveAppleBlurTintOverlayView alloc] initWithFrame:self.bounds];
    _tintOverlay.wantsLayer = YES;
    _tintOverlay.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    [self addSubview:_tintOverlay];
  }
#else
  self = [super initWithEffect:[UIBlurEffect effectWithStyle:UIBlurEffectStyleSystemMaterial]];
  if (self) {
    self.frame = frame;
    self.clipsToBounds = YES;
  }
#endif
  if (self) {
    _nveBlurMaterial = nve::blur::apple::BlurMaterial::Regular;
    _nveBlurIntensity = 1.0f;
    _nveEffectiveAlpha = 1.0f;
    _nveHasTint = NO;
    _nveTintRgba = 0u;
  }
  return self;
}

#if TARGET_OS_OSX
- (BOOL)isFlipped {
  return YES;
}
#endif

- (nullable NveBlurPlatformView *)nveTintOverlayView {
#if TARGET_OS_OSX
  return _tintOverlay;
#else
  return self.contentView;
#endif
}

- (void)applyBlurProps:(const nve::blur::apple::BlurSurfaceProps &)props {
  [self applyBlurProps:props baseOpacity:1.0f visible:YES];
}

- (void)applyBlurProps:(const nve::blur::apple::BlurSurfaceProps &)props
           baseOpacity:(float)baseOpacity
               visible:(BOOL)visible {
  const float clampedIntensity =
      std::isfinite(props.intensity) ? std::clamp(props.intensity, 0.0f, 1.0f) : 1.0f;
  const float clampedBase =
      std::isfinite(baseOpacity) ? std::clamp(baseOpacity, 0.0f, 1.0f) : 1.0f;
  const float effectiveAlpha = visible ? (clampedBase * clampedIntensity) : 0.0f;

  _nveBlurMaterial = props.material;
  _nveBlurIntensity = clampedIntensity;
  _nveEffectiveAlpha = effectiveAlpha;
  _nveHasTint = props.tint_rgba.has_value() ? YES : NO;
  _nveTintRgba = props.tint_rgba.value_or(0u);

#if TARGET_OS_OSX
  self.material = nve::blur::apple::map_macos_blur_material(props.material);
  self.alphaValue = static_cast<CGFloat>(effectiveAlpha);
  if (_tintOverlay != nil) {
    _tintOverlay.frame = self.bounds;
    _tintOverlay.layer.backgroundColor =
        props.tint_rgba.has_value()
            ? nve::blur::apple::color_from_rgba(*props.tint_rgba).CGColor
            : [NSColor clearColor].CGColor;
  }
#else
  self.effect =
      [UIBlurEffect effectWithStyle:nve::blur::apple::map_ios_blur_style(props.material)];
  self.alpha = static_cast<CGFloat>(effectiveAlpha);
  self.contentView.backgroundColor =
      props.tint_rgba.has_value()
          ? nve::blur::apple::color_from_rgba(*props.tint_rgba)
          : [UIColor clearColor];
#endif
}

@end

NS_ASSUME_NONNULL_END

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
    BlurSurfaceProps props{};
    const uint32_t rawMat = row.bits(NVE_TABLE_BLUR_SURFACE_MATERIAL);
    props.material = rawMat <= NVE_BLUR_MATERIAL_SYSTEM_MATERIAL
                         ? static_cast<BlurMaterial>(rawMat)
                         : BlurMaterial::Regular;
    props.intensity = row.f32(NVE_TABLE_BLUR_SURFACE_INTENSITY);
    if (const auto tint = row.opt_color(NVE_TABLE_BLUR_SURFACE_TINT)) {
      props.tint_rgba = tint->packed;
    }
    const float baseOpacity = ctx.view_data != nullptr ? ctx.view_data->style.opacity : 1.0f;
    const BOOL visible = (ctx.view_data == nullptr || ctx.view_data->style.visible) ? YES : NO;
    [(NveAppleBlurSurfaceView *)view applyBlurProps:props baseOpacity:baseOpacity visible:visible];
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
