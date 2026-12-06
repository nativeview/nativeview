// `nv.progress` Windows `PaintComponent` plugin (`nv::progress_windows`).
#pragma once

#include <nv/windows/component.hpp>
#include <nv/progress/paint_state.hpp>

#include <cstdint>
#include <memory>

#if defined(_WIN32)
#include <d2d1.h>
#endif

namespace nv::progress_windows {

[[nodiscard]] std::unique_ptr<nv::win::WinPaintComponent> make_progress_paint_component();

#if defined(_WIN32)
bool render_progress_to_d2d(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, const D2D1_RECT_F& bounds,
                            const progress::ProgressEntry& entry, int64_t now_epoch_s) noexcept;
#endif

}  // namespace nv::progress_windows
