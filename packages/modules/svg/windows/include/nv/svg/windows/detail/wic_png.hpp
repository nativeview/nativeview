// `#ifdef _WIN32` Direct2D + WIC `<4 KiB` PNG rasterization fallback for `packages/modules/svg/windows`.
// Separated from `adaptive_card.hpp` to keep header sizes bounded and isolate Win32 COM/D2D/WIC headers.
#pragma once

#include <algorithm>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <optional>
#include <span>
#include <utility>
#include <vector>

#include <nv/svg/svg.hpp>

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
#endif

namespace nv::svg::windows::detail {

#ifdef _WIN32
struct WicD2DSegment {
  uint8_t op = 0u;  // 0 move, 1 line, 2 quad, 3 cubic, 4 close
  float v[6]{};
};

struct WicD2DShape {
  Microsoft::WRL::ComPtr<ID2D1PathGeometry> geometry;
  ShapePaint paint;
};

struct WicD2DRecorder {
  ID2D1Factory* factory = nullptr;
  std::vector<WicD2DShape>& shapes;
  std::vector<WicD2DSegment> path;
  bool failed = false;

  void move_to(float x, float y) { path.push_back({0u, {x, y}}); }
  void line_to(float x, float y) { path.push_back({1u, {x, y}}); }
  void quad_to(float cx, float cy, float x, float y) { path.push_back({2u, {cx, cy, x, y}}); }
  void cubic_to(float c1x, float c1y, float c2x, float c2y, float x, float y) {
    path.push_back({3u, {c1x, c1y, c2x, c2y, x, y}});
  }
  void close() { path.push_back({4u, {}}); }
  void reset() { path.clear(); }

  void paint(const ShapePaint& p) {
    if (failed) {
      reset();
      return;
    }
    Microsoft::WRL::ComPtr<ID2D1PathGeometry> geo;
    Microsoft::WRL::ComPtr<ID2D1GeometrySink> sink;
    if (FAILED(factory->CreatePathGeometry(&geo)) || FAILED(geo->Open(&sink))) {
      failed = true;
      reset();
      return;
    }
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
    if (FAILED(sink->Close())) {
      failed = true;
    } else {
      shapes.push_back({std::move(geo), p});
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

/// Rasterizes validated `bytes` into raw PNG bytes via Direct2D + WIC on Windows (`_WIN32`).
/// Validates `bytes` exactly once and streams via `picture::stream_validated`.
[[nodiscard]] inline bool rasterize_svg_png_bytes(std::span<const uint8_t> bytes, size_t max_op_bytes,
                                                  float width_px, float height_px, std::optional<uint32_t> tint,
                                                  bool mirror_horizontal, size_t max_png_bytes,
                                                  std::vector<uint8_t>& out_png, float* out_width = nullptr,
                                                  float* out_height = nullptr) {
  out_png.clear();
#ifdef _WIN32
  if (bytes.empty() || bytes.size() > max_op_bytes || max_png_bytes == 0u) return false;
  const std::optional<picture::Header> header = validated_header(bytes);
  if (!header) return false;
  if (!std::isfinite(header->view_box_x) || !std::isfinite(header->view_box_y) ||
      !std::isfinite(header->view_box_width) || !std::isfinite(header->view_box_height) ||
      header->view_box_width <= 1e-6f || header->view_box_height <= 1e-6f) {
    return false;
  }

  const float raw_w = (std::isfinite(width_px) && width_px > 0.0f) ? width_px : header->view_box_width;
  const float raw_h = (std::isfinite(height_px) && height_px > 0.0f) ? height_px : header->view_box_height;
  if (!std::isfinite(raw_w) || !std::isfinite(raw_h) || raw_w <= 0.0f || raw_h <= 0.0f) return false;
  // Clamp finite floats into [1.0f, 256.0f] BEFORE `std::lround` to avoid LLP64 32-bit `long` overflow.
  const UINT px_w = static_cast<UINT>(std::lround(std::clamp(raw_w, 1.0f, 256.0f)));
  const UINT px_h = static_cast<UINT>(std::lround(std::clamp(raw_h, 1.0f, 256.0f)));

  const std::optional<Transform> xform =
      view_box_transform(*header, static_cast<float>(px_w), static_cast<float>(px_h));
  if (!xform) return false;

  ScopedComInit com_guard;
  Microsoft::WRL::ComPtr<IWICImagingFactory> wic;
  if (FAILED(::CoCreateInstance(CLSID_WICImagingFactory, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&wic)))) {
    return false;
  }
  Microsoft::WRL::ComPtr<ID2D1Factory> d2d;
  if (FAILED(::D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, d2d.GetAddressOf()))) return false;

  std::vector<WicD2DShape> shapes;
  WicD2DRecorder rec{d2d.Get(), shapes, {}, false};
  PictureVisitor<WicD2DRecorder> visitor{rec, tint};
  picture::stream_validated(bytes, visitor);
  if (rec.failed) return false;

  Microsoft::WRL::ComPtr<IWICBitmap> bitmap;
  if (FAILED(wic->CreateBitmap(px_w, px_h, GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad, &bitmap))) {
    return false;
  }
  // Explicit 96 DPI ensures 1 DIP == 1 WIC pixel on HiDPI Windows 11 systems.
  const D2D1_RENDER_TARGET_PROPERTIES rt_props = D2D1::RenderTargetProperties(
      D2D1_RENDER_TARGET_TYPE_SOFTWARE,
      D2D1::PixelFormat(DXGI_FORMAT_B8G8R8A8_UNORM, D2D1_ALPHA_MODE_PREMULTIPLIED), 96.0f, 96.0f);
  Microsoft::WRL::ComPtr<ID2D1RenderTarget> rt;
  if (FAILED(d2d->CreateWicBitmapRenderTarget(bitmap.Get(), rt_props, &rt))) return false;

  Microsoft::WRL::ComPtr<ID2D1SolidColorBrush> brush;
  if (FAILED(rt->CreateSolidColorBrush(D2D1::ColorF(0.0f, 0.0f, 0.0f, 1.0f), &brush))) return false;

  Microsoft::WRL::ComPtr<ID2D1StrokeStyle> round_stroke;
  const D2D1_STROKE_STYLE_PROPERTIES stroke_props = D2D1::StrokeStyleProperties(
      D2D1_CAP_STYLE_ROUND, D2D1_CAP_STYLE_ROUND, D2D1_CAP_STYLE_ROUND, D2D1_LINE_JOIN_ROUND);
  if (FAILED(d2d->CreateStrokeStyle(&stroke_props, nullptr, 0u, &round_stroke))) return false;

  rt->BeginDraw();
  rt->Clear(D2D1::ColorF(0.0f, 0.0f, 0.0f, 0.0f));
  D2D1::Matrix3x2F mat =
      D2D1::Matrix3x2F::Scale(xform->scale, xform->scale) * D2D1::Matrix3x2F::Translation(xform->tx, xform->ty);
  if (mirror_horizontal) {
    mat = mat * D2D1::Matrix3x2F::Scale(-1.0f, 1.0f) * D2D1::Matrix3x2F::Translation(static_cast<float>(px_w), 0.0f);
  }
  rt->SetTransform(mat);
  for (const WicD2DShape& s : shapes) {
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
      st.cbSize.QuadPart > max_png_bytes) {
    return false;
  }
  const size_t png_len = static_cast<size_t>(st.cbSize.QuadPart);
  LARGE_INTEGER zero{};
  if (FAILED(stream->Seek(zero, STREAM_SEEK_SET, nullptr))) return false;
  out_png.resize(png_len);
  ULONG bytes_read = 0u;
  if (FAILED(stream->Read(out_png.data(), static_cast<ULONG>(png_len), &bytes_read)) ||
      bytes_read != static_cast<ULONG>(png_len)) {
    out_png.clear();
    return false;
  }
  if (out_width != nullptr) *out_width = raw_w;
  if (out_height != nullptr) *out_height = raw_h;
  return true;
#else
  (void)bytes;
  (void)max_op_bytes;
  (void)width_px;
  (void)height_px;
  (void)tint;
  (void)mirror_horizontal;
  (void)max_png_bytes;
  (void)out_width;
  (void)out_height;
  return false;
#endif
}

}  // namespace nv::svg::windows::detail
