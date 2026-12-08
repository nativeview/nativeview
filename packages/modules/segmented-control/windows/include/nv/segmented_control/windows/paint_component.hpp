// `nv.segmented_control` Windows `PaintComponent` plugin (`nv::segmented_control_windows`).
#pragma once

#include <nv/segmented_control/state.hpp>
#include <nv/windows/component.hpp>

#include <memory>

#if defined(_WIN32)
#include <d2d1.h>
#endif

namespace nv::segmented_control_windows {

[[nodiscard]] std::unique_ptr<nv::win::WinPaintComponent> make_segmented_control_paint_component();

#if defined(_WIN32)
bool d2d_segmented_control(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, const D2D1_RECT_F& bounds,
                           const segmented_control::SegmentedControlEntry& entry) noexcept;
#endif

}  // namespace nv::segmented_control_windows
