#pragma once

#import <nv/apple/table_plugin.h>

#include <cstdint>
#include <memory>
#include <optional>
#include <string_view>

#ifdef __cplusplus
namespace nv::checkbox::apple {

/// Decoded `nv.checkbox` + core disabled state applied to a native Apple checkbox (`NSButton`/`UIButton`).
struct CheckboxProps {
  std::string_view label;
  uint8_t state{0u};
  bool disabled{false};
  std::optional<uint32_t> tint{std::nullopt};
};

/// Returns an opt-in `NativeViewComponent` realizing `nv.checkbox` (`NV_TABLE_CHECKBOX_DESC`) with a
/// real `NSButton` (`NSButtonTypeSwitch`, `allowsMixedState = YES`) on AppKit or an SF-Symbol-backed
/// `UIButton` on UIKit when the node has no visual children, dispatching `InteractionEvent::Press`
/// on user activation. When visual children exist (excluding `display: none`), mounts an interactive
/// `NvAppleContainerView` so custom checkbox children are never swallowed.
std::shared_ptr<nv::apple::NativeViewComponent> make_checkbox_view_component();

}  // namespace nv::checkbox::apple
#endif
