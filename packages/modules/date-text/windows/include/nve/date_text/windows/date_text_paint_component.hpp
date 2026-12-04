// `nve.date_text` Windows `PaintComponent` plugin (`nve::date_text_windows`).
#pragma once

#include <NveWinComponent.hpp>
#include <nve/date_text/paint_state.hpp>

#include <cstdint>
#include <memory>

#if defined(_WIN32)
#include <d2d1.h>
#endif

namespace nve::date_text_windows {

[[nodiscard]] std::unique_ptr<nve::win::WinPaintComponent> make_date_text_paint_component();

#if defined(_WIN32)
bool render_date_text_to_d2d(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, const D2D1_RECT_F& bounds,
                             const date_text::DateTextEntry& entry, int64_t now_epoch_s) noexcept;
#endif

}  // namespace nve::date_text_windows
