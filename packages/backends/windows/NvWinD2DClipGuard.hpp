// RAII axis-aligned clip + translation guard shared by Windows Direct2D paint components.
#pragma once

#if defined(_WIN32)
#include <d2d1.h>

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

}  // namespace nv::win
#endif
