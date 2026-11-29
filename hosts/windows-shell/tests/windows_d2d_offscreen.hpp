// Windows-only test helper: an offscreen premultiplied-BGRA WIC bitmap with a Direct2D target (and
// its paint cache) over it, shared by the Direct2D pixel suites.
#pragma once

#include "windows_test_helpers.hpp"

#include "NveWinD2DInternal.hpp"

#include <wincodec.h>

namespace nve::win::test {

struct Offscreen {
  IWICImagingFactory* wic = nullptr;
  IWICBitmap* bitmap = nullptr;
  ID2D1Factory* factory = nullptr;
  ID2D1RenderTarget* rt = nullptr;
  ID2D1SolidColorBrush* brush = nullptr;
  D2DPaintCache cache;
  UINT w, h;

  Offscreen(UINT width, UINT height) : w(width), h(height) {
    (void)::CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED);
    NVE_CHECK(SUCCEEDED(::CoCreateInstance(CLSID_WICImagingFactory, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&wic))));
    NVE_CHECK(SUCCEEDED(wic->CreateBitmap(w, h, GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad, &bitmap)));
    NVE_CHECK(SUCCEEDED(::D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, &factory)));
    NVE_CHECK(SUCCEEDED(factory->CreateWicBitmapRenderTarget(bitmap, D2D1::RenderTargetProperties(), &rt)));
    NVE_CHECK(SUCCEEDED(rt->CreateSolidColorBrush(D2D1::ColorF(0.0f, 0.0f, 0.0f), &brush)));
  }
  ~Offscreen() {
    cache.release();
    for (IUnknown* u : {static_cast<IUnknown*>(brush), static_cast<IUnknown*>(rt), static_cast<IUnknown*>(factory),
                        static_cast<IUnknown*>(bitmap), static_cast<IUnknown*>(wic)}) {
      u->Release();
    }
  }
  Offscreen(const Offscreen&) = delete;
  Offscreen& operator=(const Offscreen&) = delete;

  /// BGRA pixel at `(x, y)` as 0xAARRGGBB.
  uint32_t pixel(UINT x, UINT y) const {
    uint32_t out = 0u;
    const WICRect rect{static_cast<INT>(x), static_cast<INT>(y), 1, 1};
    NVE_CHECK(SUCCEEDED(bitmap->CopyPixels(&rect, 4u, 4u, reinterpret_cast<BYTE*>(&out))));
    return out;
  }
};

}  // namespace nve::win::test
