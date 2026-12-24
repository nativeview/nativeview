#pragma once

#import <nv/apple/table_plugin.h>
#include <nv/slider/nv_slider_tables.generated.h>

#include <cstdint>
#include <memory>
#include <optional>
#include <string_view>

#ifdef __cplusplus
namespace nv::slider::apple {

/// Decoded `nv.slider` + core disabled state applied to a native Apple slider (`NSSlider`/`UISlider`).
struct SliderProps {
  float value{0.0f};
  float min{0.0f};
  float max{100.0f};
  float step{0.0f};
  bool disabled{false};
  bool vertical{false};
  std::string_view label;
  std::optional<uint32_t> tint{std::nullopt};
  uint32_t slider_style{NV_SLIDER_STYLE_DEFAULT};
  std::optional<float> neutral_value{std::nullopt};
  uint16_t tick_count{0u};
  bool snap_to_ticks{false};

  [[nodiscard]] constexpr bool is_fluid() const noexcept { return slider_style == NV_SLIDER_STYLE_FLUID; }
};

/// Returns an opt-in `NativeViewComponent` realizing `nv.slider` (`NV_TABLE_SLIDER_DESC`) with a
/// real `NSSlider` (AppKit) or `UISlider` (UIKit) when the node has no visual children, dispatching
/// `SliderEvent::Change` and `SliderEvent::Commit` with `f32::to_bits()` in `payload[0]`. When visual
/// children exist (excluding `display: none`), mounts an `NvAppleContainerView` so custom slider
/// children are never swallowed.
std::shared_ptr<nv::apple::NativeViewComponent> make_slider_view_component();
bool measure_slider_leaf(const NvLeafMeasureInput &input, float &out_w, float &out_h) noexcept;

}  // namespace nv::slider::apple
NV_APPLE_DEFINE_LAZY_PLUGIN(nv::slider::apple::make_slider_view_component, NV_TABLE_SLIDER_KEY,
                            &nv::apple::leaf_measure_c_thunk<&nv::slider::apple::measure_slider_leaf>)
#endif
