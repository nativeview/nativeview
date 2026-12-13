#pragma once

#import <nv/apple/table_plugin.h>
#include <nv/date_text/nv_date_text_tables.generated.h>

#import <CoreGraphics/CoreGraphics.h>
#include <cstdint>
#include <memory>
#include <optional>
#include <string>
#include <string_view>

#ifdef __cplusplus
namespace nv::date_text::apple {

/// Deterministically formats an `nv.date_text` row at `now_epoch_s` (parity with `nativeview_date_text::DateText::format_into`).
[[nodiscard]] std::string format_date_text(int64_t start_epoch_s, int64_t target_epoch_s, uint32_t mode,
                                           std::string_view fallback, int64_t now_epoch_s);

/// Paints formatted `nv.date_text` glyphs via CoreText into `bounds` of `ctx`.
/// Precondition: `ctx` uses a flipped (top-left origin, Y-down) coordinate system (as provided by
/// `UIView`, flipped `NSView`, and `NvApplePaintHostView`).
bool render_date_text_to_cgcontext(CGContextRef _Nullable ctx, CGRect bounds, std::string_view text, float font_size,
                                   uint16_t font_weight, uint32_t text_align, uint32_t color_rgba,
                                   CGFloat corner_radius = 0.0, bool italic = false) noexcept;

/// Creates the opt-in Apple `PaintComponent` realizing `nv.date_text` nodes through `NvApplePaintHostView`.
std::shared_ptr<nv::apple::PaintComponent> make_date_text_paint_component(
    std::optional<int64_t> fixed_now_s = std::nullopt);

}  // namespace nv::date_text::apple
NV_APPLE_DEFINE_LAZY_PLUGIN(nv::date_text::apple::make_date_text_paint_component, NV_TABLE_DATE_TEXT_KEY, nullptr)
#endif
