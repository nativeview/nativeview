// Minimal consumer compile/link check: includes all public `packages/backends/windows` headers
// and links ONLY `nv::backend_windows` (zero `nv::svg_cxx` or `nv::canvas_cxx`).
#include <nv/windows/component.hpp>
#include <nv/windows/host.hpp>
#include <nv/windows/visual_tree.hpp>
#include <nv/windows/window_manager.hpp>
#if defined(_WIN32)
#include <nv/windows/host_window.hpp>
#endif

int main() {
  nv::win::NvWinVisualTree tree;
  return tree.size() == 0u ? 0 : 1;
}
