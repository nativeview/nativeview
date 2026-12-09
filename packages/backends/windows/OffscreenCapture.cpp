// Headless Direct2D offscreen screenshots for `NvWinVisualTree` (32-bit BMP and WIC PNG).
#include <nv/windows/d2d_internal.hpp>

#include <wincodec.h>

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <cstring>
#include <filesystem>
#include <fstream>
#include <string>
#include <vector>

namespace nv::win {

namespace {

bool fail_shot(std::string* out_error, const char* message) {
  if (out_error != nullptr) *out_error = message;
  return false;
}

/// Renders `tree` into a top-down 32-bit premultiplied BGRA pixel buffer (no window needed).
bool render_visual_tree_to_bgra(NvWinVisualTree& tree, const DirectWriteTextMeasurer& text,
                                uint32_t width_px, uint32_t height_px, float scale_factor,
                                std::vector<uint8_t>& out_pbgra, std::string* out_error) {
  if (width_px == 0u || height_px == 0u || width_px > 16384u || height_px > 16384u) {
    return fail_shot(out_error, "screenshot size must be 1..16384 px");
  }
  ID2D1Factory* factory = nullptr;
  if (FAILED(::D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, &factory))) {
    return fail_shot(out_error, "D2D1CreateFactory failed");
  }
  const float dpi = 96.0f * (std::isfinite(scale_factor) && scale_factor > 0.0f ? scale_factor : 1.0f);
  const D2D1_RENDER_TARGET_PROPERTIES props = D2D1::RenderTargetProperties(
      D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1::PixelFormat(DXGI_FORMAT_B8G8R8A8_UNORM, D2D1_ALPHA_MODE_PREMULTIPLIED),
      dpi, dpi);
  ID2D1DCRenderTarget* rt = nullptr;
  HDC dc = nullptr;
  HBITMAP dib = nullptr;
  HGDIOBJ previous = nullptr;
  void* bits = nullptr;
  bool ok = false;
  std::string error;
  D2DPaintCache cache;
  if (FAILED(factory->CreateDCRenderTarget(&props, &rt))) {
    error = "CreateDCRenderTarget failed";
  } else if ((dc = ::CreateCompatibleDC(nullptr)) == nullptr) {
    error = "CreateCompatibleDC failed";
  } else {
    BITMAPINFO bmi{};
    bmi.bmiHeader.biSize = sizeof(BITMAPINFOHEADER);
    bmi.bmiHeader.biWidth = static_cast<LONG>(width_px);
    bmi.bmiHeader.biHeight = -static_cast<LONG>(height_px);  // top-down
    bmi.bmiHeader.biPlanes = 1;
    bmi.bmiHeader.biBitCount = 32;
    bmi.bmiHeader.biCompression = BI_RGB;
    dib = ::CreateDIBSection(dc, &bmi, DIB_RGB_COLORS, &bits, nullptr, 0);
    if (dib == nullptr || bits == nullptr) {
      error = "CreateDIBSection failed";
    } else {
      previous = ::SelectObject(dc, dib);
      const RECT bind{0, 0, static_cast<LONG>(width_px), static_cast<LONG>(height_px)};
      if (FAILED(rt->BindDC(dc, &bind))) {
        error = "ID2D1DCRenderTarget::BindDC failed";
      } else if (FAILED(paint_visual_tree_d2d(rt, factory, tree, text, cache, nullptr, true))) {
        error = "paint_visual_tree_d2d failed";
      } else {
        ::GdiFlush();
        const size_t total = static_cast<size_t>(width_px) * static_cast<size_t>(height_px) * 4u;
        out_pbgra.resize(total);
        std::memcpy(out_pbgra.data(), bits, total);
        ok = true;
      }
    }
  }
  tree.components().prune_resources();
  cache.release();
  if (rt != nullptr) rt->Release();
  if (previous != nullptr) ::SelectObject(dc, previous);
  if (dib != nullptr) ::DeleteObject(dib);
  if (dc != nullptr) ::DeleteDC(dc);
  factory->Release();
  if (!ok && out_error != nullptr) *out_error = error;
  return ok;
}

/// Writes a top-down 32-bit BGRA buffer as a bottom-up `.bmp`.
bool write_bmp(std::string_view path, uint32_t w, uint32_t h, const uint8_t* bgra, std::string* out_error) {
  const uint32_t row = w * 4u;
  BITMAPFILEHEADER file{};
  file.bfType = 0x4D42;  // "BM"
  file.bfOffBits = sizeof(BITMAPFILEHEADER) + sizeof(BITMAPINFOHEADER);
  file.bfSize = file.bfOffBits + row * h;
  BITMAPINFOHEADER info{};
  info.biSize = sizeof(BITMAPINFOHEADER);
  info.biWidth = static_cast<LONG>(w);
  info.biHeight = static_cast<LONG>(h);
  info.biPlanes = 1;
  info.biBitCount = 32;
  info.biCompression = BI_RGB;
  info.biSizeImage = row * h;
  std::ofstream out(std::filesystem::path(host::utf8_to_wstring_lossy(path)), std::ios::binary | std::ios::trunc);
  if (!out.is_open()) return fail_shot(out_error, "cannot open the BMP output file");
  out.write(reinterpret_cast<const char*>(&file), sizeof(file));
  out.write(reinterpret_cast<const char*>(&info), sizeof(info));
  for (uint32_t y = h; y-- > 0u;) out.write(reinterpret_cast<const char*>(bgra + static_cast<size_t>(y) * row), row);
  return out.good() || fail_shot(out_error, "writing the BMP output file failed");
}

void unpremultiply_bgra(std::vector<uint8_t>& buf) noexcept {
  for (size_t i = 0u; i + 3u < buf.size(); i += 4u) {
    const uint32_t a = buf[i + 3u];
    if (a > 0u && a < 255u) {
      for (size_t c = 0u; c < 3u; ++c) {
        const uint32_t v = (static_cast<uint32_t>(buf[i + c]) * 255u + (a / 2u)) / a;
        buf[i + c] = static_cast<uint8_t>(std::min<uint32_t>(255u, v));
      }
    }
  }
}

bool write_png_wic(std::string_view path, uint32_t w, uint32_t h, std::vector<uint8_t>& bgra,
                   std::string* out_error) {
  const HRESULT co_hr = ::CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED);
  const bool need_uninit = SUCCEEDED(co_hr);
  if (FAILED(co_hr) && co_hr != RPC_E_CHANGED_MODE) {
    return fail_shot(out_error, "CoInitializeEx failed");
  }
  bool ok = false;
  {
    Microsoft::WRL::ComPtr<IWICImagingFactory> wic;
    Microsoft::WRL::ComPtr<IWICStream> stream;
    Microsoft::WRL::ComPtr<IWICBitmapEncoder> encoder;
    Microsoft::WRL::ComPtr<IWICBitmapFrameEncode> frame;
    WICPixelFormatGUID fmt = GUID_WICPixelFormat32bppBGRA;
    const std::wstring wpath = host::utf8_to_wstring_lossy(path);
    const UINT stride = static_cast<UINT>(w * 4u);
    const UINT buf_size = static_cast<UINT>(bgra.size());
    if (FAILED(::CoCreateInstance(CLSID_WICImagingFactory, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&wic)))) {
      (void)fail_shot(out_error, "CoCreateInstance(CLSID_WICImagingFactory) failed");
    } else if (FAILED(wic->CreateStream(&stream)) ||
               FAILED(stream->InitializeFromFilename(wpath.c_str(), GENERIC_WRITE))) {
      (void)fail_shot(out_error, "cannot open the PNG output file");
    } else if (FAILED(wic->CreateEncoder(GUID_ContainerFormatPng, nullptr, &encoder)) ||
               FAILED(encoder->Initialize(stream.Get(), WICBitmapEncoderNoCache))) {
      (void)fail_shot(out_error, "WIC PNG encoder initialization failed");
    } else if (FAILED(encoder->CreateNewFrame(&frame, nullptr)) ||
               FAILED(frame->Initialize(nullptr)) ||
               FAILED(frame->SetSize(static_cast<UINT>(w), static_cast<UINT>(h))) ||
               FAILED(frame->SetPixelFormat(&fmt)) ||
               FAILED(frame->WritePixels(static_cast<UINT>(h), stride, buf_size, bgra.data())) ||
               FAILED(frame->Commit()) ||
               FAILED(encoder->Commit())) {
      (void)fail_shot(out_error, "WIC PNG frame encoding failed");
    } else {
      ok = true;
    }
  }
  if (need_uninit) ::CoUninitialize();
  return ok;
}

}  // namespace

bool render_visual_tree_to_bmp(NvWinVisualTree& tree, const DirectWriteTextMeasurer& text, uint32_t width_px,
                               uint32_t height_px, float scale_factor, std::string_view out_bmp_path,
                               std::string* out_error) {
  std::vector<uint8_t> pbgra;
  if (!render_visual_tree_to_bgra(tree, text, width_px, height_px, scale_factor, pbgra, out_error)) {
    return false;
  }
  return write_bmp(out_bmp_path, width_px, height_px, pbgra.data(), out_error);
}

bool render_visual_tree_to_png(NvWinVisualTree& tree, const DirectWriteTextMeasurer& text, uint32_t width_px,
                               uint32_t height_px, float scale_factor, std::string_view out_png_path,
                               std::string* out_error) {
  std::vector<uint8_t> bgra;
  if (!render_visual_tree_to_bgra(tree, text, width_px, height_px, scale_factor, bgra, out_error)) {
    return false;
  }
  unpremultiply_bgra(bgra);
  return write_png_wic(out_png_path, width_px, height_px, bgra, out_error);
}

}  // namespace nv::win
