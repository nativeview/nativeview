/* Canonical pure-C11 Win32 PMv2 multi-monitor stitched logical <-> physical coordinate transform.
 *
 * Shared by `packages/modules/app-scene/windows/nve_app_scene_win_core.c`,
 * `packages/modules/desktop-menu/windows/nve_desktop_menu_win_core.c`, and
 * `packages/backends/windows/NveWinHostWindow.cpp` so `DisplayInfo`, `TrayAnchorRect`,
 * `compute_flyout_rect`, and `SetWindowPos` operate in ONE coherent, non-overlapping logical DIP
 * space across single-monitor HiDPI (125/150/200%) AND mixed-DPI multi-monitor layouts.
 *
 * Strictly C11 (`/std:c11` MSVC `/W4 /WX` and MinGW `-std=gnu11 -Wall -Wextra -Werror` clean:
 * zero compound literals, zero non-constant aggregate initializers, zero heap allocations). */
#ifndef NVE_OS_MODULES_WIN_DISPLAY_LAYOUT_H
#define NVE_OS_MODULES_WIN_DISPLAY_LAYOUT_H

#include <math.h>
#include <stddef.h>
#include <stdint.h>
#include <string.h>

#ifdef __cplusplus
extern "C" {
#endif

#define NVE_WIN_LAYOUT_MAX_MONITORS 32u

typedef struct NveWinRawMonitor {
  int32_t mon_left;
  int32_t mon_top;
  int32_t mon_right;
  int32_t mon_bottom;
  int32_t work_left;
  int32_t work_top;
  int32_t work_right;
  int32_t work_bottom;
  uint32_t dpi;
  uint32_t display_id;
  uint8_t is_primary;
} NveWinRawMonitor;

typedef struct NveWinLogicalMonitor {
  NveWinRawMonitor raw;
  float bounds_x;
  float bounds_y;
  float bounds_width;
  float bounds_height;
  float work_x;
  float work_y;
  float work_width;
  float work_height;
  float scale_factor;
} NveWinLogicalMonitor;

static inline float nve_win_dpi_to_scale(uint32_t dpi) {
  float s = dpi > 0u ? ((float)dpi / 96.0f) : 1.0f;
  return (s > 0.0f) ? s : 1.0f;
}

static inline int32_t nve_win_round_i32(float v) {
  return (int32_t)(v >= 0.0f ? floorf(v + 0.5f) : ceilf(v - 0.5f));
}

static inline int nve_win_phys_span_overlaps(int32_t a0, int32_t a1, int32_t b0, int32_t b1) {
  int32_t lo = a0 > b0 ? a0 : b0;
  int32_t hi = a1 < b1 ? a1 : b1;
  return hi > lo;
}

static inline int nve_win_logical_rects_overlap(const NveWinLogicalMonitor* a,
                                                const NveWinLogicalMonitor* b) {
  const float eps = 0.25f;
  if (a->bounds_x + a->bounds_width <= b->bounds_x + eps) return 0;
  if (b->bounds_x + b->bounds_width <= a->bounds_x + eps) return 0;
  if (a->bounds_y + a->bounds_height <= b->bounds_y + eps) return 0;
  if (b->bounds_y + b->bounds_height <= a->bounds_y + eps) return 0;
  return 1;
}

static inline void nve_win_fill_work_area(NveWinLogicalMonitor* m) {
  int32_t ww = m->raw.work_right - m->raw.work_left;
  int32_t wh = m->raw.work_bottom - m->raw.work_top;
  if (ww < 1) ww = 1;
  if (wh < 1) wh = 1;
  m->work_x = m->bounds_x + (float)(m->raw.work_left - m->raw.mon_left) / m->scale_factor;
  m->work_y = m->bounds_y + (float)(m->raw.work_top - m->raw.mon_top) / m->scale_factor;
  m->work_width = (float)ww / m->scale_factor;
  m->work_height = (float)wh / m->scale_factor;
}

/* Converts `count` physical Win32 monitors into a deterministic, non-overlapping logical DIP
 * layout anchored at the primary monitor. Shared edges stitch cleanly across mixed DPIs. */
static inline void nve_win_layout_monitors(
    const NveWinRawMonitor* raw,
    size_t count,
    NveWinLogicalMonitor* out) {
  uint8_t placed[NVE_WIN_LAYOUT_MAX_MONITORS];
  size_t queue[NVE_WIN_LAYOUT_MAX_MONITORS];
  size_t q_head = 0u;
  size_t q_tail = 0u;
  size_t primary_idx = 0u;
  size_t i;

  if (raw == NULL || out == NULL || count == 0u) return;
  if (count > NVE_WIN_LAYOUT_MAX_MONITORS) count = NVE_WIN_LAYOUT_MAX_MONITORS;

  memset(placed, 0, sizeof(placed));
  for (i = 0u; i < count; ++i) {
    int32_t mw = raw[i].mon_right - raw[i].mon_left;
    int32_t mh = raw[i].mon_bottom - raw[i].mon_top;
    float s = nve_win_dpi_to_scale(raw[i].dpi);
    if (mw < 1) mw = 1;
    if (mh < 1) mh = 1;
    memset(&out[i], 0, sizeof(out[i]));
    out[i].raw = raw[i];
    if (out[i].raw.display_id == 0u) out[i].raw.display_id = (uint32_t)(i + 1u);
    out[i].scale_factor = s;
    out[i].bounds_width = (float)mw / s;
    out[i].bounds_height = (float)mh / s;
    if (raw[i].is_primary != 0u) primary_idx = i;
  }

  /* Anchor primary monitor at its own scaled origin ((0, 0) on standard Windows). */
  out[primary_idx].bounds_x = (float)raw[primary_idx].mon_left / out[primary_idx].scale_factor;
  out[primary_idx].bounds_y = (float)raw[primary_idx].mon_top / out[primary_idx].scale_factor;
  nve_win_fill_work_area(&out[primary_idx]);
  placed[primary_idx] = 1u;
  queue[q_tail++] = primary_idx;

  /* BFS edge-stitching across touching physical monitor edges. */
  while (q_head < q_tail) {
    size_t a_idx = queue[q_head++];
    const NveWinLogicalMonitor* a = &out[a_idx];
    for (i = 0u; i < count; ++i) {
      int matched = 0;
      if (placed[i] != 0u) continue;
      if (raw[i].mon_left == a->raw.mon_right &&
          nve_win_phys_span_overlaps(raw[i].mon_top, raw[i].mon_bottom,
                                     a->raw.mon_top, a->raw.mon_bottom)) {
        out[i].bounds_x = a->bounds_x + a->bounds_width;
        out[i].bounds_y = a->bounds_y + (float)(raw[i].mon_top - a->raw.mon_top) / a->scale_factor;
        matched = 1;
      } else if (raw[i].mon_right == a->raw.mon_left &&
                 nve_win_phys_span_overlaps(raw[i].mon_top, raw[i].mon_bottom,
                                            a->raw.mon_top, a->raw.mon_bottom)) {
        out[i].bounds_x = a->bounds_x - out[i].bounds_width;
        out[i].bounds_y = a->bounds_y + (float)(raw[i].mon_top - a->raw.mon_top) / a->scale_factor;
        matched = 1;
      } else if (raw[i].mon_top == a->raw.mon_bottom &&
                 nve_win_phys_span_overlaps(raw[i].mon_left, raw[i].mon_right,
                                            a->raw.mon_left, a->raw.mon_right)) {
        out[i].bounds_x = a->bounds_x + (float)(raw[i].mon_left - a->raw.mon_left) / a->scale_factor;
        out[i].bounds_y = a->bounds_y + a->bounds_height;
        matched = 1;
      } else if (raw[i].mon_bottom == a->raw.mon_top &&
                 nve_win_phys_span_overlaps(raw[i].mon_left, raw[i].mon_right,
                                            a->raw.mon_left, a->raw.mon_right)) {
        out[i].bounds_x = a->bounds_x + (float)(raw[i].mon_left - a->raw.mon_left) / a->scale_factor;
        out[i].bounds_y = a->bounds_y - out[i].bounds_height;
        matched = 1;
      }
      if (matched) {
        size_t j;
        for (j = 0u; j < count; ++j) {
          if (placed[j] != 0u && nve_win_logical_rects_overlap(&out[i], &out[j])) {
            if (raw[i].mon_left >= raw[j].mon_right) {
              out[i].bounds_x = out[j].bounds_x + out[j].bounds_width;
            } else if (raw[i].mon_right <= raw[j].mon_left) {
              out[i].bounds_x = out[j].bounds_x - out[i].bounds_width;
            } else if (raw[i].mon_top >= raw[j].mon_bottom) {
              out[i].bounds_y = out[j].bounds_y + out[j].bounds_height;
            } else if (raw[i].mon_bottom <= raw[j].mon_top) {
              out[i].bounds_y = out[j].bounds_y - out[i].bounds_height;
            }
          }
        }
        nve_win_fill_work_area(&out[i]);
        placed[i] = 1u;
        queue[q_tail++] = i;
      }
    }
  }

  /* Disconnected fallback: anchor relative to primary using primary scale, resolving overlaps. */
  for (i = 0u; i < count; ++i) {
    size_t j;
    if (placed[i] != 0u) continue;
    out[i].bounds_x = out[primary_idx].bounds_x +
                      (float)(raw[i].mon_left - raw[primary_idx].mon_left) /
                          out[primary_idx].scale_factor;
    out[i].bounds_y = out[primary_idx].bounds_y +
                      (float)(raw[i].mon_top - raw[primary_idx].mon_top) /
                          out[primary_idx].scale_factor;
    for (j = 0u; j < count; ++j) {
      if (placed[j] != 0u && nve_win_logical_rects_overlap(&out[i], &out[j])) {
        if (raw[i].mon_left >= raw[j].mon_right) {
          out[i].bounds_x = out[j].bounds_x + out[j].bounds_width;
        } else if (raw[i].mon_right <= raw[j].mon_left) {
          out[i].bounds_x = out[j].bounds_x - out[i].bounds_width;
        } else if (raw[i].mon_top >= raw[j].mon_bottom) {
          out[i].bounds_y = out[j].bounds_y + out[j].bounds_height;
        } else {
          out[i].bounds_y = out[j].bounds_y - out[i].bounds_height;
        }
      }
    }
    nve_win_fill_work_area(&out[i]);
    placed[i] = 1u;
  }
}

/* Maps a physical pixel rectangle (e.g. `Shell_NotifyIconGetRect`) into the stitched logical
 * coordinate space using the monitor containing its center (or nearest monitor). */
static inline void nve_win_phys_rect_to_logical(
    const NveWinLogicalMonitor* mons,
    size_t count,
    int32_t left,
    int32_t top,
    int32_t right,
    int32_t bottom,
    float* out_x,
    float* out_y,
    float* out_w,
    float* out_h,
    float* out_scale,
    uint32_t* out_display_id) {
  const NveWinLogicalMonitor* best = NULL;
  double best_dist = 1.0e30;
  double cx = 0.5 * ((double)left + (double)right);
  double cy = 0.5 * ((double)top + (double)bottom);
  size_t i;
  float scale = 1.0f;
  int32_t pw = right - left;
  int32_t ph = bottom - top;
  if (pw < 1) pw = 1;
  if (ph < 1) ph = 1;

  for (i = 0u; i < count; ++i) {
    double dx = 0.0;
    double dy = 0.0;
    double d2;
    if (cx >= (double)mons[i].raw.mon_left && cx < (double)mons[i].raw.mon_right &&
        cy >= (double)mons[i].raw.mon_top && cy < (double)mons[i].raw.mon_bottom) {
      best = &mons[i];
      break;
    }
    if (cx < (double)mons[i].raw.mon_left) dx = (double)mons[i].raw.mon_left - cx;
    else if (cx > (double)mons[i].raw.mon_right) dx = cx - (double)mons[i].raw.mon_right;
    if (cy < (double)mons[i].raw.mon_top) dy = (double)mons[i].raw.mon_top - cy;
    else if (cy > (double)mons[i].raw.mon_bottom) dy = cy - (double)mons[i].raw.mon_bottom;
    d2 = dx * dx + dy * dy;
    if (d2 < best_dist) {
      best_dist = d2;
      best = &mons[i];
    }
  }

  if (best != NULL) {
    scale = best->scale_factor;
    if (out_x != NULL) *out_x = best->bounds_x + (float)(left - best->raw.mon_left) / scale;
    if (out_y != NULL) *out_y = best->bounds_y + (float)(top - best->raw.mon_top) / scale;
    if (out_w != NULL) *out_w = (float)pw / scale;
    if (out_h != NULL) *out_h = (float)ph / scale;
    if (out_scale != NULL) *out_scale = scale;
    if (out_display_id != NULL) *out_display_id = best->raw.display_id;
  } else {
    if (out_x != NULL) *out_x = (float)left;
    if (out_y != NULL) *out_y = (float)top;
    if (out_w != NULL) *out_w = (float)pw;
    if (out_h != NULL) *out_h = (float)ph;
    if (out_scale != NULL) *out_scale = 1.0f;
    if (out_display_id != NULL) *out_display_id = 1u;
  }
}

/* Maps a logical DIP rectangle back to physical virtual-screen pixels + target monitor DPI
 * (inverse of `nve_win_phys_rect_to_logical`, used by `NveWinHostWindow::set_bounds`). */
static inline void nve_win_logical_rect_to_phys(
    const NveWinLogicalMonitor* mons,
    size_t count,
    float lx,
    float ly,
    float lw,
    float lh,
    int32_t* out_x,
    int32_t* out_y,
    int32_t* out_w,
    int32_t* out_h,
    uint32_t* out_dpi) {
  const NveWinLogicalMonitor* best = NULL;
  double best_dist = 1.0e30;
  double cx = (double)lx + 0.5 * (double)lw;
  double cy = (double)ly + 0.5 * (double)lh;
  size_t i;

  for (i = 0u; i < count; ++i) {
    double r = (double)mons[i].bounds_x + (double)mons[i].bounds_width;
    double b = (double)mons[i].bounds_y + (double)mons[i].bounds_height;
    double dx = 0.0;
    double dy = 0.0;
    double d2;
    if (cx >= (double)mons[i].bounds_x && cx <= r &&
        cy >= (double)mons[i].bounds_y && cy <= b) {
      best = &mons[i];
      break;
    }
    if (cx < (double)mons[i].bounds_x) dx = (double)mons[i].bounds_x - cx;
    else if (cx > r) dx = cx - r;
    if (cy < (double)mons[i].bounds_y) dy = (double)mons[i].bounds_y - cy;
    else if (cy > b) dy = cy - b;
    d2 = dx * dx + dy * dy;
    if (d2 < best_dist) {
      best_dist = d2;
      best = &mons[i];
    }
  }

  if (best != NULL) {
    float s = best->scale_factor;
    int32_t pw = nve_win_round_i32(lw * s);
    int32_t ph = nve_win_round_i32(lh * s);
    if (pw < 1) pw = 1;
    if (ph < 1) ph = 1;
    if (out_x != NULL) *out_x = best->raw.mon_left + nve_win_round_i32((lx - best->bounds_x) * s);
    if (out_y != NULL) *out_y = best->raw.mon_top + nve_win_round_i32((ly - best->bounds_y) * s);
    if (out_w != NULL) *out_w = pw;
    if (out_h != NULL) *out_h = ph;
    if (out_dpi != NULL) *out_dpi = best->raw.dpi > 0u ? best->raw.dpi : 96u;
  } else {
    int32_t pw = nve_win_round_i32(lw);
    int32_t ph = nve_win_round_i32(lh);
    if (pw < 1) pw = 1;
    if (ph < 1) ph = 1;
    if (out_x != NULL) *out_x = nve_win_round_i32(lx);
    if (out_y != NULL) *out_y = nve_win_round_i32(ly);
    if (out_w != NULL) *out_w = pw;
    if (out_h != NULL) *out_h = ph;
    if (out_dpi != NULL) *out_dpi = 96u;
  }
}

#ifdef __cplusplus
}
#endif

#endif /* NVE_OS_MODULES_WIN_DISPLAY_LAYOUT_H */
