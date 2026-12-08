// `nv.stepper` Windows `PaintComponent` plugin (`nv::stepper_windows`).
#pragma once

#include <nv/stepper/state.hpp>
#include <nv/windows/component.hpp>

#include <memory>

#if defined(_WIN32)
#include <d2d1.h>
#endif

namespace nv::stepper_windows {

[[nodiscard]] std::unique_ptr<nv::win::WinPaintComponent> make_stepper_paint_component();

#if defined(_WIN32)
bool render_stepper_to_d2d(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, const D2D1_RECT_F& bounds,
                           const stepper::StepperEntry& entry, ID2D1StrokeStyle* round_stroke = nullptr) noexcept;
#endif

}  // namespace nv::stepper_windows
