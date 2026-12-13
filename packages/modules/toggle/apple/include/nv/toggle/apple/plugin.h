#pragma once

#import <nv/apple/table_plugin.h>
#include <nv/toggle/nv_toggle_tables.generated.h>

#include <cstdint>
#include <memory>
#include <optional>
#include <string_view>

#ifdef __cplusplus
namespace nv::toggle::apple {

/// Decoded `nv.toggle` + core disabled state applied to a native Apple switch (`NSSwitch`/`UISwitch`).
struct ToggleProps {
  std::string_view label;
  bool checked{false};
  bool disabled{false};
  std::optional<uint32_t> tint{std::nullopt};
};

/// Returns an opt-in `NativeViewComponent` realizing `nv.toggle` (`NV_TABLE_TOGGLE_DESC`) with a
/// real `NSSwitch` (AppKit) or `UISwitch` (UIKit) when the node has no visual children, dispatching
/// `InteractionEvent::Press` on user activation. When visual children exist (excluding `display: none`),
/// mounts an interactive `NvAppleContainerView` so custom switch children are never swallowed.
std::shared_ptr<nv::apple::NativeViewComponent> make_toggle_view_component();
bool measure_toggle_leaf(const NvLeafMeasureInput &input, float &out_w, float &out_h) noexcept;

}  // namespace nv::toggle::apple
NV_APPLE_DEFINE_LAZY_PLUGIN(nv::toggle::apple::make_toggle_view_component, NV_TABLE_TOGGLE_KEY,
                            &nv::apple::leaf_measure_c_thunk<&nv::toggle::apple::measure_toggle_leaf>)
#endif
