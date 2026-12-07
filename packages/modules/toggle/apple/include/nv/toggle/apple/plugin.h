#pragma once

#import <nv/apple/table_plugin.h>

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

}  // namespace nv::toggle::apple
#endif
