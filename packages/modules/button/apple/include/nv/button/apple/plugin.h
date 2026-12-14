#pragma once

#import <nv/apple/table_plugin.h>

#include <nv/button/nv_button_tables.generated.h>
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

/// Returns an opt-in `NativeViewComponent` realizing `nv.button` (`NV_TABLE_BUTTON_DESC`) with a
/// real `NSButton` (AppKit) or `UIButton` with `UIButtonConfiguration` (UIKit) when the node has
/// no visual children, forwarding supported `Visual`/`Typography` overrides and dispatching
/// `InteractionEvent::Press`. When visual children exist (excluding `display: none`), mounts an
/// interactive `NvAppleContainerView` so children are never swallowed.
std::shared_ptr<nv::apple::NativeViewComponent> make_button_view_component();
bool measure_button_leaf(const NvLeafMeasureInput &input, float &out_w, float &out_h) noexcept;

}  // namespace nv::button::apple
NV_APPLE_DEFINE_LAZY_PLUGIN(nv::button::apple::make_button_view_component, NV_TABLE_BUTTON_KEY,
                            &nv::apple::leaf_measure_c_thunk<&nv::button::apple::measure_button_leaf>)
#endif
