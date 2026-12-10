// RAII axis-aligned and geometric mask clip guards shared by Windows Direct2D painting.
#pragma once

#if defined(_WIN32)
#include <d2d1.h>

#include <utility>

namespace nv::win {

struct D2DClipTransformGuard {
  ID2D1RenderTarget* rt = nullptr;
  D2D1::Matrix3x2F prev = D2D1::Matrix3x2F::Identity();

  D2DClipTransformGuard(ID2D1RenderTarget* target, const D2D1_RECT_F& bounds) noexcept : rt(target) {
    rt->GetTransform(&prev);
    rt->PushAxisAlignedClip(bounds, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
    rt->SetTransform(D2D1::Matrix3x2F::Translation(bounds.left, bounds.top) * prev);
  }

  ~D2DClipTransformGuard() noexcept {
    rt->SetTransform(prev);
    rt->PopAxisAlignedClip();
  }

  D2DClipTransformGuard(const D2DClipTransformGuard&) = delete;
  D2DClipTransformGuard& operator=(const D2DClipTransformGuard&) = delete;
};

/// RAII Direct2D geometric mask layer guard (`PushLayer` with `geometricMask` / `PopLayer`).
struct D2DGeometryClipGuard {
  ID2D1RenderTarget* rt = nullptr;
  ID2D1Layer* layer = nullptr;
  ID2D1Geometry* owned_mask = nullptr;

  D2DGeometryClipGuard() noexcept = default;
  D2DGeometryClipGuard(ID2D1RenderTarget* target, ID2D1Geometry* mask,
                       const D2D1_RECT_F& bounds = D2D1::InfiniteRect(), bool take_mask = false) noexcept
      : rt(target), owned_mask(take_mask ? mask : nullptr) {
    if (rt == nullptr || mask == nullptr) {
      release_mask();
      return;
    }
    if (FAILED(rt->CreateLayer(nullptr, &layer)) || layer == nullptr) {
      layer = nullptr;
      release_mask();
      return;
    }
    rt->PushLayer(D2D1::LayerParameters(bounds, mask, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1::IdentityMatrix(),
                                        1.0f, nullptr, D2D1_LAYER_OPTIONS_NONE),
                  layer);
  }
  D2DGeometryClipGuard(D2DGeometryClipGuard&& o) noexcept
      : rt(std::exchange(o.rt, nullptr)),
        layer(std::exchange(o.layer, nullptr)),
        owned_mask(std::exchange(o.owned_mask, nullptr)) {}
  D2DGeometryClipGuard& operator=(D2DGeometryClipGuard&& o) noexcept {
    if (this != &o) {
      reset();
      rt = std::exchange(o.rt, nullptr);
      layer = std::exchange(o.layer, nullptr);
      owned_mask = std::exchange(o.owned_mask, nullptr);
    }
    return *this;
  }
  ~D2DGeometryClipGuard() noexcept { reset(); }

  [[nodiscard]] bool active() const noexcept { return layer != nullptr; }

  void reset() noexcept {
    if (layer != nullptr && rt != nullptr) {
      rt->PopLayer();
      layer->Release();
      layer = nullptr;
    }
    release_mask();
    rt = nullptr;
  }

  D2DGeometryClipGuard(const D2DGeometryClipGuard&) = delete;
  D2DGeometryClipGuard& operator=(const D2DGeometryClipGuard&) = delete;

 private:
  void release_mask() noexcept {
    if (owned_mask != nullptr) {
      owned_mask->Release();
      owned_mask = nullptr;
    }
  }
};

}  // namespace nv::win
#endif
