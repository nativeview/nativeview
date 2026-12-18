// Per-node GPU surface binding shared by the toolkit paint components (Qt 6, Windows): which
// `FrameStore` surface a scene node shows and the frame revision it last painted.
#pragma once

#include <cstdint>
#include <unordered_map>

namespace nv::gpu_canvas {

struct SurfaceNode {
  uint32_t surface_id = 0u;
  uint32_t frame_rev = 0u;
};

using SurfaceNodes = std::unordered_map<uint32_t, SurfaceNode>;

/// The surface bound to `node_id`, or 0 when the node has none.
[[nodiscard]] inline uint32_t surface_id_of(const SurfaceNodes& nodes, uint32_t node_id) noexcept {
  const auto it = nodes.find(node_id);
  return it != nodes.end() ? it->second.surface_id : 0u;
}

}  // namespace nv::gpu_canvas
