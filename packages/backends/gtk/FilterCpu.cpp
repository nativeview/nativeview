// CPU filter stage processor for GTK4 (`backdrop-filter` with clamped edges, morphology,
// directional blur, and drop-shadow `spread`): renders a `GskRenderNode` onto a Cairo ARGB32
// surface, runs the exact stage chain in premultiplied sRGB, and uploads a `GdkMemoryTexture`.
#include <nv/gtk/internal.hpp>

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <cstring>
#include <vector>

namespace nv::gtk::gtk_internal {

namespace {

inline int c_a(uint32_t p) noexcept { return static_cast<int>((p >> 24u) & 0xFFu); }
inline int c_r(uint32_t p) noexcept { return static_cast<int>((p >> 16u) & 0xFFu); }
inline int c_g(uint32_t p) noexcept { return static_cast<int>((p >> 8u) & 0xFFu); }
inline int c_b(uint32_t p) noexcept { return static_cast<int>(p & 0xFFu); }
inline uint32_t pack_argb(int r, int g, int b, int a) noexcept {
  return (static_cast<uint32_t>(std::clamp(a, 0, 255)) << 24u) |
         (static_cast<uint32_t>(std::clamp(r, 0, 255)) << 16u) |
         (static_cast<uint32_t>(std::clamp(g, 0, 255)) << 8u) |
         static_cast<uint32_t>(std::clamp(b, 0, 255));
}

struct ImgBuf {
  int w = 0;
  int h = 0;
  std::vector<uint32_t> px;

  uint32_t& at(int x, int y) noexcept { return px[static_cast<size_t>(y) * static_cast<size_t>(w) + static_cast<size_t>(x)]; }
  uint32_t at(int x, int y) const noexcept { return px[static_cast<size_t>(y) * static_cast<size_t>(w) + static_cast<size_t>(x)]; }
};

void box_blur(ImgBuf& img, float sigma, bool clamp_edges) {
  if (!(sigma > 0.0f) || img.w <= 0 || img.h <= 0) return;
  const int r = std::max(1, static_cast<int>(std::lround(std::sqrt(12.0 * sigma * sigma / 3.0 + 1.0) / 2.0)));
  std::vector<uint32_t> line(static_cast<size_t>(std::max(img.w, img.h)));
  const auto pass = [&](bool horiz) {
    const int n = horiz ? img.w : img.h;
    const int lines = horiz ? img.h : img.w;
    const int span = 2 * r + 1;
    for (int l = 0; l < lines; ++l) {
      for (int i = 0; i < n; ++i) line[static_cast<size_t>(i)] = horiz ? img.at(i, l) : img.at(l, i);
      int64_t acc[4] = {0, 0, 0, 0};
      const auto sample = [&](int i) -> uint32_t {
        if (i < 0 || i >= n) return clamp_edges ? line[static_cast<size_t>(std::clamp(i, 0, n - 1))] : 0u;
        return line[static_cast<size_t>(i)];
      };
      const auto add = [&](int i, int sign) {
        const uint32_t c = sample(i);
        acc[0] += sign * c_a(c);
        acc[1] += sign * c_r(c);
        acc[2] += sign * c_g(c);
        acc[3] += sign * c_b(c);
      };
      for (int i = -r; i < r; ++i) add(i, 1);
      for (int i = 0; i < n; ++i) {
        add(i + r, 1);
        const uint32_t out = pack_argb(
            static_cast<int>(acc[1] / span), static_cast<int>(acc[2] / span),
            static_cast<int>(acc[3] / span), static_cast<int>(acc[0] / span));
        if (horiz) img.at(i, l) = out; else img.at(l, i) = out;
        add(i - r, -1);
      }
    }
  };
  for (int k = 0; k < 3; ++k) { pass(true); pass(false); }
}

void color_matrix(ImgBuf& img, const host::FilterStage& s) {
  const auto& m = s.f;
  for (uint32_t& p : img.px) {
    const float a = static_cast<float>(c_a(p)) / 255.0f;
    const float c[4] = {
        a > 0.0f ? static_cast<float>(c_r(p)) / 255.0f / a : 0.0f,
        a > 0.0f ? static_cast<float>(c_g(p)) / 255.0f / a : 0.0f,
        a > 0.0f ? static_cast<float>(c_b(p)) / 255.0f / a : 0.0f,
        a,
    };
    float o[4];
    for (int i = 0; i < 4; ++i) {
      o[i] = std::clamp(m[i * 5] * c[0] + m[i * 5 + 1] * c[1] + m[i * 5 + 2] * c[2] +
                        m[i * 5 + 3] * c[3] + m[i * 5 + 4], 0.0f, 1.0f);
    }
    p = pack_argb(
        static_cast<int>(std::lround(o[0] * o[3] * 255.0f)),
        static_cast<int>(std::lround(o[1] * o[3] * 255.0f)),
        static_cast<int>(std::lround(o[2] * o[3] * 255.0f)),
        static_cast<int>(std::lround(o[3] * 255.0f)));
  }
}

void morphology(ImgBuf& img, bool erode, int rx, int ry, bool clamp_edges) {
  const auto pick = [erode](int a, int b) { return erode ? std::min(a, b) : std::max(a, b); };
  const auto pass = [&](bool horiz, int r) {
    if (r <= 0) return;
    const ImgBuf src = img;
    for (int y = 0; y < img.h; ++y) {
      for (int x = 0; x < img.w; ++x) {
        int c[4] = {erode ? 255 : 0, erode ? 255 : 0, erode ? 255 : 0, erode ? 255 : 0};
        for (int k = -r; k <= r; ++k) {
          const int sx = horiz ? x + k : x;
          const int sy = horiz ? y : y + k;
          uint32_t p = 0u;
          if (sx >= 0 && sy >= 0 && sx < img.w && sy < img.h) p = src.at(sx, sy);
          else if (clamp_edges) p = src.at(std::clamp(sx, 0, img.w - 1), std::clamp(sy, 0, img.h - 1));
          c[0] = pick(c[0], c_r(p)); c[1] = pick(c[1], c_g(p));
          c[2] = pick(c[2], c_b(p)); c[3] = pick(c[3], c_a(p));
        }
        img.at(x, y) = pack_argb(std::min(c[0], c[3]), std::min(c[1], c[3]), std::min(c[2], c[3]), c[3]);
      }
    }
  };
  pass(true, rx);
  pass(false, ry);
}

void directional_blur(ImgBuf& img, float sigma, float angle_deg, bool clamp_edges) {
  if (!(sigma > 0.0f) || img.w <= 0 || img.h <= 0) return;
  const int r = std::max(1, static_cast<int>(std::ceil(3.0f * sigma)));
  const float rad = angle_deg * 3.14159265358979323846f / 180.0f;
  const float dx = std::cos(rad), dy = std::sin(rad);
  std::vector<float> wts(static_cast<size_t>(2 * r + 1));
  float sum = 0.0f;
  for (int t = -r; t <= r; ++t) {
    sum += wts[static_cast<size_t>(t + r)] = std::exp(-static_cast<float>(t * t) / (2.0f * sigma * sigma));
  }
  const ImgBuf src = img;
  for (int y = 0; y < img.h; ++y) {
    for (int x = 0; x < img.w; ++x) {
      float c[4] = {0.0f, 0.0f, 0.0f, 0.0f};
      for (int t = -r; t <= r; ++t) {
        const int sx = x + static_cast<int>(std::lround(t * dx));
        const int sy = y + static_cast<int>(std::lround(t * dy));
        uint32_t p = 0u;
        if (sx >= 0 && sy >= 0 && sx < img.w && sy < img.h) p = src.at(sx, sy);
        else if (clamp_edges) p = src.at(std::clamp(sx, 0, img.w - 1), std::clamp(sy, 0, img.h - 1));
        else continue;
        const float k = wts[static_cast<size_t>(t + r)];
        c[0] += k * c_r(p); c[1] += k * c_g(p); c[2] += k * c_b(p); c[3] += k * c_a(p);
      }
      img.at(x, y) = pack_argb(
          static_cast<int>(std::lround(c[0] / sum)), static_cast<int>(std::lround(c[1] / sum)),
          static_cast<int>(std::lround(c[2] / sum)), static_cast<int>(std::lround(c[3] / sum)));
    }
  }
}

void drop_shadow(ImgBuf& img, const host::FilterStage& s, float scale) {
  ImgBuf sil = img;
  const int spread = static_cast<int>(std::lround(std::fabs(s.f[3]) * scale));
  if (spread > 0) morphology(sil, s.f[3] < 0.0f, spread, spread, false);
  const int dx = static_cast<int>(std::lround(s.f[0] * scale));
  const int dy = static_cast<int>(std::lround(s.f[1] * scale));
  const int sr = static_cast<int>(s.color & 0xFFu);
  const int sg = static_cast<int>((s.color >> 8u) & 0xFFu);
  const int sb = static_cast<int>((s.color >> 16u) & 0xFFu);
  const int sa = static_cast<int>((s.color >> 24u) & 0xFFu);
  ImgBuf sh{img.w, img.h, std::vector<uint32_t>(img.px.size(), 0u)};
  for (int y = 0; y < img.h; ++y) {
    const int sy = y - dy;
    if (sy < 0 || sy >= img.h) continue;
    for (int x = 0; x < img.w; ++x) {
      const int sx = x - dx;
      if (sx < 0 || sx >= img.w) continue;
      const int a = (c_a(sil.at(sx, sy)) * sa + 127) / 255;
      if (a == 0) continue;
      sh.at(x, y) = pack_argb((sr * a + 127) / 255, (sg * a + 127) / 255, (sb * a + 127) / 255, a);
    }
  }
  box_blur(sh, s.f[2] * scale, false);
  // Composite original `img` (premultiplied) OVER `sh`.
  for (size_t i = 0u; i < img.px.size(); ++i) {
    const uint32_t fg = img.px[i];
    const uint32_t bg = sh.px[i];
    const int inv = 255 - c_a(fg);
    img.px[i] = pack_argb(
        c_r(fg) + (c_r(bg) * inv + 127) / 255,
        c_g(fg) + (c_g(bg) * inv + 127) / 255,
        c_b(fg) + (c_b(bg) * inv + 127) / 255,
        c_a(fg) + (c_a(bg) * inv + 127) / 255);
  }
}

void apply_stages(ImgBuf& img, const host::FilterStages& stages, float scale, bool clamp_edges) {
  for (const host::FilterStage& s : stages) {
    if (s.kind == NV_FILTER_STAGE_BLUR) box_blur(img, s.f[0] * scale, clamp_edges);
    else if (s.kind == NV_FILTER_STAGE_MATRIX) color_matrix(img, s);
    else if (s.kind == NV_FILTER_STAGE_MORPHOLOGY) {
      morphology(img, s.f[0] != 0.0f, static_cast<int>(std::lround(s.f[1] * scale)),
                 static_cast<int>(std::lround(s.f[2] * scale)), clamp_edges);
    } else if (s.kind == NV_FILTER_STAGE_DIRECTIONAL_BLUR) directional_blur(img, s.f[0] * scale, s.f[1], clamp_edges);
    else if (s.kind == NV_FILTER_STAGE_DROP_SHADOW) drop_shadow(img, s, scale);
  }
}

}  // namespace

bool filter_stages_need_cpu(const host::FilterStages& stages) noexcept {
  for (const host::FilterStage& s : stages) {
    if (s.kind == NV_FILTER_STAGE_MORPHOLOGY || s.kind == NV_FILTER_STAGE_DIRECTIONAL_BLUR) return true;
    if (s.kind == NV_FILTER_STAGE_DROP_SHADOW && std::fabs(s.f[3]) > 1e-3f) return true;
  }
  return false;
}

void append_filtered_render_node_cpu(GtkSnapshot* snapshot, GskRenderNode* node,
                                     const graphene_rect_t& bounds, const host::FilterStages& stages,
                                     bool clamp_edges, double scale_factor) {
  if (snapshot == nullptr || node == nullptr || stages.empty()) return;
  auto fallback = [&]() {
    if (!clamp_edges) gtk_snapshot_append_node(snapshot, node);
  };
  if (!(bounds.size.width > 0.0f) || !(bounds.size.height > 0.0f)) { fallback(); return; }
  const double pad = std::ceil(static_cast<double>(host::filter_paint_outset(stages)));
  const double log_w = std::ceil(static_cast<double>(bounds.size.width)) + 2.0 * pad;
  const double log_h = std::ceil(static_cast<double>(bounds.size.height)) + 2.0 * pad;
  const double want_scale = std::clamp(std::isfinite(scale_factor) ? scale_factor : 1.0, 1.0, 4.0);
  const double eff_scale = std::min(want_scale, std::min(4096.0 / log_w, 4096.0 / log_h));
  if (!(eff_scale >= 0.25)) { fallback(); return; }
  const int w = std::clamp(static_cast<int>(std::ceil(log_w * eff_scale)), 1, 4096);
  const int h = std::clamp(static_cast<int>(std::ceil(log_h * eff_scale)), 1, 4096);

  cairo_surface_t* surf = cairo_image_surface_create(CAIRO_FORMAT_ARGB32, w, h);
  if (cairo_surface_status(surf) != CAIRO_STATUS_SUCCESS) { cairo_surface_destroy(surf); fallback(); return; }
  {
    cairo_t* cr = cairo_create(surf);
    cairo_scale(cr, eff_scale, eff_scale);
    cairo_translate(cr, pad - bounds.origin.x, pad - bounds.origin.y);
    gsk_render_node_draw(node, cr);
    cairo_destroy(cr);
  }
  cairo_surface_flush(surf);

  ImgBuf buf{w, h, std::vector<uint32_t>(static_cast<size_t>(w) * static_cast<size_t>(h), 0u)};
  const unsigned char* src_data = cairo_image_surface_get_data(surf);
  const int stride = cairo_image_surface_get_stride(surf);
  for (int y = 0; y < h; ++y) {
    std::memcpy(buf.px.data() + static_cast<size_t>(y) * static_cast<size_t>(w),
                src_data + y * stride, static_cast<size_t>(w) * 4u);
  }
  cairo_surface_destroy(surf);

  apply_stages(buf, stages, static_cast<float>(eff_scale), clamp_edges);

  const gsize byte_len = buf.px.size() * 4u;
  auto* raw = static_cast<uint8_t*>(g_try_malloc(byte_len));
  if (raw == nullptr) { fallback(); return; }
  std::memcpy(raw, buf.px.data(), byte_len);
  GBytes* bytes = g_bytes_new_take(raw, byte_len);
#if G_BYTE_ORDER == G_LITTLE_ENDIAN
  constexpr GdkMemoryFormat kFmt = GDK_MEMORY_B8G8R8A8_PREMULTIPLIED;
#else
  constexpr GdkMemoryFormat kFmt = GDK_MEMORY_A8R8G8B8_PREMULTIPLIED;
#endif
  GdkTexture* tex = gdk_memory_texture_new(w, h, kFmt, bytes, static_cast<gsize>(w) * 4u);
  g_bytes_unref(bytes);
  if (tex == nullptr) { fallback(); return; }
  const graphene_rect_t dst = GRAPHENE_RECT_INIT(
      bounds.origin.x - static_cast<float>(pad), bounds.origin.y - static_cast<float>(pad),
      static_cast<float>(log_w), static_cast<float>(log_h));
  gtk_snapshot_append_texture(snapshot, tex, &dst);
  g_object_unref(tex);
}

}  // namespace nv::gtk::gtk_internal
