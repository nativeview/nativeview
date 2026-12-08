// `nv.time_picker` Windows `PaintComponent` plugin (`nv::time_picker_windows`).
#pragma once

#include <nv/time_picker/state.hpp>
#include <nv/windows/component.hpp>

#include <memory>

#if defined(_WIN32)
#include <d2d1.h>
#endif

namespace nv::time_picker_windows {

[[nodiscard]] std::unique_ptr<nv::win::WinPaintComponent> make_time_picker_paint_component();

#if defined(_WIN32)
bool render_time_picker_to_d2d(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, const D2D1_RECT_F& bounds,
                               const time_picker::TimePickerEntry& entry,
                               ID2D1StrokeStyle* round_stroke = nullptr) noexcept;
#endif

}  // namespace nv::time_picker_windows
