#pragma once

#import <nv/apple/table_plugin.h>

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
};

/// Returns an opt-in `NativeViewComponent` realizing `nv.slider` (`NV_TABLE_SLIDER_DESC`) with a
/// real `NSSlider` (AppKit) or `UISlider` (UIKit) when the node has no visual children, dispatching
/// `SliderEvent::Change` and `SliderEvent::Commit` with `f32::to_bits()` in `payload[0]`. When visual
/// children exist (excluding `display: none`), mounts an `NvAppleContainerView` so custom slider
/// children are never swallowed.
std::shared_ptr<nv::apple::NativeViewComponent> make_slider_view_component();

}  // namespace nv::slider::apple
#endif
