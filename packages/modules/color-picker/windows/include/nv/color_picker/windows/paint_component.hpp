// `nv.color_picker` Windows `PaintComponent` plugin (`nv::color_picker_windows`).
#pragma once

#include <nv/color_picker/state.hpp>
#include <nv/windows/component.hpp>

#include <memory>

#if defined(_WIN32)
#include <d2d1.h>
#endif

namespace nv::color_picker_windows {

[[nodiscard]] std::unique_ptr<nv::win::WinPaintComponent> make_color_picker_paint_component();

#if defined(_WIN32)
bool d2d_color_picker(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, const D2D1_RECT_F& bounds,
                      const color_picker::ColorPickerEntry& entry, ID2D1Factory* factory = nullptr) noexcept;
#endif

}  // namespace nv::color_picker_windows
