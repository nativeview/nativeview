#pragma once

#import <nv/apple/table_plugin.h>
#include <nv/stepper/nv_stepper_tables.generated.h>

#include <cstdint>
#include <memory>
#include <optional>
#include <string_view>

#ifdef __cplusplus
namespace nv::stepper::apple {

/// Decoded `nv.stepper` + core disabled state applied to a native Apple stepper
/// (`NSStepper` on macOS, `UIStepper` on iOS).
struct StepperProps {
  float value{0.0f};
  float min{0.0f};
  float max{100.0f};
  float step{1.0f};
  bool wraps{false};
  bool disabled{false};
  std::string_view label;
  std::optional<uint32_t> tint{std::nullopt};
};

/// Returns an opt-in `NativeViewComponent` realizing `nv.stepper` (`NV_TABLE_STEPPER_DESC`) with a
/// real `NSStepper` (AppKit) or `UIStepper` (UIKit) when the node has no visual children,
/// dispatching `StepperEvent::Change` and `StepperEvent::Commit` with IEEE-754 `f32` bits in
/// `payload[0]`. When visual children exist (excluding `display: none`), mounts an
/// `NvAppleContainerView` so custom children are never swallowed.
std::shared_ptr<nv::apple::NativeViewComponent> make_stepper_view_component();
bool measure_stepper_leaf(const NvLeafMeasureInput &input, float &out_w, float &out_h) noexcept;

}  // namespace nv::stepper::apple
NV_APPLE_DEFINE_LAZY_PLUGIN(nv::stepper::apple::make_stepper_view_component, NV_TABLE_STEPPER_KEY,
                            &nv::apple::leaf_measure_c_thunk<&nv::stepper::apple::measure_stepper_leaf>)
#endif
