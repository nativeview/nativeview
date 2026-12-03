#ifndef NVE_CANVAS_APPLE_CORE_H
#define NVE_CANVAS_APPLE_CORE_H

#include <CoreGraphics/CoreGraphics.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

enum {
  NVE_APPLE_CG_DRAW_LIST_MAX_OPS = 65536u,
  NVE_APPLE_CG_DRAW_LIST_MAX_POLYLINE_POINTS = 16384u,
  NVE_APPLE_CG_DRAW_LIST_MAX_CLIP_DEPTH = 64u,
};

bool nve_apple_cg_draw_list_render_bytes(CGContextRef _Nullable ctx, CGRect bounds, CGFloat corner_radius,
                                         const uint8_t * _Nullable bytes, size_t byte_len);
bool nve_apple_cg_draw_list_render_words(CGContextRef _Nullable ctx, CGRect bounds, CGFloat corner_radius,
                                         const uint32_t * _Nullable words, size_t word_count);

#ifdef __cplusplus
}
#endif

#endif /* NVE_CANVAS_APPLE_CORE_H */
