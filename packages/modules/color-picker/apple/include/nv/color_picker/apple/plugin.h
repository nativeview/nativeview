#pragma once

#import <nv/apple/table_plugin.h>
#include <nv/color_picker/nv_color_picker_tables.generated.h>

#include <cstdint>
#include <memory>
#include <optional>
#include <string_view>

#ifdef __cplusplus
namespace nv::color_picker::apple {

/// Decoded `nv.color_picker` + core disabled state applied to a native Apple color picker
/// (`NSColorWell`/`UIColorWell`). `value` is packed engine RGBA8888 (`r | g<<8 | b<<16 | a<<24`).
struct ColorPickerProps {
  uint32_t value{0xFF000000u};
  bool supports_alpha{false};
  bool disabled{false};
  std::string_view label;
  std::optional<uint32_t> tint{std::nullopt};
};

/// Returns an opt-in `NativeViewComponent` realizing `nv.color_picker`
/// (`NV_TABLE_COLOR_PICKER_DESC`) with a real `NSColorWell` (AppKit) or `UIColorWell` (UIKit)
/// when the node has no visual children, dispatching `ColorPickerEvent::Change` and
/// `ColorPickerEvent::Commit` with packed sRGB RGBA8888 in `payload[0]`. When visual children
/// exist (excluding `display: none`), mounts an `NvAppleContainerView` so custom children are
/// never swallowed.
std::shared_ptr<nv::apple::NativeViewComponent> make_color_picker_view_component();
bool measure_color_picker_leaf(const NvLeafMeasureInput &input, float &out_w, float &out_h) noexcept;

}  // namespace nv::color_picker::apple
NV_APPLE_DEFINE_LAZY_PLUGIN(nv::color_picker::apple::make_color_picker_view_component, NV_TABLE_COLOR_PICKER_KEY,
                            &nv::apple::leaf_measure_c_thunk<&nv::color_picker::apple::measure_color_picker_leaf>)
#endif
