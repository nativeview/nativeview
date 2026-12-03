#pragma once

#import "NveAppleSupport.h"

#include <nve/host/scene_nodes.hpp>

#include <cstdint>

namespace nve::apple {

/// The UIKit / AppKit projection of one core node decoded by host-cxx (`nve::host::read_node`,
/// with inherited typography resolved by `RetainedTree`).
NodeView node_view(const nve::host::NodeData &node);

/// The core platform view class `node` realizes (without copies).
NodeKind node_kind(const nve::host::NodeData &node) noexcept;

/// Core view subtag (kind + text-input secure/multiline + selectable text) for `SlotTagAdapter`.
uint16_t core_node_subtag(const nve::host::SceneReader &scene,
                          const nve::host::SceneTables &tables,
                          uint32_t index) noexcept;

}  // namespace nve::apple
