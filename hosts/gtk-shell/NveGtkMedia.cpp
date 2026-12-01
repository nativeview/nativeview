#include "NveGtkInternal.hpp"

#include <nve/host/image_cache_abi.h>

#include <algorithm>
#include <chrono>
#include <cctype>
#include <cmath>
#include <string>
#include <utility>

namespace nve::gtk {

using namespace nve::canvas;

namespace {

bool starts_with_ci(std::string_view s, std::string_view prefix) noexcept {
  if (s.size() < prefix.size()) return false;
  for (size_t i = 0; i < prefix.size(); ++i) {
    if (std::tolower(static_cast<unsigned char>(s[i])) != prefix[i]) return false;
  }
  return true;
}

GdkTexture* decode_bytes(std::span<const uint8_t> data) {
  GError* err = nullptr;
  GBytes* bytes = g_bytes_new(data.data(), data.size());
  GdkTexture* tex = gdk_texture_new_from_bytes(bytes, &err);
  g_bytes_unref(bytes);
  g_clear_error(&err);
  return tex;
}

GdkTexture* decode_url(std::string_view uri) {
  if (uri.empty()) {
    return nullptr;
  }

  GError* err = nullptr;
  GdkTexture* tex = nullptr;

  if (starts_with_ci(uri, "data:image/")) {
    const size_t marker = uri.find(";base64,");
    if (marker == std::string_view::npos) {
      return nullptr;
    }
    const std::string b64(uri.substr(marker + 8u));
    if (b64.empty()) {
      return nullptr;
    }
    gsize decoded_len = 0;
    guchar* decoded = g_base64_decode(b64.c_str(), &decoded_len);
    if (decoded == nullptr || decoded_len == 0) {
      g_free(decoded);
      return nullptr;
    }
    GBytes* bytes = g_bytes_new_take(decoded, decoded_len);
    tex = gdk_texture_new_from_bytes(bytes, &err);
    g_bytes_unref(bytes);
  } else if (const auto local = host::local_image_path(uri)) {  // never a remote / UNC file
    gchar* filename = nullptr;
    if (starts_with_ci(uri, "file:")) {  // percent-decoded by GLib
      const std::string uri_str(uri);
      filename = g_filename_from_uri(uri_str.c_str(), nullptr, &err);
      g_clear_error(&err);
    }
    const std::string path = filename != nullptr ? std::string(filename) : std::string(*local);
    g_free(filename);
    // GLib decoded the URL: the decoded path must still be local (never `//host/...`).
    if (host::local_decoded_path(path)) tex = gdk_texture_new_from_filename(path.c_str(), &err);
  }

  if (err != nullptr) {
    g_clear_error(&err);
  }
  return tex;
}

} // namespace

// -----------------------------------------------------------------------------
// Flat `nve.res.draw_list` Cairo renderer
// -----------------------------------------------------------------------------

DrawListDecodeResult render_draw_list_to_cairo(
    cairo_t* cr,
    double width,
    double height,
    std::span<const uint8_t> bytes) noexcept {
  if (cr == nullptr || bytes.empty()) {
    return DrawListDecodeResult{DrawListError::Ok, 0u, 0u};
  }
  const DrawListDecodeResult check = validate_draw_list(bytes);
  if (!check.ok()) {
    return check;
  }

  const double bw = std::max(0.0, std::isfinite(width) ? width : 0.0);
  const double bh = std::max(0.0, std::isfinite(height) ? height : 0.0);
  if (bw <= 0.0 || bh <= 0.0) {
    return DrawListDecodeResult{DrawListError::Ok, 0u, bytes.size()};
  }

  cairo_save(cr);
  cairo_set_antialias(cr, CAIRO_ANTIALIAS_DEFAULT);
  cairo_rectangle(cr, 0.0, 0.0, bw, bh);
  cairo_clip(cr);

  struct CairoDrawVisitor {
    cairo_t* ctx;
    double w;
    double h;

    static void set_color(cairo_t* c, DrawColorRgba col) noexcept {
      cairo_set_source_rgba(
          c,
          static_cast<double>(col.r) / 255.0,
          static_cast<double>(col.g) / 255.0,
          static_cast<double>(col.b) / 255.0,
          static_cast<double>(col.a) / 255.0);
    }

    void on_clear(const DrawClearOp& op) noexcept {
      cairo_save(ctx);
      cairo_set_operator(ctx, CAIRO_OPERATOR_SOURCE);
      set_color(ctx, op.color);
      cairo_rectangle(ctx, 0.0, 0.0, w, h);
      cairo_fill(ctx);
      cairo_restore(ctx);
    }

    void on_fill_rect(const DrawFillRectOp& op) noexcept {
      if (op.w <= 0.0f || op.h <= 0.0f || op.color.a == 0u) {
        return;
      }
      set_color(ctx, op.color);
      cairo_rectangle(
          ctx,
          static_cast<double>(op.x),
          static_cast<double>(op.y),
          static_cast<double>(op.w),
          static_cast<double>(op.h));
      cairo_fill(ctx);
    }

    void on_fill_rounded_rect(const DrawFillRoundedRectOp& op) noexcept {
      if (op.w <= 0.0f || op.h <= 0.0f || op.color.a == 0u) {
        return;
      }
      const double rx = static_cast<double>(op.x);
      const double ry = static_cast<double>(op.y);
      const double rw = static_cast<double>(op.w);
      const double rh = static_cast<double>(op.h);
      const double r = std::clamp(static_cast<double>(op.radius), 0.0, std::min(rw, rh) * 0.5);
      set_color(ctx, op.color);
      if (r <= 0.0) {
        cairo_rectangle(ctx, rx, ry, rw, rh);
        cairo_fill(ctx);
        return;
      }
      constexpr double kHalfPi = 1.57079632679489661923;
      constexpr double kPi = 3.14159265358979323846;
      cairo_new_sub_path(ctx);
      cairo_arc(ctx, rx + rw - r, ry + r, r, -kHalfPi, 0.0);
      cairo_arc(ctx, rx + rw - r, ry + rh - r, r, 0.0, kHalfPi);
      cairo_arc(ctx, rx + r, ry + rh - r, r, kHalfPi, kPi);
      cairo_arc(ctx, rx + r, ry + r, r, kPi, kPi + kHalfPi);
      cairo_close_path(ctx);
      cairo_fill(ctx);
    }

    void on_fill_circle(const DrawFillCircleOp& op) noexcept {
      if (op.radius <= 0.0f || op.color.a == 0u) {
        return;
      }
      constexpr double kTwoPi = 6.28318530717958647692;
      set_color(ctx, op.color);
      cairo_new_sub_path(ctx);
      cairo_arc(
          ctx,
          static_cast<double>(op.cx),
          static_cast<double>(op.cy),
          static_cast<double>(op.radius),
          0.0,
          kTwoPi);
      cairo_close_path(ctx);
      cairo_fill(ctx);
    }

    void on_stroke_line(const DrawStrokeLineOp& op) noexcept {
      if (op.width <= 0.0f || op.color.a == 0u) {
        return;
      }
      set_color(ctx, op.color);
      cairo_set_line_width(ctx, static_cast<double>(op.width));
      cairo_set_line_cap(ctx, CAIRO_LINE_CAP_ROUND);
      cairo_set_line_join(ctx, CAIRO_LINE_JOIN_ROUND);
      cairo_new_path(ctx);
      cairo_move_to(ctx, static_cast<double>(op.x0), static_cast<double>(op.y0));
      cairo_line_to(ctx, static_cast<double>(op.x1), static_cast<double>(op.y1));
      cairo_stroke(ctx);
    }

    void on_stroke_polyline(const DrawStrokePolylineOp& op) noexcept {
      if (op.points.size() < 2u || op.width <= 0.0f || op.color.a == 0u) {
        return;
      }
      set_color(ctx, op.color);
      cairo_set_line_width(ctx, static_cast<double>(op.width));
      cairo_set_line_cap(ctx, CAIRO_LINE_CAP_ROUND);
      cairo_set_line_join(ctx, CAIRO_LINE_JOIN_ROUND);
      cairo_new_path(ctx);
      const DrawPoint p0 = op.points[0u];
      cairo_move_to(ctx, static_cast<double>(p0.x), static_cast<double>(p0.y));
      for (size_t i = 1u; i < op.points.size(); ++i) {
        const DrawPoint pt = op.points[i];
        cairo_line_to(ctx, static_cast<double>(pt.x), static_cast<double>(pt.y));
      }
      cairo_stroke(ctx);
    }

    void on_clip_rect(const DrawClipRectOp& op) noexcept {
      cairo_save(ctx);
      const double cw = (op.w > 0.0f) ? static_cast<double>(op.w) : 0.0;
      const double ch = (op.h > 0.0f) ? static_cast<double>(op.h) : 0.0;
      cairo_rectangle(ctx, static_cast<double>(op.x), static_cast<double>(op.y), cw, ch);
      cairo_clip(ctx);
    }

    void on_restore_clip(const DrawRestoreClipOp&) noexcept {
      cairo_restore(ctx);
    }
  };

  CairoDrawVisitor visitor{cr, bw, bh};
  (void)stream_validated_draw_list(bytes, visitor);
  cairo_restore(cr);
  return check;
}

// -----------------------------------------------------------------------------
// GtkTextureLruCache (backed by `nve_image_cache_*` C ABI)
// -----------------------------------------------------------------------------

void GtkTextureLruCache::evict_texture(uintptr_t handle, void* ctx) noexcept {
  if (handle != 0u) {
    g_object_unref(reinterpret_cast<GdkTexture*>(handle));
  }
  if (auto* self = static_cast<GtkTextureLruCache*>(ctx); self != nullptr && self->size_ > 0u) {
    --self->size_;
  }
}

GtkTextureLruCache::GtkTextureLruCache(size_t max_entries)
    : max_entries_(std::max<size_t>(1u, max_entries)) {
  cache_ = nve_image_cache_create(
      static_cast<uint32_t>(max_entries_),
      SIZE_MAX,
      &GtkTextureLruCache::evict_texture,
      this);
}

GtkTextureLruCache::~GtkTextureLruCache() {
  if (cache_ != nullptr) {
    nve_image_cache_destroy(static_cast<NveImageCache*>(cache_));
    cache_ = nullptr;
  }
}

GdkTexture* GtkTextureLruCache::get(const host::ImageSource& src) {
  if ((src.url.empty() && src.encoded.empty()) || cache_ == nullptr) {
    return nullptr;
  }
  const std::string key = host::image_cache_key(src);
  const auto* key_ptr = reinterpret_cast<const uint8_t*>(key.data());
  const uint64_t now_ms = static_cast<uint64_t>(
      std::chrono::duration_cast<std::chrono::milliseconds>(
          std::chrono::steady_clock::now().time_since_epoch())
          .count());
  auto* c = static_cast<NveImageCache*>(cache_);

  NveImageLookupResult res{};
  const uint8_t status = nve_image_cache_lookup(c, key_ptr, key.size(), 0.0f, 0.0f, now_ms, &res);
  if (status == NVE_IMAGE_LOOKUP_HIT && res.user_handle != 0u) {
    ++hits_;
    return reinterpret_cast<GdkTexture*>(res.user_handle);
  }

  ++misses_;
  GdkTexture* decoded = src.is_url() ? decode_url(src.url) : decode_bytes(src.encoded);
  if (decoded == nullptr) {
    if (status == NVE_IMAGE_LOOKUP_MISS) {
      nve_image_cache_cancel(c, key_ptr, key.size(), res.bucket, res.generation);
    }
    return nullptr;
  }

  const uint32_t w = static_cast<uint32_t>(std::max(0, gdk_texture_get_width(decoded)));
  const uint32_t h = static_cast<uint32_t>(std::max(0, gdk_texture_get_height(decoded)));
  const size_t bytes = std::max<size_t>(1u, static_cast<size_t>(w) * static_cast<size_t>(h) * 4u);
  const uint8_t inserted = nve_image_cache_deliver(
      c,
      key_ptr,
      key.size(),
      res.bucket,
      res.generation,
      w,
      h,
      bytes,
      reinterpret_cast<uintptr_t>(decoded),
      now_ms);
  if (inserted != 0u) {
    ++size_;
    return decoded;
  }
  g_object_unref(decoded);
  return nullptr;
}

void GtkTextureLruCache::clear() {
  if (cache_ != nullptr) {
    nve_image_cache_trim(static_cast<NveImageCache*>(cache_), 3u);
  }
  size_ = 0u;
}

}  // namespace nve::gtk
