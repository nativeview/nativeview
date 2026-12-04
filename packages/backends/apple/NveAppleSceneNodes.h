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

/// Geometry + chrome-only `NodeView` decoded from the 5 chrome tables (`Layout`, `Visual`,
/// `Interaction`, `Accessibility`, `DragDrop`) without touching text/input/scroll tables.
struct NodeChrome {
  nve::host::NodeGeometry geometry{};
  NodeView view{};
};

/// Reads chrome tables (`Layout`, `Visual`, `Interaction`, `Accessibility`, `DragDrop`) for
/// `sync_node_chrome` / `mount_batch` on component-managed nodes; when `resolve_typography` is
/// `true`, also resolves own + inherited `nve.typography` onto `view.style`.
NodeChrome read_node_chrome(const nve::host::SceneReader &scene,
                            const nve::host::SceneTables &tables,
                            uint32_t index,
                            bool resolve_typography = false);

/// Core view subtag (kind + selectable text) for `SlotTagAdapter`.
uint16_t core_node_subtag(const nve::host::SceneReader &scene,
                          const nve::host::SceneTables &tables,
                          uint32_t index) noexcept;

}  // namespace nve::apple
