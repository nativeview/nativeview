#pragma once

#import <nv/apple/support.h>
#include <array>

// The applied values are also the source of truth on geometry-only updates.
@interface NvAppliedLayerStyle : NSObject <CALayerDelegate> {
 @public
  uint32_t backgroundRgba;
  std::optional<nv::host::WideColor> backgroundWideColor;
  std::optional<nv::host::BackgroundFill> backgroundGradient;
  uint32_t borderRgba;
  uint32_t outlineRgba;
  float borderWidth;
  uint8_t borderStyle;
  float borderRadius;
  float outlineWidth;
  float outlineOffset;
  uint8_t outlineStyle;
  nv::host::ResolvedBoxBorders resolvedBorders;
  CGSize box;
  uint8_t cornerCurve;
  bool clipsChildren;
  bool paintAsSibling;
#if TARGET_OS_OSX
  __weak CALayer *paintOwner;
  __weak CALayer *siblingRingLayer;
  __weak CALayer *siblingOutlineLayer;
#endif
  CALayer *paintHostLayer;  // gradient on a rectangle, paint group on a border shape
  CAGradientLayer *conicGradientLayer;  // square conic sublayer oriented to container contentsAreFlipped
  uint32_t sceneEpoch;
  uint32_t clipPathRes;
  uint32_t borderShapeRes;
  uint32_t maskImageRes;
  std::vector<uint8_t> clipPathBytes;
  std::vector<uint8_t> borderShapeBytes;
  std::vector<uint8_t> maskImageBytes;
  std::vector<nv::host::BoxShadow> boxShadows;
}
- (void)placePaintBelow:(CALayer *)layer;
- (void)removePaint;
#if TARGET_OS_OSX
- (void)clearPaintOwnerIfUnused;
#endif
- (BOOL)needsGradientLayer;
@end

namespace nv::apple {

NvAppliedLayerStyle *applied_layer_style(CALayer *layer);
CALayer *sibling_host(CALayer *layer);
void apply_box_paint(CALayer *layer, NvAppliedLayerStyle *state, bool gradient_changed);
void sync_box_paint_host(CALayer *layer);
void apply_box_shape_mask_insets(CALayer *layer, std::span<const uint8_t> bytes, bool clips_children,
                                 std::array<float, 4> side_insets, CGSize box);
void clear_layer_masks(CALayer *layer);
void reset_layer_filters_for_recycle(CALayer *layer);
void rehide_uikit_ci_originals(CALayer *layer);
void restore_uikit_ci_originals(CALayer *layer);
void refresh_uikit_ci_overlay(CALayer *layer, CGSize box);
void sync_blend_mode_superview(NvPlatformView *view);
NSDictionary<NSString *, id<CAAction>> *paint_layer_actions();
void sync_y_down_geometry(CALayer *child, CALayer *parent);
float cgpath_perimeter(CGPathRef path) noexcept;
void apply_border_dash_pattern(CAShapeLayer *layer, uint8_t style, float width, float perimeter_px = 0.0f,
                               bool has_dash = false, const nv::host::DashPattern &dash = {});
CAShapeLayer *make_border_shape_sublayer(CGSize box);
CALayer *make_edge_stripe_layer(NvAppliedLayerStyle *state, CGSize box,
                                CGPathRef outerPath, bool shapeEvenOdd);
void append_per_side_border_sublayers(NSMutableArray<CALayer *> *subs, NvAppliedLayerStyle *state,
                                      CGSize box, CGPathRef outerPath, bool shapeEvenOdd);
void apply_custom_borders_layer(CALayer *layer, NvAppliedLayerStyle *state, CGSize box);
void sync_custom_borders_layer_host(CALayer *layer);
void remove_custom_borders_layer(CALayer *layer);
void apply_focus_ring_layer(CALayer *layer, NvAppliedLayerStyle *state, CGSize box);
void sync_focus_ring_layer_host(CALayer *layer);
void remove_focus_ring_layer(CALayer *layer);
void apply_outline_layer(CALayer *layer, NvAppliedLayerStyle *state, CGSize box);
bool configure_box_shape_outline_layer(CAShapeLayer *outline, NvAppliedLayerStyle *state, CGSize box);
void place_sibling_ring_above(CALayer *owner, CALayer *ring);
void place_sibling_outline_above(CALayer *owner, CALayer *outline);

}  // namespace nv::apple
