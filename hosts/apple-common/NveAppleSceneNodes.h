#pragma once

#import "NveAppleSupport.h"

#include <nve/canvas/canvas.hpp>
#include <nve/host/scene_nodes.hpp>
#include <nve/svg/svg.hpp>

#include <optional>

namespace nve::apple {

/// Capability-module rows attached to one node (`nve.canvas`, `nve.svg`).
struct ModuleRows {
  std::optional<nve::canvas::CanvasData> canvas;
  std::optional<nve::svg::SvgData> svg;
};

/// The UIKit / AppKit projection of one node decoded by host-cxx (`nve::host::read_node`, with
/// inherited typography resolved by `RetainedTree`) and its module rows.
NodeView node_view(const nve::host::NodeData &node, const ModuleRows &modules = {});

/// The platform view class `node` realizes (what `node_view(node, ...).kind` would be, without
/// copies); `module_kind` is what a plain view becomes through its module rows.
NodeKind node_kind(const nve::host::NodeData &node, NodeKind module_kind = NodeKind::Container) noexcept;

}  // namespace nve::apple
