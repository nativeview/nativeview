// `nv.select` Windows `PaintComponent` plugin (`nv::select_windows`).
#pragma once

#include <nv/select/state.hpp>
#include <nv/windows/component.hpp>

#include <memory>

#if defined(_WIN32)
#include <d2d1.h>
#endif

namespace nv::select_windows {

[[nodiscard]] std::unique_ptr<nv::win::WinPaintComponent> make_select_paint_component();

#if defined(_WIN32)
bool render_select_to_d2d(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, const D2D1_RECT_F& bounds,
                          const select::SelectEntry& entry, ID2D1Factory* factory = nullptr,
                          ID2D1StrokeStyle* round_stroke = nullptr) noexcept;
#endif

}  // namespace nv::select_windows
