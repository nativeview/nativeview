#pragma once

#import <nv/apple/support.h>

// The applied values are also the source of truth on geometry-only updates.
@interface NvAppliedLayerStyle : NSObject <CALayerDelegate> {
 @public
  uint32_t backgroundRgba;
  std::optional<nv::host::WideColor> backgroundWideColor;
  std::optional<nv::host::BackgroundFill> backgroundGradient;
  uint32_t borderRgba;
  uint32_t outlineRgba;
  float borderWidth;
  float borderRadius;
  float outlineWidth;
  float outlineOffset;
  CGSize box;
  uint8_t cornerCurve;
  bool clipsChildren;
  bool paintAsSibling;
#if TARGET_OS_OSX
  __weak CALayer *paintOwner;
#endif
  CALayer *paintHostLayer;  // gradient on a rectangle, paint group on a border shape
  CAGradientLayer *conicGradientLayer;  // square conic sublayer oriented to container contentsAreFlipped
  uint32_t sceneEpoch;
  uint32_t clipPathRes;
  uint32_t borderShapeRes;
  std::vector<uint8_t> clipPathBytes;
  std::vector<uint8_t> borderShapeBytes;
  std::vector<nv::host::BoxShadow> boxShadows;
}
- (void)placePaintBelow:(CALayer *)layer;
- (void)removePaint;
- (BOOL)needsGradientLayer;
@end

namespace nv::apple {

NvAppliedLayerStyle *applied_layer_style(CALayer *layer);
CALayer *sibling_host(CALayer *layer);
void apply_box_paint(CALayer *layer, NvAppliedLayerStyle *state, bool gradient_changed);
void sync_box_paint_host(CALayer *layer);
void clear_layer_masks(CALayer *layer);
NSDictionary<NSString *, id<CAAction>> *paint_layer_actions();

}  // namespace nv::apple
