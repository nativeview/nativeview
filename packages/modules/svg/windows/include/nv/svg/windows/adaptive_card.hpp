// `nv.svg` Windows / Adaptive Cards 1.5 leaf: decodes `nv.svg` + `nv.res.svg_picture`
// (reusing `nv::svg::SvgTable`, `PictureVisitor`, and the generated flat-op validator), streams
// explicit-dimension base64 `<svg>` data-URIs directly without an intermediate XML string
// (avoiding WinUI 3 scaling bugs), provides an `#ifdef _WIN32` Direct2D / WIC `<4 KiB` PNG
// fallback, and streams AC 1.5 `Image` JSON fragments into any `JsonSink`.
#pragma once

#include <algorithm>
#include <array>
#include <charconv>
#include <cmath>
#include <concepts>
#include <cstddef>
#include <cstdint>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <vector>

#include <nv/svg/svg.hpp>
#include <nv/svg/windows/detail/wic_png.hpp>

namespace nv::svg::windows {

/// Hard cross-platform widget cap on flat `nv.res.svg_picture` payloads (`docs/design/archive/widgets.md` §3.1).
inline constexpr size_t MAX_SVG_OP_BYTES = 2048u;
/// Maximum allowed length of an inline SVG data-URI (`docs/design/archive/widgets.md` §3.3).
inline constexpr size_t MAX_SVG_DATA_URI_BYTES = 8192u;
/// Maximum allowed length of a Direct2D/WIC PNG fallback data-URI (`docs/design/archive/widgets.md` §3.2 #3).
inline constexpr size_t MAX_PNG_DATA_URI_BYTES = 4096u;

/// Zero-dependency streaming JSON sink concept satisfied by `NvWidgetsWindows`'s `JsonWriter`.
template <class S>
concept JsonSink = requires(S& s, std::string_view sv, int64_t i, double d, bool b) {
  s.begin_object();
  s.end_object();
  s.begin_array();
  s.end_array();
  s.key(sv);
  s.str(sv);
  s.integer(i);
  s.number(d);
  s.boolean(b);
};

/// Options controlling `<svg>` data-URI and PNG fallback generation.
struct SvgEmitOptions {
  /// Explicit SVG `width` attribute in px (`<= 0` falls back to `viewBox` width).
  float width_px = 0.0f;
  /// Explicit SVG `height` attribute in px (`<= 0` falls back to `viewBox` height).
  float height_px = 0.0f;
  /// Optional packed RGBA8888 node tint applied exclusively to `currentColor` paints.
  std::optional<uint32_t> tint;
  /// When `true`, flips the picture horizontally inside its `viewBox` (RTL `mirror_directional`).
  bool mirror_horizontal = false;
  /// Hard output budget for the emitted `data:image/svg+xml;base64,...` URI.
  size_t max_data_uri_bytes = MAX_SVG_DATA_URI_BYTES;
};

/// Options controlling AC 1.5 `Image` element emission.
struct AdaptiveCardImageOptions {
  SvgEmitOptions svg{};
  std::string_view alt_text{};
  std::string_view horizontal_alignment{};
  /// When `true`, directional icons (`SvgData::mirror_directional`) are flipped horizontally.
  bool is_rtl = false;
  /// When `true` on Windows (`_WIN32`), tries Direct2D/WIC `<4 KiB` PNG rasterization first.
  bool prefer_png_fallback = false;
  size_t max_png_data_uri_bytes = MAX_PNG_DATA_URI_BYTES;
};

namespace detail {

inline constexpr float kMaxCoordAbs = 1000000.0f;

struct StringXmlSink {
  std::string& dst;
  void append(std::string_view sv) { dst.append(sv); }
  void push_back(char ch) { dst.push_back(ch); }
  [[nodiscard]] bool aborted() const noexcept { return false; }
};

/// Streaming RFC 4648 base64 accumulator writing directly into `dst` and aborting early whenever
/// the emitted data-URI would exceed `max_bytes`.
class BoundedBase64Sink {
 public:
  BoundedBase64Sink(std::string& dst, std::string_view prefix, size_t max_bytes)
      : dst_(dst), max_bytes_(max_bytes) {
    dst_.clear();
    if (prefix.size() > max_bytes_) {
      aborted_ = true;
      return;
    }
    dst_.append(prefix);
  }

  [[nodiscard]] bool aborted() const noexcept { return aborted_; }

  void push_back(char ch) {
    if (aborted_) return;
    pending_[count_++] = static_cast<uint8_t>(ch);
    if (count_ == 3u) flush_triplet();
  }

  void append(std::string_view sv) {
    if (aborted_) return;
    for (const char ch : sv) {
      pending_[count_++] = static_cast<uint8_t>(ch);
      if (count_ == 3u) {
        flush_triplet();
        if (aborted_) return;
      }
    }
  }

  void append_bytes(std::span<const uint8_t> data) {
    if (aborted_) return;
    for (const uint8_t byte : data) {
      pending_[count_++] = byte;
      if (count_ == 3u) {
        flush_triplet();
        if (aborted_) return;
      }
    }
  }

  [[nodiscard]] bool finish() {
    if (aborted_) {
      dst_.clear();
      return false;
    }
    if (count_ != 0u) {
      if (dst_.size() + 4u > max_bytes_) {
        aborted_ = true;
        dst_.clear();
        return false;
      }
      static constexpr char kAlphabet[] =
          "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
      const uint32_t b0 = pending_[0];
      const uint32_t b1 = count_ == 2u ? pending_[1] : 0u;
      const uint32_t tri = (b0 << 16u) | (b1 << 8u);
      dst_.push_back(kAlphabet[(tri >> 18u) & 0x3Fu]);
      dst_.push_back(kAlphabet[(tri >> 12u) & 0x3Fu]);
      dst_.push_back(count_ == 2u ? kAlphabet[(tri >> 6u) & 0x3Fu] : '=');
      dst_.push_back('=');
      count_ = 0u;
    }
    return true;
  }

 private:
  void flush_triplet() {
    if (dst_.size() + 4u > max_bytes_) {
      aborted_ = true;
      dst_.clear();
      return;
    }
    static constexpr char kAlphabet[] =
        "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    const uint32_t tri = (static_cast<uint32_t>(pending_[0]) << 16u) |
                         (static_cast<uint32_t>(pending_[1]) << 8u) |
                         static_cast<uint32_t>(pending_[2]);
    dst_.push_back(kAlphabet[(tri >> 18u) & 0x3Fu]);
    dst_.push_back(kAlphabet[(tri >> 12u) & 0x3Fu]);
    dst_.push_back(kAlphabet[(tri >> 6u) & 0x3Fu]);
    dst_.push_back(kAlphabet[tri & 0x3Fu]);
    count_ = 0u;
  }

  std::string& dst_;
  size_t max_bytes_ = 0u;
  uint8_t pending_[3]{};
  uint8_t count_ = 0u;
  bool aborted_ = false;
};

/// Locale-independent finite float formatter (never calls `<locale>` or `snprintf`).
template <class TextOut>
inline void append_svg_float(TextOut& out, float raw) {
  float v = std::isfinite(raw) ? raw : 0.0f;
  if (v > kMaxCoordAbs) v = kMaxCoordAbs;
  if (v < -kMaxCoordAbs) v = -kMaxCoordAbs;
  if (v == 0.0f) v = 0.0f;  // normalize -0.0f to +0.0f
  char buf[32]{};
  const auto res = std::to_chars(buf, buf + sizeof(buf), v, std::chars_format::general, 6);
  if (res.ec == std::errc{}) {
    out.append(std::string_view(buf, static_cast<size_t>(res.ptr - buf)));
  } else {
    out.push_back('0');
  }
}

/// Locale-independent finite `double` formatter without the `1e6` coordinate clamp (used for
/// exact `2 * view_box_x + view_box_width` horizontal mirror translations).
template <class TextOut>
inline void append_svg_double(TextOut& out, double raw) {
  double v = std::isfinite(raw) ? raw : 0.0;
  if (v == 0.0) v = 0.0;
  char buf[40]{};
  const auto res = std::to_chars(buf, buf + sizeof(buf), v, std::chars_format::general, 9);
  if (res.ec == std::errc{}) {
    out.append(std::string_view(buf, static_cast<size_t>(res.ptr - buf)));
  } else {
    out.push_back('0');
  }
}

/// Locale-independent integer pixel attribute formatter (`"24px"`).
/// Clamps finite positive floats into `[1.0f, 4096.0f]` BEFORE `std::lround` (LLP64 safe).
inline std::string format_px_dim(float dim) {
  const float safe = (std::isfinite(dim) && dim > 0.0f) ? std::clamp(dim, 1.0f, 4096.0f) : 1.0f;
  const int64_t clamped = static_cast<int64_t>(std::lround(safe));
  char buf[24]{};
  const auto res = std::to_chars(buf, buf + sizeof(buf), clamped);
  std::string out(buf, static_cast<size_t>(res.ptr - buf));
  out.append("px");
  return out;
}

/// Formats `SvgColor` as `#rrggbb` (opaque) or `rgba(r,g,b,a)` (translucent) without locale drift.
template <class TextOut>
inline void append_svg_color(TextOut& out, SvgColor c) {
  static constexpr char kHex[] = "0123456789abcdef";
  if (c.a == 255u) {
    const char hex[7] = {'#',
                         kHex[(c.r >> 4u) & 0xFu], kHex[c.r & 0xFu],
                         kHex[(c.g >> 4u) & 0xFu], kHex[c.g & 0xFu],
                         kHex[(c.b >> 4u) & 0xFu], kHex[c.b & 0xFu]};
    out.append(std::string_view(hex, 7u));
    return;
  }
  char buf[16]{};
  out.append("rgba(");
  auto push_u8 = [&](uint8_t val) {
    const auto r = std::to_chars(buf, buf + sizeof(buf), static_cast<unsigned>(val));
    out.append(std::string_view(buf, static_cast<size_t>(r.ptr - buf)));
  };
  push_u8(c.r);
  out.push_back(',');
  push_u8(c.g);
  out.push_back(',');
  push_u8(c.b);
  out.push_back(',');
  const uint32_t milli = (static_cast<uint32_t>(c.a) * 1000u + 127u) / 255u;
  if (milli == 0u) {
    out.push_back('0');
  } else if (milli >= 1000u) {
    out.push_back('1');
  } else {
    char frac[5] = {'0', '.',
                    static_cast<char>('0' + (milli / 100u) % 10u),
                    static_cast<char>('0' + (milli / 10u) % 10u),
                    static_cast<char>('0' + (milli % 10u))};
    size_t len = 5u;
    while (len > 3u && frac[len - 1u] == '0') --len;
    out.append(std::string_view(frac, len));
  }
  out.push_back(')');
}

/// `nv::svg::PictureVisitor` backend streaming compact, injection-free `<path .../>` elements.
template <class TextSink>
struct SvgXmlPathBackend {
  TextSink& svg_out;
  std::string d_buf;

  void sep() {
    if (!d_buf.empty()) d_buf.push_back(' ');
  }
  void move_to(float x, float y) {
    if (svg_out.aborted()) return;
    sep();
    d_buf.push_back('M');
    append_svg_float(d_buf, x);
    d_buf.push_back(' ');
    append_svg_float(d_buf, y);
  }
  void line_to(float x, float y) {
    if (svg_out.aborted()) return;
    sep();
    d_buf.push_back('L');
    append_svg_float(d_buf, x);
    d_buf.push_back(' ');
    append_svg_float(d_buf, y);
  }
  void quad_to(float cx, float cy, float x, float y) {
    if (svg_out.aborted()) return;
    sep();
    d_buf.push_back('Q');
    append_svg_float(d_buf, cx);
    d_buf.push_back(' ');
    append_svg_float(d_buf, cy);
    d_buf.push_back(' ');
    append_svg_float(d_buf, x);
    d_buf.push_back(' ');
    append_svg_float(d_buf, y);
  }
  void cubic_to(float c1x, float c1y, float c2x, float c2y, float x, float y) {
    if (svg_out.aborted()) return;
    sep();
    d_buf.push_back('C');
    append_svg_float(d_buf, c1x);
    d_buf.push_back(' ');
    append_svg_float(d_buf, c1y);
    d_buf.push_back(' ');
    append_svg_float(d_buf, c2x);
    d_buf.push_back(' ');
    append_svg_float(d_buf, c2y);
    d_buf.push_back(' ');
    append_svg_float(d_buf, x);
    d_buf.push_back(' ');
    append_svg_float(d_buf, y);
  }
  void close() {
    if (svg_out.aborted()) return;
    sep();
    d_buf.push_back('Z');
  }
  void reset() { d_buf.clear(); }

  void paint(const ShapePaint& p) {
    if (svg_out.aborted() || d_buf.empty()) {
      d_buf.clear();
      return;
    }
    svg_out.append("<path d=\"");
    svg_out.append(d_buf);
    svg_out.push_back('"');
    if (p.fill) {
      svg_out.append(" fill=\"");
      append_svg_color(svg_out, *p.fill);
      svg_out.push_back('"');
    } else {
      svg_out.append(" fill=\"none\"");
    }
    if (p.even_odd) {
      svg_out.append(" fill-rule=\"evenodd\"");
    }
    if (p.stroke && std::isfinite(p.stroke_width) && p.stroke_width > 0.0f) {
      svg_out.append(" stroke=\"");
      append_svg_color(svg_out, *p.stroke);
      svg_out.append("\" stroke-width=\"");
      append_svg_float(svg_out, p.stroke_width);
      svg_out.append("\" stroke-linecap=\"round\" stroke-linejoin=\"round\"");
    }
    svg_out.append("/>");
    d_buf.clear();
  }
};

template <class TextSink>
[[nodiscard]] inline bool stream_svg_markup(std::span<const uint8_t> bytes, const SvgEmitOptions& opts,
                                            TextSink& sink, float* out_width, float* out_height) {
  if (bytes.empty() || bytes.size() > MAX_SVG_OP_BYTES || sink.aborted()) return false;
  const std::optional<picture::Header> header = validated_header(bytes);
  if (!header) return false;
  if (!std::isfinite(header->view_box_x) || !std::isfinite(header->view_box_y) ||
      !std::isfinite(header->view_box_width) || !std::isfinite(header->view_box_height) ||
      header->view_box_width <= 1e-6f || header->view_box_height <= 1e-6f) {
    return false;
  }

  const float width = (std::isfinite(opts.width_px) && opts.width_px > 0.0f) ? opts.width_px : header->view_box_width;
  const float height =
      (std::isfinite(opts.height_px) && opts.height_px > 0.0f) ? opts.height_px : header->view_box_height;
  if (!std::isfinite(width) || !std::isfinite(height) || width <= 0.0f || height <= 0.0f) return false;

  sink.append("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"");
  append_svg_float(sink, width);
  sink.append("\" height=\"");
  append_svg_float(sink, height);
  sink.append("\" viewBox=\"");
  append_svg_float(sink, header->view_box_x);
  sink.push_back(' ');
  append_svg_float(sink, header->view_box_y);
  sink.push_back(' ');
  append_svg_float(sink, header->view_box_width);
  sink.push_back(' ');
  append_svg_float(sink, header->view_box_height);
  sink.append("\">");

  if (opts.mirror_horizontal) {
    const double mirror_tx = 2.0 * static_cast<double>(header->view_box_x) + static_cast<double>(header->view_box_width);
    sink.append("<g transform=\"translate(");
    append_svg_double(sink, mirror_tx);
    sink.append(" 0) scale(-1 1)\">");
  }

  SvgXmlPathBackend<TextSink> backend{sink, {}};
  PictureVisitor<SvgXmlPathBackend<TextSink>> visitor{backend, opts.tint};
  picture::stream_validated(bytes, visitor);
  if (sink.aborted()) return false;

  if (opts.mirror_horizontal) sink.append("</g>");
  sink.append("</svg>");
  if (sink.aborted()) return false;

  if (out_width != nullptr) *out_width = width;
  if (out_height != nullptr) *out_height = height;
  return true;
}

}  // namespace detail

/// Validates `bytes` (enforcing `MAX_SVG_OP_BYTES`) and writes an explicit-dimension `<svg>` XML
/// document (`width`, `height`, and `viewBox`) into `out_xml`. Returns `false` on malformed or
/// over-budget payloads without leaving partial XML in `out_xml`.
[[nodiscard]] inline bool write_svg_markup(std::span<const uint8_t> bytes, const SvgEmitOptions& opts,
                                           std::string& out_xml, float* out_width = nullptr,
                                           float* out_height = nullptr) {
  out_xml.clear();
  out_xml.reserve(128u + bytes.size());
  detail::StringXmlSink sink{out_xml};
  if (!detail::stream_svg_markup(bytes, opts, sink, out_width, out_height)) {
    out_xml.clear();
    return false;
  }
  return true;
}

/// Streams `<svg>` markup directly into a base64 `data:image/svg+xml;base64,...` URI (with zero
/// intermediate XML `std::string`), aborting early if `out_uri.size() > opts.max_data_uri_bytes`.
[[nodiscard]] inline bool write_svg_data_uri(std::span<const uint8_t> bytes, const SvgEmitOptions& opts,
                                             std::string& out_uri, float* out_width = nullptr,
                                             float* out_height = nullptr) {
  out_uri.clear();
  static constexpr std::string_view kPrefix = "data:image/svg+xml;base64,";
  if (opts.max_data_uri_bytes < kPrefix.size()) return false;
  out_uri.reserve(std::min(opts.max_data_uri_bytes, 256u + bytes.size() * 2u));

  detail::BoundedBase64Sink sink(out_uri, kPrefix, opts.max_data_uri_bytes);
  float w = 0.0f;
  float h = 0.0f;
  if (!detail::stream_svg_markup(bytes, opts, sink, &w, &h) || !sink.finish()) {
    out_uri.clear();
    return false;
  }
  if (out_width != nullptr) *out_width = w;
  if (out_height != nullptr) *out_height = h;
  return true;
}

/// Optional Direct2D + WIC `<4 KiB` PNG data-URI rasterization fallback on Windows (`_WIN32`).
/// Returns `false` on non-Windows hosts or whenever COM/D2D/WIC fails or the PNG data-URI exceeds
/// `max_png_data_uri_bytes`. Validates `bytes` once and populates `out_width` / `out_height`.
[[nodiscard]] inline bool try_rasterize_svg_png_data_uri(std::span<const uint8_t> bytes, const SvgEmitOptions& opts,
                                                         std::string& out_uri,
                                                         size_t max_png_data_uri_bytes = MAX_PNG_DATA_URI_BYTES,
                                                         float* out_width = nullptr, float* out_height = nullptr) {
  out_uri.clear();
  static constexpr std::string_view kPngPrefix = "data:image/png;base64,";
  if (max_png_data_uri_bytes < kPngPrefix.size()) return false;
  const size_t max_raw_png_bytes = ((max_png_data_uri_bytes - kPngPrefix.size()) / 4u) * 3u;
  std::vector<uint8_t> png_bytes;
  float w = 0.0f;
  float h = 0.0f;
  if (!detail::rasterize_svg_png_bytes(bytes, MAX_SVG_OP_BYTES, opts.width_px, opts.height_px, opts.tint,
                                       opts.mirror_horizontal, max_raw_png_bytes, png_bytes, &w, &h)) {
    return false;
  }
  const size_t uri_len = kPngPrefix.size() + ((png_bytes.size() + 2u) / 3u) * 4u;
  if (uri_len > max_png_data_uri_bytes) return false;

  out_uri.reserve(uri_len);
  detail::BoundedBase64Sink sink(out_uri, kPngPrefix, max_png_data_uri_bytes);
  sink.append_bytes(png_bytes);
  if (!sink.finish()) {
    out_uri.clear();
    return false;
  }
  if (out_width != nullptr) *out_width = w;
  if (out_height != nullptr) *out_height = h;
  return true;
}

/// Emits an Adaptive Cards 1.5 `Image` element for `bytes` into `sink`.
/// Returns `false` (writing zero tokens to `sink`) when `bytes` is invalid or exceeds budget.
template <JsonSink Sink>
[[nodiscard]] inline bool write_adaptive_card_image(Sink& sink, std::span<const uint8_t> bytes,
                                                    const AdaptiveCardImageOptions& opts = {}) {
  std::string data_uri;
  float width = opts.svg.width_px;
  float height = opts.svg.height_px;
  bool ok = false;
  if (opts.prefer_png_fallback) {
    ok = try_rasterize_svg_png_data_uri(bytes, opts.svg, data_uri, opts.max_png_data_uri_bytes, &width, &height);
  }
  if (!ok) {
    ok = write_svg_data_uri(bytes, opts.svg, data_uri, &width, &height);
  }
  if (!ok) return false;

  const std::string w_str = detail::format_px_dim(width);
  const std::string h_str = detail::format_px_dim(height);

  sink.begin_object();
  sink.key("type");
  sink.str("Image");
  sink.key("url");
  sink.str(data_uri);
  sink.key("width");
  sink.str(w_str);
  sink.key("height");
  sink.str(h_str);
  if (!opts.alt_text.empty()) {
    sink.key("altText");
    sink.str(opts.alt_text);
  }
  if (!opts.horizontal_alignment.empty()) {
    sink.key("horizontalAlignment");
    sink.str(opts.horizontal_alignment);
  }
  sink.end_object();
  return true;
}

/// Convenience overload reading `tint` and `mirror_directional` from a bound `nv::svg::SvgTable`.
/// Directional mirroring is strictly gated on `opts.is_rtl`.
template <JsonSink Sink>
[[nodiscard]] inline bool write_adaptive_card_image(Sink& sink, const SvgTable& table, uint32_t node_index,
                                                    std::span<const uint8_t> bytes,
                                                    AdaptiveCardImageOptions opts = {}) {
  if (table.has(node_index)) {
    const SvgData row = table.at(node_index);
    if (!opts.svg.tint && row.tint) opts.svg.tint = row.tint;
    opts.svg.mirror_horizontal = opts.svg.mirror_horizontal || (row.mirror_directional && opts.is_rtl);
  }
  return write_adaptive_card_image(sink, bytes, opts);
}

}  // namespace nv::svg::windows
