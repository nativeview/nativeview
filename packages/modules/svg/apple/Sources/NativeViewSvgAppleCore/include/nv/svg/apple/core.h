#ifndef NV_SVG_APPLE_CORE_H
#define NV_SVG_APPLE_CORE_H

#include <CoreGraphics/CoreGraphics.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

uint32_t nv_apple_cg_svg_resolve_paint(uint32_t untinted_rgba, bool current_color, bool has_tint, uint32_t tint_rgba);
bool nv_apple_cg_svg_view_box_transform(float vb_x, float vb_y, float vb_w, float vb_h, float dst_w, float dst_h,
                                         float * _Nullable out_scale, float * _Nullable out_tx, float * _Nullable out_ty);
bool nv_apple_cg_svg_render_bytes(CGContextRef _Nullable ctx, CGRect bounds, const uint8_t * _Nullable bytes,
                                   size_t byte_len, bool has_tint, uint32_t tint_rgba, bool mirror_horizontal);
bool nv_apple_cg_svg_render_words(CGContextRef _Nullable ctx, CGRect bounds, const uint32_t * _Nullable words,
                                   size_t word_count, bool has_tint, uint32_t tint_rgba, bool mirror_horizontal);

#ifdef __cplusplus
}
#endif

#endif /* NV_SVG_APPLE_CORE_H */
