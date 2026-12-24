// NV host runtime: pure C/ObjC CoreGraphics helpers shared across Apple render cores and plugins
// (little-endian word readers, cached sRGB color space, and packed RGBA8888 fill/stroke setters).
#ifndef NV_HOST_APPLE_CG_H
#define NV_HOST_APPLE_CG_H

#include <CoreGraphics/CoreGraphics.h>
#include <dispatch/dispatch.h>
#include <stdbool.h>
#include <stdint.h>
#include <string.h>

#ifdef __cplusplus
extern "C" {
#endif

static inline uint32_t nv_cg_read_u32(const uint8_t *p) {
  uint32_t v = 0u;
  memcpy(&v, p, 4u);
  return v;
}

static inline float nv_cg_read_f32(const uint8_t *p) {
  float v = 0.0f;
  memcpy(&v, p, 4u);
  return v;
}

static inline CGColorSpaceRef nv_cg_srgb_space(void) {
  static CGColorSpaceRef space = NULL;
  static dispatch_once_t once;
  dispatch_once(&once, ^{
    space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    if (space == NULL) space = CGColorSpaceCreateDeviceRGB();
  });
  return space;
}

static inline void nv_cg_set_rgba(CGContextRef ctx, uint32_t c, bool fill) {
  const CGFloat comps[4] = {
      (CGFloat)(c & 0xFFu) / (CGFloat)255,
      (CGFloat)((c >> 8u) & 0xFFu) / (CGFloat)255,
      (CGFloat)((c >> 16u) & 0xFFu) / (CGFloat)255,
      (CGFloat)((c >> 24u) & 0xFFu) / (CGFloat)255,
  };
  if (fill) CGContextSetFillColor(ctx, comps); else CGContextSetStrokeColor(ctx, comps);
}

static inline void nv_cg_set_rgb_fill(CGContextRef ctx, uint32_t rgba) {
  CGContextSetRGBFillColor(
      ctx,
      (CGFloat)(rgba & 0xFFu) / (CGFloat)255,
      (CGFloat)((rgba >> 8u) & 0xFFu) / (CGFloat)255,
      (CGFloat)((rgba >> 16u) & 0xFFu) / (CGFloat)255,
      (CGFloat)((rgba >> 24u) & 0xFFu) / (CGFloat)255);
}

#ifdef __cplusplus
}
#endif

#endif /* NV_HOST_APPLE_CG_H */
