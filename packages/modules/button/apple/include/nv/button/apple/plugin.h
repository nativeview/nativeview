#pragma once

#import <nv/apple/table_plugin.h>

#include <nv/button/nv_button_values.generated.h>

#include <cstdint>
#include <memory>
#include <optional>
#include <string_view>

#ifdef __cplusplus
namespace nv::button::apple {

/// Decoded `nv.button` + core disabled state applied to a native Apple button (`NSButton`/`UIButton`).
struct ButtonProps {
  std::string_view label;
  uint8_t variant{NV_BUTTON_VARIANT_PRIMARY};
  uint8_t size{NV_BUTTON_SIZE_MD};
  uint8_t role{NV_BUTTON_ROLE_BUTTON};
  bool disabled{false};
  bool loading{false};
  std::optional<uint32_t> tint{std::nullopt};

  [[nodiscard]] bool effectively_disabled() const noexcept { return disabled || loading; }
};

/// Decoded `nv.pressable` + core disabled state applied to an unstyled interactive container.
struct PressableProps {
  uint8_t role{NV_BUTTON_ROLE_BUTTON};
  bool disabled{false};
  bool loading{false};

  [[nodiscard]] bool effectively_disabled() const noexcept { return disabled || loading; }
};

/// Returns an opt-in `NativeViewComponent` realizing `nv.button` (`NV_TABLE_BUTTON_DESC`) with a
/// real `NSButton` (AppKit) or `UIButton` with `UIButtonConfiguration` (UIKit) when the node has
/// no visual children, forwarding supported `Visual`/`Typography` overrides and dispatching
/// `InteractionEvent::Press`. When visual children exist (excluding `display: none`), mounts an
/// interactive `NvAppleContainerView` so children are never swallowed.
std::shared_ptr<nv::apple::NativeViewComponent> make_button_view_component();

/// Returns an opt-in `NativeViewComponent` realizing `nv.pressable` (`NV_TABLE_PRESSABLE_DESC`)
/// as an unstyled interactive `NvAppleContainerView` with native button accessibility, disabled /
/// loading guards, and `InteractionEvent::Press` dispatch while preserving arbitrary children.
std::shared_ptr<nv::apple::NativeViewComponent> make_pressable_view_component();

}  // namespace nv::button::apple
#endif
