#ifndef NVE_APPLE_CG_DRAW_CORE_H
#define NVE_APPLE_CG_DRAW_CORE_H

#include <CoreGraphics/CoreGraphics.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

enum {
  NVE_APPLE_CG_DRAW_LIST_MAX_OPS = 65536u, NVE_APPLE_CG_DRAW_LIST_MAX_POLYLINE_POINTS = 16384u,
  NVE_APPLE_CG_DRAW_LIST_MAX_CLIP_DEPTH = 64u, NVE_APPLE_CG_SVG_MAX_OPS = 1048576u,
  NVE_APPLE_CG_SVG_PAINT_FILL = 1u << 0, NVE_APPLE_CG_SVG_PAINT_STROKE = 1u << 1,
  NVE_APPLE_CG_SVG_PAINT_EVEN_ODD = 1u << 2, NVE_APPLE_CG_SVG_PAINT_FILL_CURRENT_COLOR = 1u << 3,
  NVE_APPLE_CG_SVG_PAINT_STROKE_CURRENT_COLOR = 1u << 4,
};

bool nve_apple_cg_draw_list_render_bytes(CGContextRef _Nullable ctx, CGRect bounds, CGFloat corner_radius, const uint8_t * _Nullable bytes, size_t byte_len);
bool nve_apple_cg_draw_list_render_words(CGContextRef _Nullable ctx, CGRect bounds, CGFloat corner_radius, const uint32_t * _Nullable words, size_t word_count);
uint32_t nve_apple_cg_svg_resolve_paint(uint32_t untinted_rgba, bool current_color, bool has_tint, uint32_t tint_rgba);
bool nve_apple_cg_svg_view_box_transform(float vb_x, float vb_y, float vb_w, float vb_h, float dst_w, float dst_h, float * _Nullable out_scale, float * _Nullable out_tx, float * _Nullable out_ty);
bool nve_apple_cg_svg_render_bytes(CGContextRef _Nullable ctx, CGRect bounds, const uint8_t * _Nullable bytes, size_t byte_len, bool has_tint, uint32_t tint_rgba);
bool nve_apple_cg_svg_render_words(CGContextRef _Nullable ctx, CGRect bounds, const uint32_t * _Nullable words, size_t word_count, bool has_tint, uint32_t tint_rgba);

#ifdef __cplusplus
}
#endif

#endif /* NVE_APPLE_CG_DRAW_CORE_H */
