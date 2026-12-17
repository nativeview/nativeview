// Windows-only test helper: an offscreen premultiplied-BGRA WIC bitmap with a Direct2D target (and
// its paint cache) over it, shared by the Direct2D pixel suites.
#pragma once

#include "helpers.hpp"

#include <nv/windows/d2d_internal.hpp>

#include <wincodec.h>
#include <wrl/client.h>

#include <vector>

namespace nv::win::test {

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
    NV_CHECK(SUCCEEDED(::CoCreateInstance(CLSID_WICImagingFactory, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&wic))));
    NV_CHECK(SUCCEEDED(wic->CreateBitmap(w, h, GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad, &bitmap)));
    NV_CHECK(SUCCEEDED(::D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, &factory)));
    NV_CHECK(SUCCEEDED(factory->CreateWicBitmapRenderTarget(bitmap, D2D1::RenderTargetProperties(), &rt)));
    NV_CHECK(SUCCEEDED(rt->CreateSolidColorBrush(D2D1::ColorF(0.0f, 0.0f, 0.0f), &brush)));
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
    NV_CHECK(SUCCEEDED(bitmap->CopyPixels(&rect, 4u, 4u, reinterpret_cast<BYTE*>(&out))));
    return out;
  }
};

/// `w` x `h` BGRA pixels encoded as a PNG through WIC (image fixtures).
inline std::vector<uint8_t> encode_bgra_png(IWICImagingFactory* wic, UINT w, UINT h,
                                     const uint32_t* bgra) {
  using Microsoft::WRL::ComPtr;
  ComPtr<IStream> stream;
  NV_CHECK(SUCCEEDED(::CreateStreamOnHGlobal(nullptr, TRUE, &stream)));
  ComPtr<IWICBitmapEncoder> encoder;
  NV_CHECK(SUCCEEDED(wic->CreateEncoder(GUID_ContainerFormatPng, nullptr, &encoder)));
  NV_CHECK(SUCCEEDED(encoder->Initialize(stream.Get(), WICBitmapEncoderNoCache)));
  ComPtr<IWICBitmapFrameEncode> frame;
  NV_CHECK(SUCCEEDED(encoder->CreateNewFrame(&frame, nullptr)));
  NV_CHECK(SUCCEEDED(frame->Initialize(nullptr)));
  NV_CHECK(SUCCEEDED(frame->SetSize(w, h)));
  WICPixelFormatGUID fmt = GUID_WICPixelFormat32bppBGRA;
  NV_CHECK(SUCCEEDED(frame->SetPixelFormat(&fmt)));
  NV_CHECK(SUCCEEDED(frame->WritePixels(h, w * 4u, w * h * 4u,
                                         const_cast<BYTE*>(reinterpret_cast<const BYTE*>(bgra)))));
  NV_CHECK(SUCCEEDED(frame->Commit()));
  NV_CHECK(SUCCEEDED(encoder->Commit()));
  HGLOBAL hmem = nullptr;
  NV_CHECK(SUCCEEDED(::GetHGlobalFromStream(stream.Get(), &hmem)));
  const SIZE_T sz = ::GlobalSize(hmem);
  const void* ptr = ::GlobalLock(hmem);
  NV_CHECK(ptr != nullptr && sz > 0u);
  std::vector<uint8_t> out(static_cast<const uint8_t*>(ptr), static_cast<const uint8_t*>(ptr) + sz);
  ::GlobalUnlock(hmem);
  return out;
}

}  // namespace nv::win::test
