#pragma once

#include <cstdint>
#include <nv/button/nv_button_policy.generated.h>
#include <nv/button/nv_button_values.generated.h>

namespace nv::button {

struct ButtonMetrics {
    float height_px;
    float padding_x_px;
    float padding_y_px;
    float font_size_px;
    float corner_radius_px;
    float border_width_px;
};

struct ButtonPalette {
    uint32_t fill_rgba;
    uint32_t fg_rgba;
    uint32_t border_rgba;
};

constexpr ButtonMetrics metrics_for_size(uint8_t size) noexcept {
    const uint32_t idx = size < NV_BUTTON_HEIGHT_PX_COUNT ? size : 1u;
    return ButtonMetrics{
        static_cast<float>(NV_BUTTON_HEIGHT_PX[idx]),
        static_cast<float>(NV_BUTTON_HPAD_PX[idx]),
        static_cast<float>(NV_BUTTON_VPAD_PX[idx]),
        static_cast<float>(NV_BUTTON_FONT_SIZE_PX[idx]),
        static_cast<float>(NV_BUTTON_RADIUS_PX),
        static_cast<float>(NV_BUTTON_BORDER_PX),
    };
}

/// Default fill / label / border RGBA words of `variant` in the light or dark color scheme
/// (out-of-range variants fall back to `Primary`).
constexpr ButtonPalette palette_for_variant(uint8_t variant, bool dark = false) noexcept {
    const uint32_t idx = variant < NV_BUTTON_VARIANT_FILL_RGBA_COUNT ? variant : 0u;
    if (dark) {
        return ButtonPalette{
            static_cast<uint32_t>(NV_BUTTON_VARIANT_FILL_DARK_RGBA[idx]),
            static_cast<uint32_t>(NV_BUTTON_VARIANT_FG_DARK_RGBA[idx]),
            static_cast<uint32_t>(NV_BUTTON_VARIANT_BORDER_DARK_RGBA[idx]),
        };
    }
    return ButtonPalette{
        static_cast<uint32_t>(NV_BUTTON_VARIANT_FILL_RGBA[idx]),
        static_cast<uint32_t>(NV_BUTTON_VARIANT_FG_RGBA[idx]),
        static_cast<uint32_t>(NV_BUTTON_VARIANT_BORDER_RGBA[idx]),
    };
}

} // namespace nv::button
