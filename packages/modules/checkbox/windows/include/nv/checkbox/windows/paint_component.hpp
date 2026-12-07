// `nv.checkbox` Windows `PaintComponent` plugin (`nv::checkbox_windows`).
#pragma once

#include <nv/checkbox/state.hpp>
#include <nv/windows/component.hpp>

#include <memory>

#if defined(_WIN32)
#include <d2d1.h>
#endif

namespace nv::checkbox_windows {

[[nodiscard]] std::unique_ptr<nv::win::WinPaintComponent> make_checkbox_paint_component();

#if defined(_WIN32)
bool render_checkbox_to_d2d(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, const D2D1_RECT_F& bounds,
                            const checkbox::CheckboxEntry& entry, ID2D1Factory* factory = nullptr,
                            ID2D1StrokeStyle* round_stroke = nullptr) noexcept;
#endif

}  // namespace nv::checkbox_windows
