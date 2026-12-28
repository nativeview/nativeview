// Direct2D `Visual::mix_blend_mode` (`CLSID_D2D1Blend` + `D2D1_COMPOSITE_MODE_PLUS`) and
// `Visual::mask_image` (Linear/Radial `ID2D1Brush` opacity layers + Conic/Image command-list
// `CLSID_D2D1Composite(DESTINATION_IN)` with `CLSID_D2D1LuminanceToAlpha` for `MaskMode::Luminance`).
#include <nv/windows/d2d_internal.hpp>
#include <nv/host/ascii.hpp>

#include <d2d1effects.h>
#include <wincodec.h>

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <optional>
#include <string>
#include <string_view>
#include <vector>

namespace nv::win::d2d_internal {

using Microsoft::WRL::ComPtr;

namespace {

[[nodiscard]] D2D1_COLOR_F mask_stop_d2d_color(uint32_t rgba, bool luminance) noexcept {
  const float a = static_cast<float>((rgba >> 24u) & 0xFFu) / 255.0f;
  if (!luminance) return D2D1::ColorF(0.0f, 0.0f, 0.0f, a);
  const float r = static_cast<float>((rgba >> 0u) & 0xFFu) / 255.0f;
  const float g = static_cast<float>((rgba >> 8u) & 0xFFu) / 255.0f;
  const float b = static_cast<float>((rgba >> 16u) & 0xFFu) / 255.0f;
  const float luma = std::clamp((0.2126f * r + 0.7152f * g + 0.0722f * b) * a, 0.0f, 1.0f);
  return D2D1::ColorF(0.0f, 0.0f, 0.0f, luma);
}

[[nodiscard]] D2D1_COLOR_F sample_conic_mask_stop(const host::MaskImageView& m, float t) noexcept {
  if (m.stop_count == 0u) return D2D1::ColorF(0.0f, 0.0f, 0.0f, 0.0f);
  const bool lum = m.mode == NV_MASK_MODE_LUMINANCE;
  const auto first = m.stop(0u);
  if (t <= first.offset) return mask_stop_d2d_color(first.color, lum);
  const auto last = m.stop(m.stop_count - 1u);
  if (t >= last.offset) return mask_stop_d2d_color(last.color, lum);
  for (uint32_t i = 1u; i < m.stop_count; ++i) {
    const auto a = m.stop(i - 1u);
    const auto b = m.stop(i);
    if (t <= b.offset) {
      const float span = b.offset - a.offset;
      const float u = span > 1e-6f ? std::clamp((t - a.offset) / span, 0.0f, 1.0f) : 1.0f;
      const float aa = mask_stop_d2d_color(a.color, lum).a;
      const float ba = mask_stop_d2d_color(b.color, lum).a;
      return D2D1::ColorF(0.0f, 0.0f, 0.0f, std::clamp(aa + (ba - aa) * u, 0.0f, 1.0f));
    }
  }
  return mask_stop_d2d_color(last.color, lum);
}

[[nodiscard]] bool decode_base64(std::string_view in, std::vector<uint8_t>& out) {
  out.clear();
  out.reserve((in.size() * 3u) / 4u + 3u);
  auto val = [](char ch) noexcept -> int {
    if (ch >= 'A' && ch <= 'Z') return ch - 'A';
    if (ch >= 'a' && ch <= 'z') return ch - 'a' + 26;
    if (ch >= '0' && ch <= '9') return ch - '0' + 52;
    if (ch == '+') return 62;
    if (ch == '/') return 63;
    return -1;
  };
  uint32_t buf = 0u;
  int bits = 0;
  for (char ch : in) {
    if (ch == '=') break;
    if (ch == ' ' || ch == '\t' || ch == '\r' || ch == '\n') continue;
    const int v = val(ch);
    if (v < 0) return false;
    buf = (buf << 6u) | static_cast<uint32_t>(v);
    bits += 6;
    if (bits >= 8) {
      bits -= 8;
      out.push_back(static_cast<uint8_t>((buf >> bits) & 0xFFu));
    }
  }
  return !out.empty();
}

[[nodiscard]] ComPtr<ID2D1Bitmap> decode_wic_mask_bitmap(ID2D1DeviceContext* dc, std::string_view uri) {
  if (dc == nullptr || uri.empty()) return nullptr;
  ComPtr<IWICImagingFactory> wic;
  if (FAILED(::CoCreateInstance(CLSID_WICImagingFactory, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&wic)))) {
    return nullptr;
  }
  ComPtr<IWICBitmapDecoder> decoder;
  std::vector<uint8_t> decoded_bytes;
  if (uri.size() > 5u && host::ascii_starts_with_ci(uri, "data:")) {
    const size_t comma = uri.find(',');
    if (comma == std::string_view::npos || !host::ascii_contains_ci(uri.substr(0u, comma), ";base64")) {
      return nullptr;
    }
    if (!decode_base64(uri.substr(comma + 1u), decoded_bytes)) return nullptr;
    ComPtr<IWICStream> stream;
    if (FAILED(wic->CreateStream(&stream))) return nullptr;
    if (FAILED(stream->InitializeFromMemory(decoded_bytes.data(), static_cast<DWORD>(decoded_bytes.size())))) {
      return nullptr;
    }
    if (FAILED(wic->CreateDecoderFromStream(stream.Get(), nullptr, WICDecodeMetadataCacheOnLoad, &decoder))) {
      return nullptr;
    }
  } else if (uri.size() > 7u && host::ascii_starts_with_ci(uri, "file://")) {
    std::string_view path = uri.substr(7u);
    // RFC 8089 Windows drive URI (`file:///C:/dir/mask.png`) carries a leading `/` before `<drive>:`.
    if (path.size() >= 3u && path[0] == '/' &&
        ((path[1] >= 'A' && path[1] <= 'Z') || (path[1] >= 'a' && path[1] <= 'z')) && path[2] == ':') {
      path.remove_prefix(1u);
    }
    const std::wstring wpath = host::utf8_to_wstring_lossy(path);
    if (FAILED(wic->CreateDecoderFromFilename(wpath.c_str(), nullptr, GENERIC_READ,
                                              WICDecodeMetadataCacheOnLoad, &decoder))) {
      return nullptr;
    }
  } else {
    return nullptr;
  }
  ComPtr<IWICBitmapFrameDecode> frame;
  if (FAILED(decoder->GetFrame(0u, &frame))) return nullptr;
  ComPtr<IWICFormatConverter> conv;
  if (FAILED(wic->CreateFormatConverter(&conv))) return nullptr;
  if (FAILED(conv->Initialize(frame.Get(), GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, nullptr, 0.0,
                              WICBitmapPaletteTypeCustom))) {
    return nullptr;
  }
  ComPtr<ID2D1Bitmap> bmp;
  if (FAILED(dc->CreateBitmapFromWicBitmap(conv.Get(), nullptr, &bmp))) return nullptr;
  return bmp;
}

}  // namespace

std::optional<D2D1_BLEND_MODE> to_d2d_blend_mode(uint8_t mode) noexcept {
  switch (mode) {
    case NV_BLEND_MODE_MULTIPLY: return D2D1_BLEND_MODE_MULTIPLY;
    case NV_BLEND_MODE_SCREEN: return D2D1_BLEND_MODE_SCREEN;
    case NV_BLEND_MODE_OVERLAY: return D2D1_BLEND_MODE_OVERLAY;
    case NV_BLEND_MODE_DARKEN: return D2D1_BLEND_MODE_DARKEN;
    case NV_BLEND_MODE_LIGHTEN: return D2D1_BLEND_MODE_LIGHTEN;
    case NV_BLEND_MODE_COLOR_DODGE: return D2D1_BLEND_MODE_COLOR_DODGE;
    case NV_BLEND_MODE_COLOR_BURN: return D2D1_BLEND_MODE_COLOR_BURN;
    case NV_BLEND_MODE_HARD_LIGHT: return D2D1_BLEND_MODE_HARD_LIGHT;
    case NV_BLEND_MODE_SOFT_LIGHT: return D2D1_BLEND_MODE_SOFT_LIGHT;
    case NV_BLEND_MODE_DIFFERENCE: return D2D1_BLEND_MODE_DIFFERENCE;
    case NV_BLEND_MODE_EXCLUSION: return D2D1_BLEND_MODE_EXCLUSION;
    case NV_BLEND_MODE_HUE: return D2D1_BLEND_MODE_HUE;
    case NV_BLEND_MODE_SATURATION: return D2D1_BLEND_MODE_SATURATION;
    case NV_BLEND_MODE_COLOR: return D2D1_BLEND_MODE_COLOR;
    case NV_BLEND_MODE_LUMINOSITY: return D2D1_BLEND_MODE_LUMINOSITY;
    default: return std::nullopt;
  }
}

ComPtr<ID2D1Brush> build_mask_opacity_brush(ID2D1RenderTarget* rt, const host::MaskImageView& m, const Rect& r) {
  if (rt == nullptr || r.empty() || m.stop_count < 2u) return nullptr;
  if (m.tag != NV_MASK_IMAGE_TAG_LINEAR && m.tag != NV_MASK_IMAGE_TAG_RADIAL) return nullptr;
  const bool lum = m.mode == NV_MASK_MODE_LUMINANCE;
  std::vector<D2D1_GRADIENT_STOP> stops;
  stops.reserve(m.stop_count);
  for (uint32_t i = 0u; i < m.stop_count; ++i) {
    const auto st = m.stop(i);
    stops.push_back(D2D1::GradientStop(st.offset, mask_stop_d2d_color(st.color, lum)));
  }
  ComPtr<ID2D1GradientStopCollection> col;
  if (FAILED(rt->CreateGradientStopCollection(stops.data(), static_cast<UINT32>(stops.size()), &col))) {
    return nullptr;
  }
  if (m.tag == NV_MASK_IMAGE_TAG_RADIAL) {
    const float rx = m.rx * 0.5f * r.width, ry = m.ry * 0.5f * r.height;
    if (rx <= 1e-6f || ry <= 1e-6f) {
      ComPtr<ID2D1SolidColorBrush> solid;
      if (SUCCEEDED(rt->CreateSolidColorBrush(stops.back().color, &solid))) return solid;
      return nullptr;
    }
    ComPtr<ID2D1RadialGradientBrush> radial;
    const D2D1_POINT_2F center = D2D1::Point2F(r.x + m.cx * r.width, r.y + m.cy * r.height);
    if (SUCCEEDED(rt->CreateRadialGradientBrush(
            D2D1::RadialGradientBrushProperties(center, D2D1::Point2F(0.0f, 0.0f), rx, ry), col.Get(), &radial))) {
      return radial;
    }
    return nullptr;
  }
  constexpr float kDegToRad = 3.14159265358979323846f / 180.0f;
  const float dx = std::sin(m.angle_deg * kDegToRad), dy = -std::cos(m.angle_deg * kDegToRad);
  const float half = 0.5f * (std::fabs(r.width * dx) + std::fabs(r.height * dy));
  const float cx = r.x + r.width * 0.5f, cy = r.y + r.height * 0.5f;
  ComPtr<ID2D1LinearGradientBrush> lin;
  if (SUCCEEDED(rt->CreateLinearGradientBrush(
          D2D1::LinearGradientBrushProperties(D2D1::Point2F(cx - dx * half, cy - dy * half),
                                              D2D1::Point2F(cx + dx * half, cy + dy * half)),
          col.Get(), &lin))) {
    return lin;
  }
  return nullptr;
}

ID2D1Geometry* build_cutout_geometry(ID2D1Factory* factory, const Rect& r, const host::MaskImageView& m,
                                     float outer_reach) {
  if (factory == nullptr || r.empty() || m.tag != NV_MASK_IMAGE_TAG_CUTOUT || m.cutout_count == 0u) return nullptr;
  const bool clip_to_box = (m.cutout_flags & NV_MASK_CUTOUT_FLAG_CLIP_TO_BOX) != 0u;
  const Rect outer = clip_to_box ? r : r.inflate(std::max(outer_reach, 4096.0f));
  ComPtr<ID2D1RectangleGeometry> base_rect;
  if (FAILED(factory->CreateRectangleGeometry(to_d2d(outer), &base_rect))) return nullptr;
  ComPtr<ID2D1Geometry> acc = base_rect;
  for (uint32_t i = 0u; i < m.cutout_count; ++i) {
    ComPtr<ID2D1PathGeometry> hole;
    hole.Attach(build_box_shape_geometry(factory, r, m.cutout_shape_bytes(i), 0.0f));
    if (!hole) continue;
    ComPtr<ID2D1PathGeometry> next;
    ComPtr<ID2D1GeometrySink> sink;
    if (FAILED(factory->CreatePathGeometry(&next)) || FAILED(next->Open(&sink))) return nullptr;
    const HRESULT combine_hr = acc->CombineWithGeometry(hole.Get(), D2D1_COMBINE_MODE_EXCLUDE, nullptr, sink.Get());
    const HRESULT close_hr = sink->Close();
    if (FAILED(combine_hr) || FAILED(close_hr)) return nullptr;
    acc = std::move(next);
  }
  return acc.Detach();
}

ComPtr<ID2D1Image> apply_complex_mask_effect(ID2D1DeviceContext* dc, ID2D1Factory* factory,
                                             ID2D1SolidColorBrush* brush, D2DPaintCache& cache,
                                             ID2D1Image* content_image, const host::MaskImageView& m,
                                             const Rect& r, uint32_t depth,
                                             std::vector<ComPtr<ID2D1Effect>>& keep_alive) {
  if (dc == nullptr || content_image == nullptr || r.empty()) return nullptr;
  ID2D1DeviceContext* mask_rec = cache.begin_recording(dc, depth);
  if (mask_rec == nullptr) return nullptr;
  bool drew_mask = false;
  if (m.tag == NV_MASK_IMAGE_TAG_CUTOUT && factory != nullptr) {
    ComPtr<ID2D1Geometry> cg;
    cg.Attach(build_cutout_geometry(factory, r, m, 4096.0f));
    ComPtr<ID2D1SolidColorBrush> solid;
    if (cg && SUCCEEDED(mask_rec->CreateSolidColorBrush(D2D1::ColorF(0.0f, 0.0f, 0.0f, 1.0f), &solid))) {
      mask_rec->FillGeometry(cg.Get(), solid.Get());
      drew_mask = true;
    }
  } else if (m.tag == NV_MASK_IMAGE_TAG_LINEAR || m.tag == NV_MASK_IMAGE_TAG_RADIAL) {
    if (const ComPtr<ID2D1Brush> mb = build_mask_opacity_brush(mask_rec, m, r)) {
      mask_rec->FillRectangle(to_d2d(r), mb.Get());
      drew_mask = true;
    }
  } else if (m.tag == NV_MASK_IMAGE_TAG_CONIC && factory != nullptr && brush != nullptr && m.stop_count >= 2u) {
    ID2D1PathGeometry* opaque_wedge = cache.conic_wedge(factory, true);
    ID2D1PathGeometry* alpha_wedge = cache.conic_wedge(factory, false);
    if (opaque_wedge != nullptr && alpha_wedge != nullptr) {
      constexpr int kWedges = 72;
      constexpr float kStepDeg = 360.0f / static_cast<float>(kWedges);
      constexpr float kRadToDeg = 180.0f / 3.14159265358979323846f;
      const float cx = r.x + m.cx * r.width, cy = r.y + m.cy * r.height;
      const float rx = std::max(std::fabs(cx - r.x), std::fabs(r.right() - cx));
      const float ry = std::max(std::fabs(cy - r.y), std::fabs(r.bottom() - cy));
      const float rad = std::hypot(rx, ry) + 2.0f;
      const float base_deg = m.start_angle_rad * kRadToDeg - 90.0f;
      mask_rec->PushAxisAlignedClip(to_d2d(r), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
      const D2D1::Matrix3x2F scale_m = D2D1::Matrix3x2F::Scale(rad, rad);
      const D2D1::Matrix3x2F trans_m = D2D1::Matrix3x2F::Translation(cx, cy);
      for (int i = 0; i < kWedges; ++i) {
        const D2D1_COLOR_F col = sample_conic_mask_stop(m, (static_cast<float>(i) + 0.5f) / static_cast<float>(kWedges));
        if (col.a <= 1e-6f) continue;
        ComPtr<ID2D1SolidColorBrush> wb;
        if (FAILED(mask_rec->CreateSolidColorBrush(col, &wb))) continue;
        mask_rec->SetTransform(scale_m * D2D1::Matrix3x2F::Rotation(base_deg + static_cast<float>(i) * kStepDeg) * trans_m);
        mask_rec->FillGeometry(col.a >= 0.999f ? opaque_wedge : alpha_wedge, wb.Get());
      }
      mask_rec->SetTransform(D2D1::Matrix3x2F::Identity());
      mask_rec->PopAxisAlignedClip();
      drew_mask = true;
    }
  } else if (m.tag == NV_MASK_IMAGE_TAG_IMAGE) {
    bool hit = false;
    ID2D1Bitmap* cached = cache.cached_mask_bitmap(dc, m.uri, hit);
    ComPtr<ID2D1Bitmap> decoded;
    if (!hit) {
      decoded = decode_wic_mask_bitmap(dc, m.uri);
      cache.store_mask_bitmap(dc, m.uri, decoded.Get());
      cached = decoded.Get();
    }
    if (cached != nullptr) {
      mask_rec->DrawBitmap(cached, to_d2d(r));
      drew_mask = true;
    }
  }
  const ComPtr<ID2D1CommandList> mask_list = cache.end_recording(depth);
  if (!drew_mask || !mask_list) return nullptr;

  ComPtr<ID2D1Image> mask_source = mask_list;
  if (m.tag == NV_MASK_IMAGE_TAG_IMAGE && m.mode == NV_MASK_MODE_LUMINANCE) {
    ComPtr<ID2D1Effect> luma;
    if (SUCCEEDED(dc->CreateEffect(CLSID_D2D1LuminanceToAlpha, &luma))) {
      luma->SetInput(0u, mask_list.Get());
      luma->GetOutput(&mask_source);
      keep_alive.push_back(std::move(luma));
    }
  }
  ComPtr<ID2D1Effect> comp;
  if (FAILED(dc->CreateEffect(CLSID_D2D1Composite, &comp))) return nullptr;
  (void)comp->SetValue(D2D1_COMPOSITE_PROP_MODE, D2D1_COMPOSITE_MODE_DESTINATION_IN);
  comp->SetInput(0u, content_image);
  comp->SetInput(1u, mask_source.Get());
  ComPtr<ID2D1Image> out;
  comp->GetOutput(&out);
  keep_alive.push_back(std::move(comp));
  return out;
}

ComPtr<ID2D1Image> apply_post_mask_clip_opacity(ID2D1DeviceContext* dc, ID2D1Factory* factory,
                                                D2DPaintCache& cache, ID2D1Image* image,
                                                std::span<const uint8_t> clip_path_bytes, const Rect& r,
                                                float opacity, uint32_t depth,
                                                std::vector<ComPtr<ID2D1Effect>>& keep_alive) {
  ComPtr<ID2D1Image> cur = image;
  if (dc == nullptr || !cur) return cur;
  if (!clip_path_bytes.empty() && !r.empty()) {
    if (ID2D1DeviceContext* rec = cache.begin_recording(dc, depth)) {
      if (ID2D1PathGeometry* cg = build_box_shape_geometry(factory, r, clip_path_bytes, 0.0f)) {
        D2DGeometryClipGuard guard(rec, cg, to_d2d(r), /*take_mask=*/true);
        if (guard.active()) {
          rec->DrawImage(cur.Get(), nullptr, nullptr, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_COMPOSITE_MODE_SOURCE_OVER);
        }
      }
      if (ComPtr<ID2D1CommandList> clipped = cache.end_recording(depth)) cur = std::move(clipped);
    }
  }
  if (opacity < 0.999f) {
    ComPtr<ID2D1Effect> fx;
    if (SUCCEEDED(dc->CreateEffect(CLSID_D2D1ColorMatrix, &fx))) {
      const float a = std::clamp(opacity, 0.0f, 1.0f);
      const D2D1_MATRIX_5X4_F m = D2D1::Matrix5x4F(
          a, 0.0f, 0.0f, 0.0f,
          0.0f, a, 0.0f, 0.0f,
          0.0f, 0.0f, a, 0.0f,
          0.0f, 0.0f, 0.0f, a,
          0.0f, 0.0f, 0.0f, 0.0f);
      (void)fx->SetValue(D2D1_COLORMATRIX_PROP_COLOR_MATRIX, m);
      (void)fx->SetValue(D2D1_COLORMATRIX_PROP_ALPHA_MODE, D2D1_COLORMATRIX_ALPHA_MODE_PREMULTIPLIED);
      fx->SetInput(0u, cur.Get());
      ComPtr<ID2D1Image> out;
      fx->GetOutput(&out);
      if (out) cur = std::move(out);
      keep_alive.push_back(std::move(fx));
    }
  }
  return cur;
}

void draw_blended_image(ID2D1DeviceContext* dc, ID2D1Image* backdrop_list, ID2D1Image* foreground_image,
                        uint8_t blend_mode, const Rect& crop_rect) {
  if (dc == nullptr || foreground_image == nullptr) return;
  auto draw_replaced = [&](ID2D1Effect* fx) {
    // `crop(bg)` already holds the backdrop inside `crop_rect`; drawing back with `SOURCE_COPY`
    // clipped to `crop_rect` avoids double-compositing semi-transparent backdrop pixels where `fg` is clear.
    // Under rotated/skewed transforms, `PER_PRIMITIVE` + `SOURCE_COPY` darkens partially covered clip edges,
    // so use crisp `ALIASED` coverage instead.
    D2D1_MATRIX_3X2_F xf{};
    dc->GetTransform(&xf);
    const D2D1_ANTIALIAS_MODE aa =
        (xf._12 != 0.0f || xf._21 != 0.0f) ? D2D1_ANTIALIAS_MODE_ALIASED : D2D1_ANTIALIAS_MODE_PER_PRIMITIVE;
    dc->PushAxisAlignedClip(to_d2d(crop_rect), aa);
    dc->DrawImage(fx, nullptr, nullptr, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_COMPOSITE_MODE_SOURCE_COPY);
    dc->PopAxisAlignedClip();
  };
  if (blend_mode == NV_BLEND_MODE_PLUS_LIGHTER) {
    if (backdrop_list == nullptr) {
      dc->DrawImage(foreground_image, nullptr, nullptr, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_COMPOSITE_MODE_PLUS);
      return;
    }
    ComPtr<ID2D1Effect> crop;
    ComPtr<ID2D1Effect> comp;
    if (FAILED(dc->CreateEffect(CLSID_D2D1Crop, &crop)) || FAILED(dc->CreateEffect(CLSID_D2D1Composite, &comp))) {
      dc->DrawImage(foreground_image, nullptr, nullptr, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_COMPOSITE_MODE_PLUS);
      return;
    }
    const D2D1_VECTOR_4F crop_v{crop_rect.x, crop_rect.y, crop_rect.right(), crop_rect.bottom()};
    (void)crop->SetValue(D2D1_CROP_PROP_RECT, crop_v);
    (void)crop->SetValue(D2D1_CROP_PROP_BORDER_MODE, D2D1_BORDER_MODE_HARD);
    crop->SetInput(0u, backdrop_list);
    (void)comp->SetValue(D2D1_COMPOSITE_PROP_MODE, D2D1_COMPOSITE_MODE_PLUS);
    comp->SetInputEffect(0u, crop.Get());
    comp->SetInput(1u, foreground_image);
    draw_replaced(comp.Get());
    return;
  }
  const auto mode = to_d2d_blend_mode(blend_mode);
  if (!mode.has_value() || backdrop_list == nullptr) {
    dc->DrawImage(foreground_image, nullptr, nullptr, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_COMPOSITE_MODE_SOURCE_OVER);
    return;
  }
  ComPtr<ID2D1Effect> crop;
  ComPtr<ID2D1Effect> blend;
  if (FAILED(dc->CreateEffect(CLSID_D2D1Crop, &crop)) || FAILED(dc->CreateEffect(CLSID_D2D1Blend, &blend))) {
    dc->DrawImage(foreground_image, nullptr, nullptr, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_COMPOSITE_MODE_SOURCE_OVER);
    return;
  }
  const D2D1_VECTOR_4F crop_v{crop_rect.x, crop_rect.y, crop_rect.right(), crop_rect.bottom()};
  (void)crop->SetValue(D2D1_CROP_PROP_RECT, crop_v);
  (void)crop->SetValue(D2D1_CROP_PROP_BORDER_MODE, D2D1_BORDER_MODE_HARD);
  crop->SetInput(0u, backdrop_list);
  (void)blend->SetValue(D2D1_BLEND_PROP_MODE, *mode);
  blend->SetInputEffect(0u, crop.Get());
  blend->SetInput(1u, foreground_image);
  draw_replaced(blend.Get());
}

}  // namespace nv::win::d2d_internal
