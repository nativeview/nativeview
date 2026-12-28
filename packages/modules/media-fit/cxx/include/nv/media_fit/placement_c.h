/* Pure C11 header-only media placement math shared by C, Objective-C, and C++ leaves. */
#ifndef NV_MEDIA_FIT_PLACEMENT_C_H
#define NV_MEDIA_FIT_PLACEMENT_C_H

#include <math.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#include "nv/media_fit/nv_media_fit_values.generated.h"

#ifdef __cplusplus
extern "C" {
#endif

#define NV_MEDIA_FIT_MIN_VISIBLE 1e-4f

typedef struct NvMediaFitPlacement {
  float src_x;
  float src_y;
  float src_w;
  float src_h;
  float dst_x;
  float dst_y;
  float dst_w;
  float dst_h;
  float image_x;
  float image_y;
  float image_w;
  float image_h;
} NvMediaFitPlacement;

typedef struct NvMediaFitFraming {
  uint32_t fit;
  float pos_x;
  float pos_y;
  float vb_x;
  float vb_y;
  float vb_w;
  float vb_h;
} NvMediaFitFraming;

static inline bool nv_media_fit_compute_placement(
    float dst_x, float dst_y, float dst_w, float dst_h,
    float img_w, float img_h, NvMediaFitFraming framing,
    NvMediaFitPlacement* out) {
  if (out == NULL) return false;
  if (!isfinite(dst_x) || !isfinite(dst_y) || !isfinite(dst_w) || !isfinite(dst_h) ||
      !isfinite(img_w) || !isfinite(img_h)) {
    return false;
  }
  if (dst_w <= 0.0f || dst_h <= 0.0f || img_w <= 0.0f || img_h <= 0.0f) return false;

  const bool vb_finite = isfinite(framing.vb_x) && isfinite(framing.vb_y) &&
                         isfinite(framing.vb_w) && isfinite(framing.vb_h);
  const float cx = (vb_finite ? framing.vb_x : 0.0f) * img_w;
  const float cy = (vb_finite ? framing.vb_y : 0.0f) * img_h;
  const float cw = (vb_finite ? framing.vb_w : 1.0f) * img_w;
  const float ch = (vb_finite ? framing.vb_h : 1.0f) * img_h;
  if (!isfinite(cx) || !isfinite(cy) || !isfinite(cw) || !isfinite(ch) ||
      !(cw > 0.0f && ch > 0.0f)) {
    return false;
  }

  float fw = 0.0f;
  float fh = 0.0f;
  switch (framing.fit) {
    case NV_IMAGE_FIT_FILL:
      fw = dst_w;
      fh = dst_h;
      break;
    case NV_IMAGE_FIT_CONTAIN: {
      const float s = fminf(dst_w / cw, dst_h / ch);
      fw = cw * s;
      fh = ch * s;
      break;
    }
    case NV_IMAGE_FIT_NONE:
      fw = cw;
      fh = ch;
      break;
    case NV_IMAGE_FIT_SCALE_DOWN: {
      const float s = fminf(fminf(dst_w / cw, dst_h / ch), 1.0f);
      fw = cw * s;
      fh = ch * s;
      break;
    }
    case NV_IMAGE_FIT_COVER:
    default: {
      const float s = fmaxf(dst_w / cw, dst_h / ch);
      fw = cw * s;
      fh = ch * s;
      break;
    }
  }

  const float px = isfinite(framing.pos_x) ? framing.pos_x : 0.5f;
  const float py = isfinite(framing.pos_y) ? framing.pos_y : 0.5f;
  const float ux = dst_x + (dst_w - fw) * px;
  const float uy = dst_y + (dst_h - fh) * py;
  const float sx = fw / cw;
  const float sy = fh / ch;

  NvMediaFitPlacement p;
  p.image_x = ux - cx * sx;
  p.image_y = uy - cy * sy;
  p.image_w = img_w * sx;
  p.image_h = img_h * sy;

  const float x0 = fmaxf(fmaxf(dst_x, ux), p.image_x);
  const float y0 = fmaxf(fmaxf(dst_y, uy), p.image_y);
  const float x1 = fminf(fminf(dst_x + dst_w, ux + fw), p.image_x + p.image_w);
  const float y1 = fminf(fminf(dst_y + dst_h, uy + fh), p.image_y + p.image_h);
  const float vis_w = x1 - x0;
  const float vis_h = y1 - y0;
  if (!(vis_w > NV_MEDIA_FIT_MIN_VISIBLE && vis_h > NV_MEDIA_FIT_MIN_VISIBLE)) return false;

  p.src_x = fminf(fmaxf((x0 - p.image_x) / sx, 0.0f), img_w);
  p.src_y = fminf(fmaxf((y0 - p.image_y) / sy, 0.0f), img_h);
  p.src_w = fminf(fmaxf(vis_w / sx, 0.0f), img_w - p.src_x);
  p.src_h = fminf(fmaxf(vis_h / sy, 0.0f), img_h - p.src_y);
  p.dst_x = x0;
  p.dst_y = y0;
  p.dst_w = vis_w;
  p.dst_h = vis_h;

  if (!isfinite(p.src_x) || !isfinite(p.src_y) || !isfinite(p.src_w) || !isfinite(p.src_h) ||
      !isfinite(p.dst_x) || !isfinite(p.dst_y) || !isfinite(p.dst_w) || !isfinite(p.dst_h) ||
      !isfinite(p.image_x) || !isfinite(p.image_y) || !isfinite(p.image_w) ||
      !isfinite(p.image_h)) {
    return false;
  }
  if (!(p.src_w > 0.0f && p.src_h > 0.0f)) return false;
  *out = p;
  return true;
}

#ifdef __cplusplus
}
#endif

#endif /* NV_MEDIA_FIT_PLACEMENT_C_H */
