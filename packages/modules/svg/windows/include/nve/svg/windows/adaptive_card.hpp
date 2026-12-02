// `nve.svg` Windows / Adaptive Cards 1.5 leaf: decodes `nve.svg` + `nve.res.svg_picture`
// (reusing `nve::svg::PictureVisitor` and the generated flat-op validator), emits explicit-dimension
// base64 `<svg>` data-URIs (avoiding WinUI 3 scaling bugs), provides an `#ifdef _WIN32` Direct2D /
// WIC `<4 KiB` PNG fallback, and streams AC 1.5 `Image` JSON fragments into any `JsonSink`.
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

#include <nve/svg/svg.hpp>

#ifdef _WIN32
#ifndef NOMINMAX
#define NOMINMAX
#endif
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <d2d1.h>
#include <objbase.h>
#include <wincodec.h>
#include <windows.h>
#include <wrl/client.h>
#include <vector>
#endif

namespace nve::svg::windows {

/// Hard cross-platform widget cap on flat `nve.res.svg_picture` payloads (`docs/design/widgets.md` §3.1).
inline constexpr size_t MAX_SVG_OP_BYTES = 2048u;
/// Maximum allowed length of an inline SVG data-URI (`docs/design/widgets.md` §3.3).
inline constexpr size_t MAX_SVG_DATA_URI_BYTES = 8192u;
/// Maximum allowed length of a Direct2D/WIC PNG fallback data-URI (`docs/design/widgets.md` §3.2 #3).
inline constexpr size_t MAX_PNG_DATA_URI_BYTES = 4096u;

/// Zero-dependency streaming JSON sink concept satisfied by `NveWidgetsWindows`'s `JsonWriter`.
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

/// Decoded `nve.svg` row including RTL directional mirroring.
struct SvgNodeData {
  uint32_t picture = 0u;
  std::optional<uint32_t> tint;
  bool mirror_directional = false;
  friend bool operator==(const SvgNodeData&, const SvgNodeData&) = default;
};

/// `nve.svg` table reader bound to one `SceneReader` (reuses `NVE_TABLE_SVG_*`).
class SvgNodeTable {
 public:
  void bind(const host::SceneReader& scene) noexcept { table_.bind(scene, NVE_TABLE_SVG_DESC); }
  [[nodiscard]] bool has(uint32_t index) const noexcept { return table_.has(index); }
  [[nodiscard]] SvgNodeData at(uint32_t index) const noexcept {
    const host::RowRef r = table_.at(index);
    const std::optional<host::Rgba> tint = r.opt_color(NVE_TABLE_SVG_TINT);
    return SvgNodeData{
        r.bits(NVE_TABLE_SVG_PICTURE),
        tint ? std::optional<uint32_t>(tint->packed) : std::nullopt,
        r.boolean(NVE_TABLE_SVG_MIRROR_DIRECTIONAL),
    };
  }

 private:
  host::BoundTable table_;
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
  /// When `true` on Windows (`_WIN32`), tries Direct2D/WIC `<4 KiB` PNG rasterization first.
  bool prefer_png_fallback = false;
  size_t max_png_data_uri_bytes = MAX_PNG_DATA_URI_BYTES;
};

namespace detail {

inline constexpr float kMaxCoordAbs = 1000000.0f;

/// Locale-independent finite float formatter (never calls `<locale>` or `snprintf`).
inline void append_svg_float(std::string& out, float raw) {
  float v = std::isfinite(raw) ? raw : 0.0f;
  if (v > kMaxCoordAbs) v = kMaxCoordAbs;
  if (v < -kMaxCoordAbs) v = -kMaxCoordAbs;
  if (v == 0.0f) v = 0.0f;  // normalize -0.0f to +0.0f
  char buf[32]{};
  const auto res = std::to_chars(buf, buf + sizeof(buf), v, std::chars_format::general, 6);
  if (res.ec == std::errc{}) {
    out.append(buf, static_cast<size_t>(res.ptr - buf));
  } else {
    out.push_back('0');
  }
}

/// Locale-independent integer pixel attribute formatter (`"24px"`).
inline std::string format_px_dim(float dim) {
  const float safe = (std::isfinite(dim) && dim > 0.0f) ? dim : 1.0f;
  const long rounded = std::lround(safe);
  const int64_t clamped = rounded < 1L ? 1 : (rounded > 4096L ? 4096 : static_cast<int64_t>(rounded));
  char buf[24]{};
  const auto res = std::to_chars(buf, buf + sizeof(buf), clamped);
  std::string out(buf, static_cast<size_t>(res.ptr - buf));
  out.append("px");
  return out;
}

/// Formats `SvgColor` as `#rrggbb` (opaque) or `rgba(r,g,b,a)` (translucent) without locale drift.
inline void append_svg_color(std::string& out, SvgColor c) {
  static constexpr char kHex[] = "0123456789abcdef";
  if (c.a == 255u) {
    const char hex[7] = {'#',
                         kHex[(c.r >> 4u) & 0xFu], kHex[c.r & 0xFu],
                         kHex[(c.g >> 4u) & 0xFu], kHex[c.g & 0xFu],
                         kHex[(c.b >> 4u) & 0xFu], kHex[c.b & 0xFu]};
    out.append(hex, 7u);
    return;
  }
  char buf[16]{};
  out.append("rgba(");
  auto push_u8 = [&](uint8_t val) {
    const auto r = std::to_chars(buf, buf + sizeof(buf), static_cast<unsigned>(val));
    out.append(buf, static_cast<size_t>(r.ptr - buf));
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
    out.append(frac, len);
  }
  out.push_back(')');
}

/// Appends RFC 4648 standard base64 encoding of `data` into `out`.
inline void append_base64_bytes(std::string& out, std::span<const uint8_t> data) {
  static constexpr char kAlphabet[] =
      "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
  const size_t n = data.size();
  out.reserve(out.size() + ((n + 2u) / 3u) * 4u);
  size_t i = 0u;
  while (i + 3u <= n) {
    const uint32_t tri = (static_cast<uint32_t>(data[i]) << 16u) |
                         (static_cast<uint32_t>(data[i + 1u]) << 8u) |
                         static_cast<uint32_t>(data[i + 2u]);
    out.push_back(kAlphabet[(tri >> 18u) & 0x3Fu]);
    out.push_back(kAlphabet[(tri >> 12u) & 0x3Fu]);
    out.push_back(kAlphabet[(tri >> 6u) & 0x3Fu]);
    out.push_back(kAlphabet[tri & 0x3Fu]);
    i += 3u;
  }
  const size_t rem = n - i;
  if (rem == 1u) {
    const uint32_t tri = static_cast<uint32_t>(data[i]) << 16u;
    out.push_back(kAlphabet[(tri >> 18u) & 0x3Fu]);
    out.push_back(kAlphabet[(tri >> 12u) & 0x3Fu]);
    out.push_back('=');
    out.push_back('=');
  } else if (rem == 2u) {
    const uint32_t tri = (static_cast<uint32_t>(data[i]) << 16u) |
                         (static_cast<uint32_t>(data[i + 1u]) << 8u);
    out.push_back(kAlphabet[(tri >> 18u) & 0x3Fu]);
    out.push_back(kAlphabet[(tri >> 12u) & 0x3Fu]);
    out.push_back(kAlphabet[(tri >> 6u) & 0x3Fu]);
    out.push_back('=');
  }
}

/// `nve::svg::PictureVisitor` backend emitting compact, injection-free `<path .../>` elements.
struct SvgXmlPathBackend {
  std::string& svg_out;
  std::string d_buf;

  void sep() {
    if (!d_buf.empty()) d_buf.push_back(' ');
  }
  void move_to(float x, float y) {
    sep();
    d_buf.push_back('M');
    append_svg_float(d_buf, x);
    d_buf.push_back(' ');
    append_svg_float(d_buf, y);
  }
  void line_to(float x, float y) {
    sep();
    d_buf.push_back('L');
    append_svg_float(d_buf, x);
    d_buf.push_back(' ');
    append_svg_float(d_buf, y);
  }
  void quad_to(float cx, float cy, float x, float y) {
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
    sep();
    d_buf.push_back('Z');
  }
  void reset() { d_buf.clear(); }

  void paint(const Paint& p) {
    if (d_buf.empty()) return;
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

#ifdef _WIN32
struct WicD2DSegment {
  uint8_t op = 0u;  // 0 move, 1 line, 2 quad, 3 cubic, 4 close
  float v[6]{};
};

struct WicD2DShape {
  Microsoft::WRL::ComPtr<ID2D1PathGeometry> geometry;
  Paint paint;
};

struct WicD2DRecorder {
  ID2D1Factory* factory = nullptr;
  std::vector<WicD2DShape>& shapes;
  std::vector<WicD2DSegment> path;

  void move_to(float x, float y) { path.push_back({0u, {x, y}}); }
  void line_to(float x, float y) { path.push_back({1u, {x, y}}); }
  void quad_to(float cx, float cy, float x, float y) { path.push_back({2u, {cx, cy, x, y}}); }
  void cubic_to(float c1x, float c1y, float c2x, float c2y, float x, float y) {
    path.push_back({3u, {c1x, c1y, c2x, c2y, x, y}});
  }
  void close() { path.push_back({4u, {}}); }
  void reset() { path.clear(); }

  void paint(const Paint& p) {
    Microsoft::WRL::ComPtr<ID2D1PathGeometry> geo;
    Microsoft::WRL::ComPtr<ID2D1GeometrySink> sink;
    if (SUCCEEDED(factory->CreatePathGeometry(&geo)) && SUCCEEDED(geo->Open(&sink))) {
      sink->SetFillMode(p.even_odd ? D2D1_FILL_MODE_ALTERNATE : D2D1_FILL_MODE_WINDING);
      bool open = false;
      for (const WicD2DSegment& s : path) {
        if (s.op == 0u) {
          if (open) sink->EndFigure(D2D1_FIGURE_END_OPEN);
          sink->BeginFigure(D2D1::Point2F(s.v[0], s.v[1]), D2D1_FIGURE_BEGIN_FILLED);
          open = true;
        } else if (s.op == 1u) {
          sink->AddLine(D2D1::Point2F(s.v[0], s.v[1]));
        } else if (s.op == 2u) {
          sink->AddQuadraticBezier(D2D1::QuadraticBezierSegment(
              D2D1::Point2F(s.v[0], s.v[1]), D2D1::Point2F(s.v[2], s.v[3])));
        } else if (s.op == 3u) {
          sink->AddBezier(D2D1::BezierSegment(D2D1::Point2F(s.v[0], s.v[1]),
                                              D2D1::Point2F(s.v[2], s.v[3]),
                                              D2D1::Point2F(s.v[4], s.v[5])));
        } else {
          sink->EndFigure(D2D1_FIGURE_END_CLOSED);
          open = false;
        }
      }
      if (open) sink->EndFigure(D2D1_FIGURE_END_OPEN);
      if (SUCCEEDED(sink->Close())) shapes.push_back({std::move(geo), p});
    }
    reset();
  }
};

struct ScopedComInit {
  bool should_uninit = false;
  ScopedComInit() noexcept {
    const HRESULT hr = ::CoInitializeEx(nullptr, COINIT_MULTITHREADED);
    should_uninit = SUCCEEDED(hr);
  }
  ~ScopedComInit() noexcept {
    if (should_uninit) ::CoUninitialize();
  }
};
#endif

}  // namespace detail

/// Validates `bytes` (enforcing `MAX_SVG_OP_BYTES`) and writes an explicit-dimension `<svg>` XML
/// document (`width`, `height`, and `viewBox`) into `out_xml`. Returns `false` on malformed or
/// over-budget payloads without leaving partial XML in `out_xml`.
[[nodiscard]] inline bool write_svg_markup(std::span<const uint8_t> bytes, const SvgEmitOptions& opts,
                                           std::string& out_xml, float* out_width = nullptr,
                                           float* out_height = nullptr) {
  out_xml.clear();
  if (bytes.empty() || bytes.size() > MAX_SVG_OP_BYTES) return false;
  const std::optional<picture::Header> header = validated_header(bytes);
  if (!header) return false;

  const float width = (std::isfinite(opts.width_px) && opts.width_px > 0.0f) ? opts.width_px : header->view_box_width;
  const float height =
      (std::isfinite(opts.height_px) && opts.height_px > 0.0f) ? opts.height_px : header->view_box_height;
  if (!std::isfinite(width) || !std::isfinite(height) || width <= 0.0f || height <= 0.0f) return false;

  out_xml.reserve(128u + bytes.size());
  out_xml.append("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"");
  detail::append_svg_float(out_xml, width);
  out_xml.append("\" height=\"");
  detail::append_svg_float(out_xml, height);
  out_xml.append("\" viewBox=\"");
  detail::append_svg_float(out_xml, header->view_box_x);
  out_xml.push_back(' ');
  detail::append_svg_float(out_xml, header->view_box_y);
  out_xml.push_back(' ');
  detail::append_svg_float(out_xml, header->view_box_width);
  out_xml.push_back(' ');
  detail::append_svg_float(out_xml, header->view_box_height);
  out_xml.append("\">");

  if (opts.mirror_horizontal) {
    out_xml.append("<g transform=\"translate(");
    detail::append_svg_float(out_xml, 2.0f * header->view_box_x + header->view_box_width);
    out_xml.append(" 0) scale(-1 1)\">");
  }

  detail::SvgXmlPathBackend backend{out_xml, {}};
  PictureVisitor<detail::SvgXmlPathBackend> visitor{backend, opts.tint};
  picture::stream_validated(bytes, visitor);

  if (opts.mirror_horizontal) out_xml.append("</g>");
  out_xml.append("</svg>");

  if (out_width != nullptr) *out_width = width;
  if (out_height != nullptr) *out_height = height;
  return true;
}

/// Emits a base64 `data:image/svg+xml;base64,...` URI for `bytes` with explicit `width`, `height`,
/// and `viewBox`, enforcing both `MAX_SVG_OP_BYTES` and `opts.max_data_uri_bytes`.
[[nodiscard]] inline bool write_svg_data_uri(std::span<const uint8_t> bytes, const SvgEmitOptions& opts,
                                             std::string& out_uri, float* out_width = nullptr,
                                             float* out_height = nullptr) {
  out_uri.clear();
  std::string xml;
  float w = 0.0f;
  float h = 0.0f;
  if (!write_svg_markup(bytes, opts, xml, &w, &h)) return false;

  static constexpr std::string_view kPrefix = "data:image/svg+xml;base64,";
  const size_t encoded_len = kPrefix.size() + ((xml.size() + 2u) / 3u) * 4u;
  if (encoded_len > opts.max_data_uri_bytes) return false;

  out_uri.reserve(encoded_len);
  out_uri.append(kPrefix);
  detail::append_base64_bytes(
      out_uri, std::span<const uint8_t>(reinterpret_cast<const uint8_t*>(xml.data()), xml.size()));
  if (out_width != nullptr) *out_width = w;
  if (out_height != nullptr) *out_height = h;
  return true;
}

/// Optional Direct2D + WIC `<4 KiB` PNG data-URI rasterization fallback on Windows (`_WIN32`).
/// Returns `false` on non-Windows hosts or whenever COM/D2D/WIC fails or the PNG data-URI exceeds
/// `max_png_data_uri_bytes`.
[[nodiscard]] inline bool try_rasterize_svg_png_data_uri(std::span<const uint8_t> bytes, const SvgEmitOptions& opts,
                                                         std::string& out_uri,
                                                         size_t max_png_data_uri_bytes = MAX_PNG_DATA_URI_BYTES) {
  out_uri.clear();
#ifdef _WIN32
  if (bytes.empty() || bytes.size() > MAX_SVG_OP_BYTES) return false;
  const std::optional<picture::Header> header = validated_header(bytes);
  if (!header) return false;

  const float raw_w = (std::isfinite(opts.width_px) && opts.width_px > 0.0f) ? opts.width_px : header->view_box_width;
  const float raw_h =
      (std::isfinite(opts.height_px) && opts.height_px > 0.0f) ? opts.height_px : header->view_box_height;
  const long rw = std::lround(raw_w);
  const long rh = std::lround(raw_h);
  const UINT px_w = static_cast<UINT>(rw < 1L ? 1L : (rw > 256L ? 256L : rw));
  const UINT px_h = static_cast<UINT>(rh < 1L ? 1L : (rh > 256L ? 256L : rh));

  const std::optional<Transform> xform = view_box_transform(*header, static_cast<float>(px_w), static_cast<float>(px_h));
  if (!xform) return false;

  detail::ScopedComInit com_guard;
  Microsoft::WRL::ComPtr<IWICImagingFactory> wic;
  if (FAILED(::CoCreateInstance(CLSID_WICImagingFactory, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&wic)))) {
    return false;
  }
  Microsoft::WRL::ComPtr<ID2D1Factory> d2d;
  if (FAILED(::D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, d2d.GetAddressOf()))) return false;

  std::vector<detail::WicD2DShape> shapes;
  detail::WicD2DRecorder rec{d2d.Get(), shapes, {}};
  if (!record_picture(bytes, opts.tint, rec)) return false;

  Microsoft::WRL::ComPtr<IWICBitmap> bitmap;
  if (FAILED(wic->CreateBitmap(px_w, px_h, GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad, &bitmap))) {
    return false;
  }
  const D2D1_RENDER_TARGET_PROPERTIES rt_props = D2D1::RenderTargetProperties(
      D2D1_RENDER_TARGET_TYPE_SOFTWARE,
      D2D1::PixelFormat(DXGI_FORMAT_B8G8R8A8_UNORM, D2D1_ALPHA_MODE_PREMULTIPLIED));
  Microsoft::WRL::ComPtr<ID2D1RenderTarget> rt;
  if (FAILED(d2d->CreateWicBitmapRenderTarget(bitmap.Get(), rt_props, &rt))) return false;

  Microsoft::WRL::ComPtr<ID2D1SolidColorBrush> brush;
  if (FAILED(rt->CreateSolidColorBrush(D2D1::ColorF(0.0f, 0.0f, 0.0f, 1.0f), &brush))) return false;

  Microsoft::WRL::ComPtr<ID2D1StrokeStyle> round_stroke;
  const D2D1_STROKE_STYLE_PROPERTIES stroke_props = D2D1::StrokeStyleProperties(
      D2D1_CAP_STYLE_ROUND, D2D1_CAP_STYLE_ROUND, D2D1_CAP_STYLE_ROUND, D2D1_LINE_JOIN_ROUND);
  (void)d2d->CreateStrokeStyle(&stroke_props, nullptr, 0u, &round_stroke);

  rt->BeginDraw();
  rt->Clear(D2D1::ColorF(0.0f, 0.0f, 0.0f, 0.0f));
  D2D1::Matrix3x2F mat =
      D2D1::Matrix3x2F::Scale(xform->scale, xform->scale) * D2D1::Matrix3x2F::Translation(xform->tx, xform->ty);
  if (opts.mirror_horizontal) {
    mat = mat * D2D1::Matrix3x2F::Scale(-1.0f, 1.0f) * D2D1::Matrix3x2F::Translation(static_cast<float>(px_w), 0.0f);
  }
  rt->SetTransform(mat);
  for (const detail::WicD2DShape& s : shapes) {
    if (s.paint.fill) {
      brush->SetColor(D2D1::ColorF(s.paint.fill->r / 255.0f, s.paint.fill->g / 255.0f, s.paint.fill->b / 255.0f,
                                   s.paint.fill->a / 255.0f));
      rt->FillGeometry(s.geometry.Get(), brush.Get());
    }
    if (s.paint.stroke) {
      brush->SetColor(D2D1::ColorF(s.paint.stroke->r / 255.0f, s.paint.stroke->g / 255.0f, s.paint.stroke->b / 255.0f,
                                   s.paint.stroke->a / 255.0f));
      rt->DrawGeometry(s.geometry.Get(), brush.Get(), s.paint.stroke_width, round_stroke.Get());
    }
  }
  if (FAILED(rt->EndDraw())) return false;

  Microsoft::WRL::ComPtr<IStream> stream;
  if (FAILED(::CreateStreamOnHGlobal(nullptr, TRUE, &stream))) return false;
  Microsoft::WRL::ComPtr<IWICBitmapEncoder> encoder;
  if (FAILED(wic->CreateEncoder(GUID_ContainerFormatPng, nullptr, &encoder))) return false;
  if (FAILED(encoder->Initialize(stream.Get(), WICBitmapEncoderNoCache))) return false;
  Microsoft::WRL::ComPtr<IWICBitmapFrameEncode> frame;
  if (FAILED(encoder->CreateNewFrame(&frame, nullptr))) return false;
  if (FAILED(frame->Initialize(nullptr)) || FAILED(frame->SetSize(px_w, px_h))) return false;
  WICPixelFormatGUID fmt = GUID_WICPixelFormat32bppPBGRA;
  if (FAILED(frame->SetPixelFormat(&fmt)) || FAILED(frame->WriteSource(bitmap.Get(), nullptr)) ||
      FAILED(frame->Commit()) || FAILED(encoder->Commit())) {
    return false;
  }

  STATSTG st{};
  if (FAILED(stream->Stat(&st, STATFLAG_NONAME)) || st.cbSize.QuadPart == 0u ||
      st.cbSize.QuadPart > max_png_data_uri_bytes) {
    return false;
  }
  const size_t png_len = static_cast<size_t>(st.cbSize.QuadPart);
  static constexpr std::string_view kPngPrefix = "data:image/png;base64,";
  const size_t uri_len = kPngPrefix.size() + ((png_len + 2u) / 3u) * 4u;
  if (uri_len > max_png_data_uri_bytes) return false;

  LARGE_INTEGER zero{};
  if (FAILED(stream->Seek(zero, STREAM_SEEK_SET, nullptr))) return false;
  std::vector<uint8_t> png_bytes(png_len);
  ULONG bytes_read = 0u;
  if (FAILED(stream->Read(png_bytes.data(), static_cast<ULONG>(png_len), &bytes_read)) ||
      bytes_read != static_cast<ULONG>(png_len)) {
    return false;
  }
  out_uri.reserve(uri_len);
  out_uri.append(kPngPrefix);
  detail::append_base64_bytes(out_uri, png_bytes);
  return true;
#else
  (void)bytes;
  (void)opts;
  (void)max_png_data_uri_bytes;
  return false;
#endif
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
    ok = try_rasterize_svg_png_data_uri(bytes, opts.svg, data_uri, opts.max_png_data_uri_bytes);
    if (ok) {
      if (const std::optional<picture::Header> h = validated_header(bytes)) {
        if (!std::isfinite(width) || width <= 0.0f) width = h->view_box_width;
        if (!std::isfinite(height) || height <= 0.0f) height = h->view_box_height;
      }
    }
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

/// Convenience overload reading `tint` and `mirror_directional` from a bound `SvgNodeTable`.
template <JsonSink Sink>
[[nodiscard]] inline bool write_adaptive_card_image(Sink& sink, const SvgNodeTable& table, uint32_t node_index,
                                                    std::span<const uint8_t> bytes,
                                                    AdaptiveCardImageOptions opts = {}) {
  if (table.has(node_index)) {
    const SvgNodeData row = table.at(node_index);
    if (!opts.svg.tint && row.tint) opts.svg.tint = row.tint;
    if (!opts.svg.mirror_horizontal) opts.svg.mirror_horizontal = row.mirror_directional;
  }
  return write_adaptive_card_image(sink, bytes, opts);
}

}  // namespace nve::svg::windows
