/* Zero-dependency portable C11 Baseline JPEG (JFIF) encoder shared by Linux photo capture and
 * RIFF MJPEG-AVI video recording. Implements full 8x8 separable 1D DCT with a precomputed cosine
 * basis LUT and ISO/IEC 10918-1 Baseline coefficient clamping. */
#define _POSIX_C_SOURCE 200809L

#include "internal.h"

#include <math.h>
#include <stdlib.h>
#include <string.h>

typedef struct JpegBuf {
  uint8_t* data;
  size_t len;
  size_t cap;
  bool oom;
  uint32_t bit_buf;
  int bit_cnt;
} JpegBuf;

static void jbuf_put(JpegBuf* jb, uint8_t b) {
  if (jb->oom) return;
  if (jb->len == jb->cap) {
    const size_t next = jb->cap == 0u ? 16384u : jb->cap * 2u;
    uint8_t* p = (uint8_t*)realloc(jb->data, next);
    if (p == NULL) {
      jb->oom = true;
      return;
    }
    jb->data = p;
    jb->cap = next;
  }
  jb->data[jb->len++] = b;
}

static void jbuf_put_be16(JpegBuf* jb, uint16_t v) {
  jbuf_put(jb, (uint8_t)(v >> 8u));
  jbuf_put(jb, (uint8_t)(v & 0xFFu));
}

static void jbuf_put_bits(JpegBuf* jb, uint32_t bits, int count) {
  jb->bit_buf = (jb->bit_buf << count) | (bits & ((1u << count) - 1u));
  jb->bit_cnt += count;
  while (jb->bit_cnt >= 8) {
    jb->bit_cnt -= 8;
    const uint8_t byte = (uint8_t)((jb->bit_buf >> jb->bit_cnt) & 0xFFu);
    jbuf_put(jb, byte);
    if (byte == 0xFFu) jbuf_put(jb, 0x00u);
  }
}

static void jbuf_flush_bits(JpegBuf* jb) {
  if (jb->bit_cnt > 0) jbuf_put_bits(jb, 0x7Fu, 8 - jb->bit_cnt);
}

static uint8_t clamp_u8_int(int v) {
  return v < 0 ? 0u : (v > 255 ? 255u : (uint8_t)v);
}

typedef struct JpegSrc {
  const NvMappedPlane* planes;
  uint32_t plane_count;
  uint8_t pixel_format;
  bool is_yuyv;
} JpegSrc;

static void sample_ycbcr_pixel(
    const JpegSrc* js, uint32_t w, uint32_t h, uint32_t x, uint32_t y,
    float* out_y, float* out_cb, float* out_cr) {
  const uint32_t cx = x < w ? x : w - 1u;
  const uint32_t cy = y < h ? y : h - 1u;
  const NvMappedPlane* p0 = &js->planes[0];
  if (p0->data == NULL || p0->len == 0u) {
    *out_y = 0.0f; *out_cb = 0.0f; *out_cr = 0.0f;
    return;
  }
  if (js->is_yuyv) {
    const uint32_t row_stride = p0->stride_bytes >= w * 2u ? p0->stride_bytes : w * 2u;
    uint32_t pair_x = (cx & ~1u) * 2u;
    if (pair_x + 3u >= row_stride) {
      pair_x = row_stride >= 4u ? ((row_stride - 4u) & ~3u) : 0u;
    }
    const size_t base = (size_t)cy * (size_t)row_stride + (size_t)pair_x;
    const size_t y_off = (size_t)cy * (size_t)row_stride + (size_t)cx * 2u;
    if (y_off < p0->len && base + 3u < p0->len && pair_x + 3u < row_stride) {
      *out_y = (float)p0->data[y_off] - 128.0f;
      *out_cb = (float)p0->data[base + 1u] - 128.0f;
      *out_cr = (float)p0->data[base + 3u] - 128.0f;
      return;
    }
  } else if (js->pixel_format == NV_FRAME_PIXEL_FORMAT_NV12) {
    const uint32_t y_stride = p0->stride_bytes >= w ? p0->stride_bytes : w;
    const size_t y_off = (size_t)cy * (size_t)y_stride + (size_t)cx;
    if (js->plane_count >= 2u && js->planes[1].data != NULL) {
      const NvMappedPlane* p1 = &js->planes[1];
      const uint32_t uv_stride = p1->stride_bytes >= w ? p1->stride_bytes : w;
      uint32_t uv_x = cx & ~1u;
      if (uv_x + 1u >= uv_stride) uv_x = uv_stride >= 2u ? ((uv_stride - 2u) & ~1u) : 0u;
      const size_t uv_off = (size_t)(cy / 2u) * (size_t)uv_stride + (size_t)uv_x;
      if (y_off < p0->len && uv_x + 1u < uv_stride && uv_off + 1u < p1->len) {
        *out_y = (float)p0->data[y_off] - 128.0f;
        *out_cb = (float)p1->data[uv_off] - 128.0f;
        *out_cr = (float)p1->data[uv_off + 1u] - 128.0f;
        return;
      }
    } else {
      uint32_t uv_x = cx & ~1u;
      if (uv_x + 1u >= y_stride) uv_x = y_stride >= 2u ? ((y_stride - 2u) & ~1u) : 0u;
      const size_t uv_off =
          (size_t)y_stride * (size_t)h + (size_t)(cy / 2u) * (size_t)y_stride + (size_t)uv_x;
      if (y_off < p0->len && uv_x + 1u < y_stride && uv_off + 1u < p0->len) {
        *out_y = (float)p0->data[y_off] - 128.0f;
        *out_cb = (float)p0->data[uv_off] - 128.0f;
        *out_cr = (float)p0->data[uv_off + 1u] - 128.0f;
        return;
      }
    }
  } else if (js->pixel_format == NV_FRAME_PIXEL_FORMAT_P010) {
    const uint32_t y_stride = p0->stride_bytes >= w * 2u ? p0->stride_bytes : w * 2u;
    const size_t y_off = (size_t)cy * (size_t)y_stride + (size_t)cx * 2u;
    if (js->plane_count >= 2u && js->planes[1].data != NULL) {
      const NvMappedPlane* p1 = &js->planes[1];
      const uint32_t uv_stride = p1->stride_bytes >= w * 2u ? p1->stride_bytes : w * 2u;
      uint32_t uv_x = (cx & ~1u) * 2u;
      if (uv_x + 3u >= uv_stride) uv_x = uv_stride >= 4u ? ((uv_stride - 4u) & ~3u) : 0u;
      const size_t uv_off = (size_t)(cy / 2u) * (size_t)uv_stride + (size_t)uv_x;
      if (y_off + 1u < p0->len && uv_x + 3u < uv_stride && uv_off + 3u < p1->len) {
        *out_y = (float)p0->data[y_off + 1u] - 128.0f;
        *out_cb = (float)p1->data[uv_off + 1u] - 128.0f;
        *out_cr = (float)p1->data[uv_off + 3u] - 128.0f;
        return;
      }
    } else {
      uint32_t uv_x = (cx & ~1u) * 2u;
      if (uv_x + 3u >= y_stride) uv_x = y_stride >= 4u ? ((y_stride - 4u) & ~3u) : 0u;
      const size_t uv_off =
          (size_t)y_stride * (size_t)h + (size_t)(cy / 2u) * (size_t)y_stride + (size_t)uv_x;
      if (y_off + 1u < p0->len && uv_x + 3u < y_stride && uv_off + 3u < p0->len) {
        *out_y = (float)p0->data[y_off + 1u] - 128.0f;
        *out_cb = (float)p0->data[uv_off + 1u] - 128.0f;
        *out_cr = (float)p0->data[uv_off + 3u] - 128.0f;
        return;
      }
    }
  } else if (js->pixel_format == NV_FRAME_PIXEL_FORMAT_YUV420_888) {
    const uint32_t y_stride = p0->stride_bytes >= w ? p0->stride_bytes : w;
    const size_t y_off = (size_t)cy * (size_t)y_stride + (size_t)cx;
    if (js->plane_count >= 3u && js->planes[1].data != NULL && js->planes[2].data != NULL) {
      const NvMappedPlane* pu = &js->planes[1];
      const NvMappedPlane* pv = &js->planes[2];
      const size_t u_off = (size_t)(cy / 2u) * (size_t)pu->stride_bytes + (size_t)(cx / 2u);
      const size_t v_off = (size_t)(cy / 2u) * (size_t)pv->stride_bytes + (size_t)(cx / 2u);
      if (y_off < p0->len && u_off < pu->len && v_off < pv->len) {
        *out_y = (float)p0->data[y_off] - 128.0f;
        *out_cb = (float)pu->data[u_off] - 128.0f;
        *out_cr = (float)pv->data[v_off] - 128.0f;
        return;
      }
    } else {
      const uint32_t uv_stride = (y_stride + 1u) / 2u;
      const size_t y_plane = (size_t)y_stride * (size_t)h;
      const size_t u_plane = (size_t)uv_stride * (size_t)((h + 1u) / 2u);
      const size_t u_off = y_plane + (size_t)(cy / 2u) * (size_t)uv_stride + (size_t)(cx / 2u);
      const size_t v_off = u_off + u_plane;
      if (y_off < p0->len && u_off < p0->len && v_off < p0->len) {
        *out_y = (float)p0->data[y_off] - 128.0f;
        *out_cb = (float)p0->data[u_off] - 128.0f;
        *out_cr = (float)p0->data[v_off] - 128.0f;
        return;
      }
    }
  } else {
    const uint32_t row_stride = p0->stride_bytes >= w * 4u ? p0->stride_bytes : w * 4u;
    const size_t off = (size_t)cy * (size_t)row_stride + (size_t)cx * 4u;
    if (off + 2u < p0->len) {
      const bool is_bgra = (js->pixel_format == NV_FRAME_PIXEL_FORMAT_BGRA8);
      const float r = (float)p0->data[off + (is_bgra ? 2u : 0u)];
      const float g = (float)p0->data[off + 1u];
      const float b = (float)p0->data[off + (is_bgra ? 0u : 2u)];
      *out_y = 0.299f * r + 0.587f * g + 0.114f * b - 128.0f;
      *out_cb = -0.168736f * r - 0.331264f * g + 0.5f * b;
      *out_cr = 0.5f * r - 0.418688f * g - 0.081312f * b;
      return;
    }
  }
  *out_y = 0.0f;
  *out_cb = 0.0f;
  *out_cr = 0.0f;
}

/* Precomputed orthonormal 1D DCT-II matrix: `C[k][n] = alpha(k) * cos((2n + 1) * k * pi / 16)`. */
static const float kDctC[8][8] = {
    {0.35355339f, 0.35355339f, 0.35355339f, 0.35355339f, 0.35355339f, 0.35355339f, 0.35355339f, 0.35355339f},
    {0.49039264f, 0.41573481f, 0.27778512f, 0.09754516f, -0.09754516f, -0.27778512f, -0.41573481f, -0.49039264f},
    {0.46193977f, 0.19134172f, -0.19134172f, -0.46193977f, -0.46193977f, -0.19134172f, 0.19134172f, 0.46193977f},
    {0.41573481f, -0.09754516f, -0.49039264f, -0.27778512f, 0.27778512f, 0.49039264f, 0.09754516f, -0.41573481f},
    {0.35355339f, -0.35355339f, -0.35355339f, 0.35355339f, 0.35355339f, -0.35355339f, -0.35355339f, 0.35355339f},
    {0.27778512f, -0.49039264f, 0.09754516f, 0.41573481f, -0.41573481f, -0.09754516f, 0.49039264f, -0.27778512f},
    {0.19134172f, -0.46193977f, 0.46193977f, -0.19134172f, -0.19134172f, 0.46193977f, -0.46193977f, 0.19134172f},
    {0.09754516f, -0.27778512f, 0.41573481f, -0.49039264f, 0.49039264f, -0.41573481f, 0.27778512f, -0.09754516f},
};

static const uint8_t kJpegZigzag[64] = {
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5,
    12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21, 28,
    35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51,
    58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63};

static const uint8_t kJpegQuantY[64] = {
    16, 11, 10, 16, 24, 40, 51, 61, 12, 12, 14, 19, 26, 58, 60, 55,
    14, 13, 16, 24, 40, 57, 69, 56, 14, 17, 22, 29, 51, 87, 80, 62,
    18, 22, 37, 56, 68, 109, 103, 77, 24, 35, 55, 64, 81, 104, 113, 92,
    49, 64, 78, 87, 103, 121, 120, 101, 72, 92, 95, 98, 112, 100, 103, 99};

static const uint8_t kJpegQuantC[64] = {
    17, 18, 24, 47, 99, 99, 99, 99, 18, 21, 26, 66, 99, 99, 99, 99,
    24, 26, 56, 99, 99, 99, 99, 99, 47, 66, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99};

static const uint8_t kDcBits[16] = {0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0};
static const uint8_t kDcVals[12] = {0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11};
static const uint8_t kAcBits[16] = {0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 0x7d};
static const uint8_t kAcVals[162] = {
    0x01, 0x02, 0x03, 0x00, 0x04, 0x11, 0x05, 0x12, 0x21, 0x31, 0x41, 0x06, 0x13, 0x51, 0x61, 0x07,
    0x22, 0x71, 0x14, 0x32, 0x81, 0x91, 0xa1, 0x08, 0x23, 0x42, 0xb1, 0xc1, 0x15, 0x52, 0xd1, 0xf0,
    0x24, 0x33, 0x62, 0x72, 0x82, 0x09, 0x0a, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x25, 0x26, 0x27, 0x28,
    0x29, 0x2a, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49,
    0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69,
    0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89,
    0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7,
    0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3, 0xc4, 0xc5,
    0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda, 0xe1, 0xe2,
    0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9, 0xea, 0xf1, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8,
    0xf9, 0xfa};

static void build_huff_table(
    const uint8_t bits[16], const uint8_t* vals, uint16_t codes[256], uint8_t lens[256]) {
  memset(codes, 0, sizeof(uint16_t) * 256u);
  memset(lens, 0, sizeof(uint8_t) * 256u);
  uint16_t code = 0u;
  size_t k = 0u;
  for (uint8_t len = 1u; len <= 16u; ++len) {
    for (uint8_t i = 0u; i < bits[len - 1u]; ++i) {
      const uint8_t sym = vals[k++];
      codes[sym] = code++;
      lens[sym] = len;
    }
    code = (uint16_t)(code << 1u);
  }
}

static void jpeg_write_dht(JpegBuf* jb, uint8_t tc_th, const uint8_t bits[16],
                           const uint8_t* vals, size_t nvals) {
  jbuf_put_be16(jb, 0xFFC4u);
  jbuf_put_be16(jb, (uint16_t)(2u + 1u + 16u + nvals));
  jbuf_put(jb, tc_th);
  for (size_t i = 0u; i < 16u; ++i) jbuf_put(jb, bits[i]);
  for (size_t i = 0u; i < nvals; ++i) jbuf_put(jb, vals[i]);
}

static int clamp_int(int v, int lo, int hi) {
  return v < lo ? lo : (v > hi ? hi : v);
}

static void dct8x8_separable(const float block[64], float out[64]) {
  float tmp[64];
  for (int y = 0; y < 8; ++y) {
    const float* row = &block[y * 8];
    for (int u = 0; u < 8; ++u) {
      const float* cu = kDctC[u];
      tmp[y * 8 + u] = row[0] * cu[0] + row[1] * cu[1] + row[2] * cu[2] + row[3] * cu[3] +
                       row[4] * cu[4] + row[5] * cu[5] + row[6] * cu[6] + row[7] * cu[7];
    }
  }
  for (int u = 0; u < 8; ++u) {
    for (int v = 0; v < 8; ++v) {
      const float* cv = kDctC[v];
      out[v * 8 + u] = tmp[0 * 8 + u] * cv[0] + tmp[1 * 8 + u] * cv[1] +
                       tmp[2 * 8 + u] * cv[2] + tmp[3 * 8 + u] * cv[3] +
                       tmp[4 * 8 + u] * cv[4] + tmp[5 * 8 + u] * cv[5] +
                       tmp[6 * 8 + u] * cv[6] + tmp[7 * 8 + u] * cv[7];
    }
  }
}

static void encode_block(
    JpegBuf* jb, const float block[64], const uint8_t qtbl[64], int* prev_dc,
    const uint16_t dc_codes[256], const uint8_t dc_lens[256],
    const uint16_t ac_codes[256], const uint8_t ac_lens[256]) {
  float dct[64];
  dct8x8_separable(block, dct);

  /* ISO/IEC 10918-1 Baseline 8-bit: DC in [-1023..1023] (diff in [-2046..2046], cat 0..11),
   * AC in [-1023..1023] (cat 1..10, matching Annex K Table K.5 without bitstream corruption). */
  const int dc = clamp_int((int)lrintf(dct[0] / (float)qtbl[0]), -1023, 1023);
  const int diff = clamp_int(dc - *prev_dc, -2047, 2047);
  *prev_dc = dc;

  int mag = diff < 0 ? -diff : diff;
  int cat = 0;
  while (mag > 0) {
    mag >>= 1;
    cat += 1;
  }
  jbuf_put_bits(jb, dc_codes[(uint8_t)cat], (int)dc_lens[(uint8_t)cat]);
  if (cat > 0) {
    const uint32_t vbits = diff < 0 ? (uint32_t)(diff + ((1 << cat) - 1)) : (uint32_t)diff;
    jbuf_put_bits(jb, vbits, cat);
  }

  int zero_run = 0;
  for (int k = 1; k < 64; ++k) {
    const int idx = (int)kJpegZigzag[k];
    const int val = clamp_int((int)lrintf(dct[idx] / (float)qtbl[idx]), -1023, 1023);
    if (val == 0) {
      zero_run += 1;
      continue;
    }
    while (zero_run >= 16) {
      jbuf_put_bits(jb, ac_codes[0xF0u], (int)ac_lens[0xF0u]);
      zero_run -= 16;
    }
    int amag = val < 0 ? -val : val;
    int acat = 0;
    while (amag > 0) {
      amag >>= 1;
      acat += 1;
    }
    const uint8_t sym = (uint8_t)((zero_run << 4) | acat);
    jbuf_put_bits(jb, ac_codes[sym], (int)ac_lens[sym]);
    const uint32_t abits = val < 0 ? (uint32_t)(val + ((1 << acat) - 1)) : (uint32_t)val;
    jbuf_put_bits(jb, abits, acat);
    zero_run = 0;
  }
  if (zero_run > 0) jbuf_put_bits(jb, ac_codes[0x00u], (int)ac_lens[0x00u]);
}

static bool encode_baseline_jpeg_src(
    const JpegSrc* js, uint32_t w, uint32_t h, uint8_t quality,
    uint8_t** out_bytes, size_t* out_len) {
  if (js == NULL || js->planes == NULL || js->plane_count == 0u ||
      js->planes[0].data == NULL || js->planes[0].len == 0u ||
      w == 0u || h == 0u || w > 65535u || h > 65535u ||
      out_bytes == NULL || out_len == NULL) {
    return false;
  }
  const int q = quality == 0u ? (int)NV_CAMERA_DEFAULT_SNAPSHOT_QUALITY
                              : (quality > 100u ? 100 : (int)quality);
  const int scale = q < 50 ? (5000 / q) : (200 - q * 2);
  uint8_t qy[64], qc[64];
  for (int i = 0; i < 64; ++i) {
    const int vy = (kJpegQuantY[i] * scale + 50) / 100;
    const int vc = (kJpegQuantC[i] * scale + 50) / 100;
    qy[i] = clamp_u8_int(vy < 1 ? 1 : vy);
    qc[i] = clamp_u8_int(vc < 1 ? 1 : vc);
  }

  uint16_t dc_codes[256], ac_codes[256];
  uint8_t dc_lens[256], ac_lens[256];
  build_huff_table(kDcBits, kDcVals, dc_codes, dc_lens);
  build_huff_table(kAcBits, kAcVals, ac_codes, ac_lens);

  JpegBuf jb;
  memset(&jb, 0, sizeof(jb));
  jbuf_put_be16(&jb, 0xFFD8u);
  jbuf_put_be16(&jb, 0xFFE0u);
  jbuf_put_be16(&jb, 16u);
  static const uint8_t kJfif[14] = {'J', 'F', 'I', 'F', 0, 1, 1, 0, 0, 1, 0, 1, 0, 0};
  for (size_t i = 0u; i < sizeof(kJfif); ++i) jbuf_put(&jb, kJfif[i]);

  jbuf_put_be16(&jb, 0xFFDBu); jbuf_put_be16(&jb, 67u); jbuf_put(&jb, 0u);
  for (int i = 0; i < 64; ++i) jbuf_put(&jb, qy[kJpegZigzag[i]]);
  jbuf_put_be16(&jb, 0xFFDBu); jbuf_put_be16(&jb, 67u); jbuf_put(&jb, 1u);
  for (int i = 0; i < 64; ++i) jbuf_put(&jb, qc[kJpegZigzag[i]]);

  jbuf_put_be16(&jb, 0xFFC0u); jbuf_put_be16(&jb, 17u); jbuf_put(&jb, 8u);
  jbuf_put_be16(&jb, (uint16_t)h); jbuf_put_be16(&jb, (uint16_t)w); jbuf_put(&jb, 3u);
  jbuf_put(&jb, 1u); jbuf_put(&jb, 0x11u); jbuf_put(&jb, 0u);
  jbuf_put(&jb, 2u); jbuf_put(&jb, 0x11u); jbuf_put(&jb, 1u);
  jbuf_put(&jb, 3u); jbuf_put(&jb, 0x11u); jbuf_put(&jb, 1u);

  jpeg_write_dht(&jb, 0x00u, kDcBits, kDcVals, sizeof(kDcVals));
  jpeg_write_dht(&jb, 0x10u, kAcBits, kAcVals, sizeof(kAcVals));

  jbuf_put_be16(&jb, 0xFFDAu); jbuf_put_be16(&jb, 12u); jbuf_put(&jb, 3u);
  jbuf_put(&jb, 1u); jbuf_put(&jb, 0x00u);
  jbuf_put(&jb, 2u); jbuf_put(&jb, 0x00u);
  jbuf_put(&jb, 3u); jbuf_put(&jb, 0x00u);
  jbuf_put(&jb, 0u); jbuf_put(&jb, 63u); jbuf_put(&jb, 0u);

  int prev_y = 0, prev_cb = 0, prev_cr = 0;
  float by[64], bcb[64], bcr[64];
  for (uint32_t my = 0u; my < h && !jb.oom; my += 8u) {
    for (uint32_t mx = 0u; mx < w && !jb.oom; mx += 8u) {
      for (uint32_t dy = 0u; dy < 8u; ++dy) {
        for (uint32_t dx = 0u; dx < 8u; ++dx) {
          sample_ycbcr_pixel(js, w, h, mx + dx, my + dy, &by[dy * 8u + dx],
                             &bcb[dy * 8u + dx], &bcr[dy * 8u + dx]);
        }
      }
      encode_block(&jb, by, qy, &prev_y, dc_codes, dc_lens, ac_codes, ac_lens);
      encode_block(&jb, bcb, qc, &prev_cb, dc_codes, dc_lens, ac_codes, ac_lens);
      encode_block(&jb, bcr, qc, &prev_cr, dc_codes, dc_lens, ac_codes, ac_lens);
    }
  }
  jbuf_flush_bits(&jb);
  jbuf_put_be16(&jb, 0xFFD9u);
  if (jb.oom) {
    free(jb.data);
    return false;
  }
  *out_bytes = jb.data;
  *out_len = jb.len;
  return true;
}

bool nv_cam_linux_encode_baseline_jpeg(
    const uint8_t* src, size_t src_len, uint32_t w, uint32_t h, uint32_t stride,
    uint8_t pixel_format, bool is_yuyv, uint8_t quality,
    uint8_t** out_bytes, size_t* out_len) {
  const NvMappedPlane p0 = {src, src_len, stride, 0u, 0u};
  const JpegSrc js = {&p0, 1u, pixel_format, is_yuyv};
  return encode_baseline_jpeg_src(&js, w, h, quality, out_bytes, out_len);
}

bool nv_cam_linux_encode_baseline_jpeg_planes(
    const NvMappedPlane* planes, uint32_t plane_count, uint32_t w, uint32_t h,
    uint8_t pixel_format, uint8_t quality, uint8_t** out_bytes, size_t* out_len) {
  const JpegSrc js = {planes, plane_count, pixel_format, false};
  return encode_baseline_jpeg_src(&js, w, h, quality, out_bytes, out_len);
}
